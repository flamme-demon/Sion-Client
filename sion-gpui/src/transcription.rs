//! Direct subscription to the shared native ASR engine. Only resulting text
//! is published to Matrix; microphone PCM stays in the local audio callback.
use crate::i18n::t;
use anyhow::Result;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::backend::Event;
use sion_matrix::EvenementSion;

pub struct Session {
    stopped: Arc<AtomicBool>,
    /// Closed until the voice service has validated the current room,
    /// generation, session and mute/PTT again. A segment read before is thrown
    /// away, never published under a session that is no longer its own.
    publish_allowed: Arc<AtomicBool>,
    reader: Option<std::thread::JoinHandle<()>>,
}

/// Matrix type of a transcription segment (`crates/sion-asr/src/lib.rs` emits
/// `{"type":"segment","text":…,"t0":…,"t1":…}`).
pub(crate) const SEGMENT_EVENT_TYPE: &str = "com.sion.transcript";
/// Matrix type of the life cycle of a transcription session.
pub const SESSION_EVENT_TYPE: &str = "com.sion.transcript.session";
/// `type` of the `m.room.create` of a session room.
pub const TRANSCRIPT_ROOM_TYPE: &str = "com.sion.transcript";
/// v2 marker published in the **voice room** (start, link, end).
pub const V2_MARKER_EVENT_TYPE: &str = "com.sion.transcript.session.v2";
/// Join request of a latecomer, in the voice room.
pub const JOIN_REQUEST_EVENT_TYPE: &str = "com.sion.transcript.request";

/// Original voice room and session room fixed when the reader starts: a segment
/// is never published in another room nor under another session. `session_room`
/// is the only destination.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SegmentOrigin {
    pub voice_room: String,
    pub session_room: String,
    pub session: String,
}

/// Segment kept for publication, v1 payload already built.
#[derive(Clone, Debug)]
pub(crate) struct OutgoingSegment {
    pub room: String,
    pub payload: Value,
    pub text_chars: usize,
    pub duration_ms: i64,
}

/// Result of a delivery, as metadata only: neither the text nor a content
/// identifier is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SegmentDelivery {
    pub text_chars: usize,
    pub duration_ms: i64,
    pub delivered: bool,
    pub elapsed_ms: u128,
}

/// Decides what a line of ASR output gives. `None` = nothing to publish: line
/// of another type (`ready`, `error`, noise), empty text, missing session
/// identifier, closed gate or stop in progress.
///
/// A stop in progress must never reject a segment while the session lives: the
/// `publish_allowed` gate carries the permission, `stopped` only the exit of
/// the reader.
pub(crate) fn outgoing_segment(
    line: &str,
    origin: &SegmentOrigin,
    publish_allowed: bool,
    stopped: bool,
) -> Option<OutgoingSegment> {
    if stopped
        || !publish_allowed
        || origin.session_room.trim().is_empty()
        || origin.session.trim().is_empty()
    {
        return None;
    }
    let value = serde_json::from_str::<Value>(line).ok()?;
    if value["type"].as_str() != Some("segment") {
        return None;
    }
    let text = value["text"].as_str().unwrap_or_default().trim();
    if text.is_empty() {
        return None;
    }
    let t0 = value["t0"].clone();
    let t1 = value["t1"].clone();
    let duration_ms = t0
        .as_i64()
        .zip(t1.as_i64())
        .map(|(start, end)| end.saturating_sub(start))
        .unwrap_or(0);
    Some(OutgoingSegment {
        room: origin.session_room.clone(),
        payload: json!({
            "text": text,
            "t0": t0,
            "t1": t1,
            "session": origin.session,
            "v": 1,
        }),
        text_chars: text.chars().count(),
        duration_ms,
    })
}

/// Border used by the reader: decides then hands over to the transport, at the
/// same point as `core.envoyer_evenement` in production. The test injects a
/// fake transport and checks the room, the type and the payload really passed
/// on; on a refusal, the transport is never called.
pub(crate) fn deliver_segment<T>(
    line: &str,
    origin: &SegmentOrigin,
    publish_allowed: bool,
    stopped: bool,
    send: T,
) -> Option<SegmentDelivery>
where
    T: FnOnce(&str, &'static str, Value) -> bool,
{
    let segment = outgoing_segment(line, origin, publish_allowed, stopped)?;
    let started = std::time::Instant::now();
    let delivered = send(&segment.room, SEGMENT_EVENT_TYPE, segment.payload);
    let elapsed_ms = started.elapsed().as_millis();
    if delivered {
        // Rate and ACK as metadata: transcribed length, audio duration, sending
        // latency. Never the text.
        log::info!(
            "[Sion][transcribe] segment publié : {} caractères, audio {} ms, envoi {} ms",
            segment.text_chars,
            segment.duration_ms,
            elapsed_ms
        );
    } else {
        log::warn!(
            "[Sion][transcribe] segment non publié : {} caractères, audio {} ms, envoi {} ms",
            segment.text_chars,
            segment.duration_ms,
            elapsed_ms
        );
    }
    Some(SegmentDelivery {
        text_chars: segment.text_chars,
        duration_ms: segment.duration_ms,
        delivered,
        elapsed_ms,
    })
}

/// Request that sends the end of a session: captured room, Matrix type and v1
/// payload built together. `None` when the session is no longer exactly the one
/// adopted for this room (lost, finished, replaced): a click on a stale id
/// sends nothing.
pub fn end_session_request(
    room: &str,
    current_room: Option<&str>,
    session: &str,
    current: Option<&LiveSession>,
    ts: i64,
) -> Option<(String, &'static str, Value)> {
    if room.is_empty() || current_room != Some(room) || session.trim().is_empty() {
        return None;
    }
    let live = current?;
    if live.id != session {
        return None;
    }
    Some((
        room.to_owned(),
        SESSION_EVENT_TYPE,
        json!({ "action": "end", "id": session, "ts": ts, "v": 1 }),
    ))
}

/// Segments read but not published yet. Far beyond a slow meeting: only a
/// server unreachable for hours reaches it.
const PUBLISH_QUEUE: usize = 1024;
/// Attempts to send the same segment. An expired sending may have arrived: the
/// possible duplicate has the same sender, `t0` and text, and the view leaves
/// it out.
const PUBLISH_ATTEMPTS: u32 = 3;

/// Output reader of the native engine: consumes the lines of the engine that
/// has just started and hands each segment to the given transport, at the same
/// point as `core.envoyer_evenement` in production. The receiver must come from
/// the engine **already installed** (`start_native_with_output`), never from a
/// subscription taken before a restart.
///
/// Two stages: this thread empties the engine without ever waiting for Matrix,
/// a second one publishes in order. The engine removes for good a subscriber
/// whose channel (32 lines) is full: a reader blocked on slow sendings would be
/// unplugged in the middle of a meeting and nothing would be published any
/// more.
pub(crate) fn spawn_reader(
    receiver: std::sync::mpsc::Receiver<String>,
    origin: SegmentOrigin,
    events: async_channel::Sender<Event>,
    publish_allowed: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    send: Box<dyn Fn(&str, &'static str, Value) -> bool + Send + 'static>,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    let (queue, pending) = std::sync::mpsc::sync_channel::<String>(PUBLISH_QUEUE);
    let publisher = spawn_publisher(
        pending,
        origin,
        events.clone(),
        publish_allowed.clone(),
        stopped.clone(),
        send,
    )?;
    std::thread::Builder::new()
        .name("sion-transcript-read".into())
        .spawn(move || {
            let started = std::time::Instant::now();
            let mut lines = 0usize;
            while !stopped.load(Ordering::Acquire) {
                match receiver.recv_timeout(Duration::from_millis(100)) {
                    Ok(line) => {
                        lines += 1;
                        let value = serde_json::from_str::<Value>(&line).unwrap_or_default();
                        match value["type"].as_str() {
                            // Gate closed until the service has validated the
                            // state again: a segment read before is never
                            // published. The publisher checks the gate again when
                            // it sends.
                            Some("segment") if publish_allowed.load(Ordering::Acquire) => {
                                if let Err(std::sync::mpsc::TrySendError::Full(_)) =
                                    queue.try_send(line)
                                {
                                    log::warn!(
                                        "[Sion][transcribe] file de publication pleine ({PUBLISH_QUEUE}) : segment écarté"
                                    );
                                }
                            }
                            Some("ready") => { let _ = events.send_blocking(Event::Notice(t("gpui.ui.the_transcription_model_is_ready").into())); }
                            Some("error") => { let _ = events.send_blocking(Event::Failed { id: None, message: value["message"].as_str().unwrap_or(t("gpui.errors.transcriptionEngine")).into() }); }
                            _ => {}
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => {
                        // The engine destroyed its broadcaster. During a normal
                        // stop `stopped` is already true; otherwise the session
                        // still lives and the stream closed by itself, a
                        // startup failure that this reader must make visible,
                        // as metadata only (no text).
                        if !stopped.load(Ordering::Acquire) {
                            log::warn!(
                                "[Sion][transcribe] flux du moteur fermé alors que la session vit ({} ligne(s), {} ms)",
                                lines,
                                started.elapsed().as_millis()
                            );
                        }
                        break;
                    }
                }
            }
            // Closing the queue lets the publisher finish what was already read
            // (except for a real stop, which it sees by itself).
            drop(queue);
            let _ = publisher.join();
        })
}

/// Second stage: publishes the segments read, in order, trying a refused or
/// expired sending again instead of losing the sentence.
fn spawn_publisher(
    pending: std::sync::mpsc::Receiver<String>,
    origin: SegmentOrigin,
    events: async_channel::Sender<Event>,
    publish_allowed: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    send: Box<dyn Fn(&str, &'static str, Value) -> bool + Send + 'static>,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("sion-transcript-publish".into())
        .spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                let line = match pending.recv_timeout(Duration::from_millis(100)) {
                    Ok(line) => line,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                };
                for attempt in 1..=PUBLISH_ATTEMPTS {
                    // `stopped` only closes the publication at the real stop.
                    let Some(delivery) = deliver_segment(
                        &line,
                        &origin,
                        publish_allowed.load(Ordering::Acquire),
                        stopped.load(Ordering::Acquire),
                        |room, event_type, payload| send(room, event_type, payload),
                    ) else {
                        break;
                    };
                    if delivery.delivered {
                        break;
                    }
                    if attempt == PUBLISH_ATTEMPTS {
                        let _ = events.send_blocking(Event::Failed {
                            id: None,
                            message: t("gpui.errors.transcriptionNotSent")
                                .into(),
                        });
                        break;
                    }
                    // 1 s then 2 s, interrupted by the stop.
                    let until = std::time::Instant::now() + Duration::from_secs(1 << (attempt - 1));
                    while std::time::Instant::now() < until && !stopped.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        })
}

impl Session {
    #[allow(clippy::too_many_arguments)]
    pub async fn start(
        core: Arc<sion_matrix::CoeurMatrix>,
        runtime: Arc<crate::runtime::Runtime>,
        events: async_channel::Sender<Event>,
        directory: PathBuf,
        session_id: String,
        voice_room: String,
        session_room: String,
        model: String,
        language: String,
    ) -> Result<Self> {
        anyhow::ensure!(
            !session_id.trim().is_empty(),
            "session de transcription sans identifiant"
        );
        let vad = directory.join("models/silero-vad-v6.2-F32.gguf");
        let receiver = tokio::task::spawn_blocking(move || {
            if !vad.is_file() {
                crate::config::private_write(
                    &vad,
                    include_bytes!("../../src-tauri/resources/silero-vad-v6.2-F32.gguf"),
                )
                .map_err(|error| error.to_string())?;
            }
            // Closed capture: `refresh_capture_gate` then the validation by the
            // service open the microphone and the publication.
            sion_asr::start(model, language, Some(vad))
        })
        .await?
        .map_err(anyhow::Error::msg)?;
        let stopped = Arc::new(AtomicBool::new(false));
        let publish_allowed = Arc::new(AtomicBool::new(false));
        let origin = SegmentOrigin {
            voice_room,
            session_room,
            session: session_id,
        };
        let send: Box<dyn Fn(&str, &'static str, Value) -> bool + Send> =
            Box::new(move |room, event_type, payload| {
                let sent = runtime.block_on(async {
                    tokio::time::timeout(
                        Duration::from_secs(15),
                        core.envoyer_evenement(room, event_type, payload),
                    )
                    .await
                });
                match sent {
                    Ok(Ok(_)) => true,
                    Ok(Err(error)) => {
                        log::warn!(
                            "[Sion][transcribe] envoi du segment refusé par Matrix : {error}"
                        );
                        false
                    }
                    Err(_) => {
                        log::warn!("[Sion][transcribe] envoi du segment expiré après 15 s");
                        false
                    }
                }
            });
        let reader = spawn_reader(
            receiver,
            origin,
            events,
            publish_allowed.clone(),
            stopped.clone(),
            send,
        )?;
        Ok(Self {
            stopped,
            publish_allowed,
            reader: Some(reader),
        })
    }

    /// Opens the publication after a complete validation by the voice service.
    /// Separate from `start`: the engine may take several seconds to load and
    /// the room, the generation, the session or the mute may have changed in
    /// the meantime.
    pub fn allow_publication(&self) {
        self.publish_allowed.store(true, Ordering::Release);
    }

    /// Closes the publication without stopping the reader: used as soon as a v2
    /// link replaces the legacy one, so that no segment goes to the voice room
    /// any more during the switch.
    pub fn suspend_publication(&self) {
        self.publish_allowed.store(false, Ordering::Release);
    }

    pub fn stop(mut self) {
        self.publish_allowed.store(false, Ordering::Release);
        self.stopped.store(true, Ordering::Release);
        sion_asr::shutdown();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

// --- Local participation: life cycle of a session and decision of the engine
// ---
//
// These rules are pure (no audio, no network) so that they can be tested with
// synthetic events. They follow the same contract as the history rebuilt by
// `ui/transcripts.rs`: the oldest `start` wins, the smallest id decides between
// equals, a finished id never comes back, and a `start` older than 12 h belongs
// to the history.

/// Same window as `FRESHNESS_MS` (`ui/transcripts.rs`): beyond it, a `start`
/// does not become the current session.
pub const SESSION_FRESHNESS_MS: i64 = 12 * 3600 * 1000;

/// `com.sion.transcript.session` session adopted for the current voice room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveSession {
    pub id: String,
    pub start: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionAction {
    Start,
    End,
}

/// Session event already validated (action, non-empty id, timestamp).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionEvent {
    pub action: SessionAction,
    pub id: String,
    pub ts: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionChange {
    /// Duplicate, stale start, or end of another session: nothing to do.
    Ignored,
    /// `current` became this session: the engine can start.
    Started,
    /// `current` has just ended: the engine must stop.
    Ended,
}

/// Sessions seen in THE current voice room. `ended` keeps the finished ids so
/// that a replayed `start` (Matrix echo, reconnection, history) never brings a
/// closed session back. Emptied when the room changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sessions {
    current: Option<LiveSession>,
    ended: HashSet<String>,
}

impl Sessions {
    pub fn current(&self) -> Option<&LiveSession> {
        self.current.as_ref()
    }

    pub fn current_id(&self) -> Option<String> {
        self.current.as_ref().map(|session| session.id.clone())
    }

    /// Change of room or end of the call: no session nor finished id may
    /// outlive the voice session.
    pub fn clear(&mut self) {
        self.current = None;
        self.ended.clear();
    }

    pub fn absorb(&mut self, event: &SessionEvent, now: i64) -> SessionChange {
        if event.id.trim().is_empty() {
            return SessionChange::Ignored;
        }
        match event.action {
            SessionAction::Start => self.adopt_start(&event.id, event.ts, now),
            SessionAction::End => self.adopt_end(&event.id),
        }
    }

    fn adopt_start(&mut self, id: &str, ts: i64, now: i64) -> SessionChange {
        // A stale start feeds the history but joins nothing; an id already
        // finished does not come back (same rule as `rebuild`).
        if now.saturating_sub(ts) > SESSION_FRESHNESS_MS || self.ended.contains(id) {
            return SessionChange::Ignored;
        }
        if let Some(current) = &self.current {
            if current.id == id {
                return SessionChange::Ignored;
            }
            // Race between two proposals: the oldest wins, then the smallest
            // uuid, whatever the order of arrival.
            if ts > current.start || (ts == current.start && id > current.id.as_str()) {
                return SessionChange::Ignored;
            }
        }
        self.current = Some(LiveSession {
            id: id.to_owned(),
            start: ts,
        });
        SessionChange::Started
    }

    fn adopt_end(&mut self, id: &str) -> SessionChange {
        self.ended.insert(id.to_owned());
        if self.current.as_ref().is_some_and(|session| session.id == id) {
            self.current = None;
            SessionChange::Ended
        } else {
            SessionChange::Ignored
        }
    }
}

/// True when the LOCAL engine must run. A v2 session only allows the ASR once a
/// session room is linked (non-empty `session_room`): without it, a segment
/// would leave before the room even exists. The v1 legacy is still accepted in
/// the voice room when no v2 link exists. Without a session, an armed peer
/// starts nothing: `should_propose` publishes a proposal and the engine waits
/// for the durable Matrix echo of the `start`.
pub fn engine_should_run(
    armed: bool,
    linked_session_room: Option<&str>,
    legacy: Option<&LiveSession>,
) -> bool {
    armed && (linked_session_room.is_some_and(|room| !room.trim().is_empty()) || legacy.is_some())
}

/// True when a `start` proposal must be published: armed, no active session
/// (linked v2 or adopted legacy), at least one armed peer, no proposal already
/// in flight, and no `start` of a peer still active. This last point avoids two
/// concurrent proposals: its `link` is awaited, then the join request is enough
/// to take part.
pub fn should_propose(
    armed: bool,
    session: Option<&LiveSession>,
    v2_linked: bool,
    remote_armed: usize,
    proposed: bool,
    foreign_start: bool,
) -> bool {
    armed
        && !v2_linked
        && session.is_none()
        && remote_armed > 0
        && !proposed
        && !foreign_start
}

/// Final check after the model was loaded: the engine is only installed when
/// the expected consent, room, generation and session identifier are still
/// those of the start. A concurrent `start` is already serialised by the lock
/// of `update_transcription`; this guard covers the changes that happen during
/// a long loading.
pub fn start_is_current(
    armed: bool,
    expected_room: &str,
    current_room: Option<&str>,
    expected_session: &str,
    current_session: Option<&str>,
    expected_generation: u64,
    current_generation: u64,
) -> bool {
    armed
        && current_room == Some(expected_room)
        && current_session == Some(expected_session)
        && expected_generation == current_generation
}

/// Action of a v2 voice marker (`com.sion.transcript.session.v2`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum V2Action {
    Start,
    Link,
    End,
}

/// Validated v2 marker. `start` has neither a room nor a parent; `link`
/// requires both; `end` carries at least its room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct V2Marker {
    pub action: V2Action,
    pub id: String,
    pub room: Option<String>,
    pub parent: Option<String>,
    pub ts: i64,
    pub reason: Option<String>,
}

/// Join request of a latecomer (`com.sion.transcript.request`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinRequest {
    pub id: String,
    pub room: String,
    pub ts: i64,
}

fn champ_texte(contenu: &Value, cle: &str) -> Option<String> {
    contenu
        .get(cle)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valeur| !valeur.is_empty())
        .map(str::to_owned)
}

/// Strict parsing of a v2 marker: `v == 1`, known action, non-empty identifier,
/// and `link` with a room **and** a parent. Everything else is ignored: an old
/// client must never take this type for a v1 session.
pub fn parse_v2_marker(event: &EvenementSion) -> Option<V2Marker> {
    if event.type_ != V2_MARKER_EVENT_TYPE {
        return None;
    }
    let contenu = &event.content;
    if contenu.get("v").and_then(Value::as_i64) != Some(1) {
        return None;
    }
    let action = match contenu.get("action").and_then(Value::as_str) {
        Some("start") => V2Action::Start,
        Some("link") => V2Action::Link,
        Some("end") => V2Action::End,
        _ => return None,
    };
    let id = champ_texte(contenu, "id")?;
    let room = champ_texte(contenu, "room");
    let parent = champ_texte(contenu, "parent");
    if action == V2Action::Link && (room.is_none() || parent.is_none()) {
        return None;
    }
    Some(V2Marker {
        action,
        id,
        room,
        parent,
        ts: contenu
            .get("ts")
            .and_then(Value::as_i64)
            .unwrap_or(event.ts),
        reason: champ_texte(contenu, "reason"),
    })
}

/// Strict parsing of a join request: `action == "join"`, `v == 1`, non-empty id
/// and room.
pub fn parse_join_request(event: &EvenementSion) -> Option<JoinRequest> {
    if event.type_ != JOIN_REQUEST_EVENT_TYPE {
        return None;
    }
    let contenu = &event.content;
    if contenu.get("v").and_then(Value::as_i64) != Some(1) {
        return None;
    }
    if contenu.get("action").and_then(Value::as_str) != Some("join") {
        return None;
    }
    Some(JoinRequest {
        id: champ_texte(contenu, "id")?,
        room: champ_texte(contenu, "room")?,
        ts: contenu
            .get("ts")
            .and_then(Value::as_i64)
            .unwrap_or(event.ts),
    })
}

/// Server order of a marker: `(origin_server_ts, event_id)`. It decides the
/// election, never the client `ts`.
pub type MarkerOrder = (i64, String);

// --- Join request, consent, automatic acceptance ---

/// Lifetime of a local consent.
pub const CONSENT_TTL_MS: i64 = 10 * 60 * 1000;
/// `com.sion.transcript.request` sent again after 5 s, 15 s, 45 s.
pub const JOIN_REQUEST_BACKOFF_MS: [i64; 3] = [5_000, 15_000, 45_000];
/// Window during which a request of the history can still be handled.
pub const JOIN_REQUEST_FRESHNESS_MS: i64 = 10 * 60 * 1000;

/// Payload of `com.sion.transcript.request`: no text.
pub fn join_request_payload(session: &str, room: &str, ts: i64) -> Value {
    json!({ "action": "join", "id": session, "room": room, "ts": ts, "v": 1 })
}

/// Delay before the sending `attempt` (0 = 5 s), `None` when the request is no
/// longer sent again and waits for an "Ask again" click.
pub fn join_request_delay_ms(attempt: usize) -> Option<i64> {
    JOIN_REQUEST_BACKOFF_MS.get(attempt).copied()
}

/// All the sendings were used without an invitation: no member left in the
/// session room, so nobody to invite or transcribe. The v2 link is dead and
/// must be ended (`stale`) rather than having "Ask again" loop on an empty
/// room.
pub fn dead_transcript_link(
    waiting: bool,
    still_linked: bool,
    session_room_member: bool,
    other_members: usize,
) -> bool {
    waiting && still_linked && !session_room_member && other_members == 0
}

/// Local consent given by the "Join" click.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingConsent {
    pub session: String,
    pub session_room: String,
    pub voice_room: String,
    pub expires: i64,
}

impl PendingConsent {
    pub fn new(session: &str, session_room: &str, voice_room: &str, now: i64) -> Self {
        Self {
            session: session.to_owned(),
            session_room: session_room.to_owned(),
            voice_room: voice_room.to_owned(),
            expires: now.saturating_add(CONSENT_TTL_MS),
        }
    }

    pub fn valid(&self, now: i64) -> bool {
        now < self.expires
    }

    pub fn matches(&self, session: &str, room: &str, voice_room: &str) -> bool {
        self.session == session && self.session_room == room && self.voice_room == voice_room
    }
}

/// Waiting consents, at most one per `(session, room)` pair.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PendingConsents {
    entries: Vec<PendingConsent>,
}

impl PendingConsents {
    pub fn remember(&mut self, consent: PendingConsent) {
        self.entries
            .retain(|entry| !(entry.session == consent.session && entry.session_room == consent.session_room));
        self.entries.push(consent);
    }

    pub fn get(&self, session: &str, room: &str, voice_room: &str, now: i64) -> Option<&PendingConsent> {
        self.entries
            .iter()
            .find(|entry| entry.valid(now) && entry.matches(session, room, voice_room))
    }

    pub fn forget(&mut self, session: &str, room: &str) {
        self.entries
            .retain(|entry| !(entry.session == session && entry.session_room == room));
    }

    /// Forgets all the consents of a session, whatever the room: the end of a
    /// v2 session must leave no agreement behind.
    pub fn forget_session(&mut self, session: &str) {
        self.entries.retain(|entry| entry.session != session);
    }

    pub fn prune(&mut self, now: i64) {
        self.entries.retain(|entry| entry.valid(now));
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Read-only view, to persist it as JSON in the profile.
    pub fn entries(&self) -> &[PendingConsent] {
        &self.entries
    }
}

/// Facts of an invitation, read in the stripped state before any `join`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InviteFacts<'a> {
    pub room_type: Option<&'a str>,
    pub custom_v: Option<i64>,
    pub custom_parent: Option<&'a str>,
    pub custom_session: Option<&'a str>,
    pub encryption: Option<&'a str>,
    /// `None` = `m.room.join_rules` missing from the invitation state.
    pub join_rule: Option<&'a str>,
    pub inviter: Option<&'a str>,
    pub inviter_joined_voice: bool,
    pub inviter_in_call: bool,
}

/// Local state needed by the acceptance rule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalInviteState<'a> {
    pub now: i64,
    pub voice_room: Option<&'a str>,
    pub linked_session: Option<&'a LinkedSession>,
    pub session_ended: bool,
    pub consent: Option<&'a PendingConsent>,
}

/// Reason of a refusal before joining, logged and never shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoAcceptRefusal {
    NoConsent,
    ConsentExpired,
    WrongType,
    WrongCustomVersion,
    WrongParent,
    WrongSession,
    SessionEnded,
    MissingEncryption,
    JoinRulesNotInvite,
    MissingInviter,
    InviterNotMember,
    InviterNotInCall,
}

impl AutoAcceptRefusal {
    pub fn label(self) -> &'static str {
        match self {
            Self::NoConsent => "noConsent",
            Self::ConsentExpired => "consentExpired",
            Self::WrongType => "wrongType",
            Self::WrongCustomVersion => "wrongCustomVersion",
            Self::WrongParent => "wrongParent",
            Self::WrongSession => "wrongSession",
            Self::SessionEnded => "sessionEnded",
            Self::MissingEncryption => "missingEncryption",
            Self::JoinRulesNotInvite => "joinRulesNotInvite",
            Self::MissingInviter => "missingInviter",
            Self::InviterNotMember => "inviterNotMember",
            Self::InviterNotInCall => "inviterNotInCall",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoAcceptDecision {
    Accept,
    Decline(AutoAcceptRefusal),
    /// Local state still incomplete (not in the call, link not seen yet): the
    /// invitation stays pending and will be evaluated again.
    Wait,
}

/// Pure acceptance rule, criteria 0 to 5. `Wait` only when the voice state is
/// missing; an invalid fact of the invitation is always a refusal.
pub fn auto_accept_decision(
    facts: &InviteFacts<'_>,
    local: &LocalInviteState<'_>,
) -> AutoAcceptDecision {
    let Some(voice_room) = local.voice_room.filter(|room| !room.trim().is_empty()) else {
        return AutoAcceptDecision::Wait;
    };
    // 3 (end): a session already finished is never joined, even when the end
    // has already removed the link.
    if local.session_ended {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::SessionEnded);
    }
    let Some(link) = local.linked_session else {
        return AutoAcceptDecision::Wait;
    };
    // 0. Local consent for THIS (session, room) pair, not expired.
    let Some(consent) = local.consent else {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::NoConsent);
    };
    if !consent.valid(local.now) {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::ConsentExpired);
    }
    // 1-2. Creation type.
    if facts.room_type != Some(TRANSCRIPT_ROOM_TYPE) {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongType);
    }
    // 3. Non-standard key of `m.room.create`.
    if facts.custom_v != Some(1) {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongCustomVersion);
    }
    if facts.custom_parent != Some(voice_room) {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongParent);
    }
    let Some(session) = facts.custom_session else {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongSession);
    };
    if session != link.id || !consent.matches(session, link.room.as_str(), voice_room) {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongSession);
    }
    // 4. Chiffrement Megolm obligatoire.
    if facts.encryption != Some("m.megolm.v1.aes-sha2") {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::MissingEncryption);
    }
    // 4b. `join_rules`, when present, must be `invite`.
    if facts.join_rule.is_some_and(|rule| rule != "invite") {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::JoinRulesNotInvite);
    }
    // 5. Inviter member of the voice room and in the call.
    if facts.inviter.filter(|id| !id.trim().is_empty()).is_none() {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::MissingInviter);
    }
    if !facts.inviter_joined_voice {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::InviterNotMember);
    }
    if !facts.inviter_in_call {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::InviterNotInCall);
    }
    AutoAcceptDecision::Accept
}

/// Reason to leave after the `join`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostJoinRefusal {
    WrongParent,
    WrongSession,
    HistoryNotJoined,
    JoinRuleNotInvite,
    NotEncrypted,
}

impl PostJoinRefusal {
    pub fn label(self) -> &'static str {
        match self {
            Self::WrongParent => "postWrongParent",
            Self::WrongSession => "postWrongSession",
            Self::HistoryNotJoined => "postHistoryNotJoined",
            Self::JoinRuleNotInvite => "postJoinRuleNotInvite",
            Self::NotEncrypted => "postNotEncrypted",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PostJoinFacts<'a> {
    pub parent: Option<&'a str>,
    pub session: Option<&'a str>,
    pub expected_parent: &'a str,
    pub expected_session: &'a str,
    pub history_visibility: Option<&'a str>,
    pub join_rule: Option<&'a str>,
    pub encrypted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostJoinDecision {
    Keep,
    LeaveAndForget(PostJoinRefusal),
}

/// Pure checks after joining. Any unknown field is a failure.
pub fn post_join_decision(facts: &PostJoinFacts<'_>) -> PostJoinDecision {
    if facts.parent != Some(facts.expected_parent) {
        return PostJoinDecision::LeaveAndForget(PostJoinRefusal::WrongParent);
    }
    if facts.session != Some(facts.expected_session) {
        return PostJoinDecision::LeaveAndForget(PostJoinRefusal::WrongSession);
    }
    if facts.history_visibility != Some("joined") {
        return PostJoinDecision::LeaveAndForget(PostJoinRefusal::HistoryNotJoined);
    }
    if facts.join_rule != Some("invite") {
        return PostJoinDecision::LeaveAndForget(PostJoinRefusal::JoinRuleNotInvite);
    }
    if !facts.encrypted {
        return PostJoinDecision::LeaveAndForget(PostJoinRefusal::NotEncrypted);
    }
    PostJoinDecision::Keep
}

/// Answer to a join request: the requester must be a current participant, not a
/// member already, and there is a single invitation per `(session, user)`.
pub fn should_invite_requester(
    same_voice_room: bool,
    link_matches: bool,
    sender_is_self: bool,
    sender_in_call: bool,
    sender_membership: Option<&str>,
    already_attempted: bool,
) -> bool {
    same_voice_room
        && link_matches
        && !sender_is_self
        && sender_in_call
        && !matches!(sender_membership, Some("join") | Some("invite"))
        && !already_attempted
}

/// Idempotence of the invitations sent by THIS client, per `(session, user)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResponderBook {
    attempted: HashSet<(String, String)>,
}

impl ResponderBook {
    /// Reserves the attempt; `false` when it already happened (echo, replayed
    /// history, two close requests).
    pub fn begin(&mut self, session: &str, user: &str) -> bool {
        self.attempted.insert((session.to_owned(), user.to_owned()))
    }

    pub fn contains(&self, session: &str, user: &str) -> bool {
        self.attempted
            .contains(&(session.to_owned(), user.to_owned()))
    }

    pub fn forget_session(&mut self, session: &str) {
        self.attempted.retain(|(known, _)| known != session);
    }

    /// Releases an attempt whose invitation failed (transient error): a request
    /// sent again can be tried again.
    pub fn forget(&mut self, session: &str, user: &str) {
        self.attempted
            .remove(&(session.to_owned(), user.to_owned()));
    }
}

/// Linked v2 session: the `link` decides. `parent` is the original voice room,
/// `room` the session room where the segments go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedSession {
    pub id: String,
    pub room: String,
    pub parent: String,
    pub order: MarkerOrder,
}

/// Reason of a v2 `end` published for a link found in the history or left
/// without any member: it is not the end of a call, it is a leftover.
pub const V2_END_REASON_STALE: &str = "stale";

/// What becomes of a v2 `link` only known from the history when arming.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveredLink {
    /// Session encore vivante : l'adopter.
    Adopt,
    /// Session of a finished call: publish `end` (`stale`) and forget it.
    EndStale,
}

/// A `link` found in the history is only resumed when it is alive: seen live
/// during the call, recent enough and still covered by an armed peer. Otherwise
/// everyone left the call without ending the session, and publishing in it
/// again would create a transcription in the room of the day before.
pub fn recovered_link_decision(
    link_ts: i64,
    now: i64,
    remote_armed: bool,
    seen_live: bool,
) -> RecoveredLink {
    if seen_live {
        return RecoveredLink::Adopt;
    }
    if now.saturating_sub(link_ts) > SESSION_FRESHNESS_MS {
        return RecoveredLink::EndStale;
    }
    if remote_armed {
        RecoveredLink::Adopt
    } else {
        RecoveredLink::EndStale
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum V2Change {
    /// Duplicate, stale/finished start, or second `link` that does not decide.
    Ignored,
    /// New starting candidate recorded.
    Start,
    /// This `link` becomes the current session (first one in the server order).
    Linked,
    /// End of the linked session: the engine must stop.
    Ended,
}

/// Election decision for the LOCAL `start` proposal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElectionDecision {
    /// The local `start` is the oldest active one: create the room and publish
    /// the `link`.
    Create,
    /// Another `start` is older: wait for its `link`.
    Wait,
    /// A `link` already exists with another id: publish `end` (`superseded`)
    /// and create nothing.
    Superseded,
}

/// Freshness of a `start`: beyond it, it is held for a leftover (crash,
/// previous day) and must no longer block a new proposal.
pub const V2_START_FRESHNESS_MS: i64 = 120_000;

/// v2 markers seen in THE current voice room. Pure and without a clock: the
/// tests inject the server orders. `starts` keeps the oldest order per id
/// (emptied as soon as a `link` decides), `ends` prevents any return, the
/// authoritative `link` decides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct V2Sessions {
    starts: BTreeMap<String, MarkerOrder>,
    ends: HashSet<String>,
    link: Option<LinkedSession>,
    /// Every non-ended `link` seen, by id. Two proposals can each create a
    /// room: the authoritative one is re-chosen when an order changes, so a
    /// foreign link first compared against our provisional order is not lost.
    links: BTreeMap<String, LinkedSession>,
}

/// Order set locally before the server echo (`~id` for a start,
/// `$local-link-id` for a link). It comes from the clock of the computer, not
/// from `origin_server_ts`: comparing it with the server orders of the peers
/// would let a late clock win the election on this computer only.
fn provisional(order: &MarkerOrder) -> bool {
    order.1.starts_with('~') || order.1.starts_with("$local-")
}

/// Order kept for a same id: the oldest one, except that a server order always
/// replaces the provisional local order (even when it is more recent). Between
/// different ids, the provisional order serves in the meantime; its echo
/// corrects the decision since the concurrent links stay known.
fn replaces(next: &MarkerOrder, current: &MarkerOrder) -> bool {
    match (provisional(current), provisional(next)) {
        (true, false) => true,
        (false, true) => false,
        _ => next < current,
    }
}

impl V2Sessions {
    pub fn link(&self) -> Option<&LinkedSession> {
        self.link.as_ref()
    }

    /// Has an `end` already closed this id? ("session not finished" criterion).
    pub fn is_ended(&self, id: &str) -> bool {
        self.ends.contains(id)
    }

    pub fn clear(&mut self) {
        self.starts.clear();
        self.ends.clear();
        self.link = None;
        self.links.clear();
    }

    /// Absorbs a marker already validated, with its server order. A `link` that
    /// arrives after an `end` of the same id is ignored, like a `start` after
    /// its `end`.
    pub fn absorb(&mut self, marker: &V2Marker, order: MarkerOrder) -> V2Change {
        if marker.id.trim().is_empty() {
            return V2Change::Ignored;
        }
        match marker.action {
            V2Action::Start => {
                if self.link.is_some() || self.ends.contains(&marker.id) {
                    return V2Change::Ignored;
                }
                match self.starts.entry(marker.id.clone()) {
                    std::collections::btree_map::Entry::Occupied(mut entry) => {
                        if replaces(&order, entry.get()) {
                            entry.insert(order);
                            return V2Change::Start;
                        }
                        V2Change::Ignored
                    }
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert(order);
                        V2Change::Start
                    }
                }
            }
            V2Action::Link => {
                let (Some(room), Some(parent)) = (marker.room.as_ref(), marker.parent.as_ref())
                else {
                    return V2Change::Ignored;
                };
                if self.ends.contains(&marker.id) {
                    return V2Change::Ignored;
                }
                let candidate = LinkedSession {
                    id: marker.id.clone(),
                    room: room.clone(),
                    parent: parent.clone(),
                    order,
                };
                match self.links.get_mut(&marker.id) {
                    Some(known) if !replaces(&candidate.order, &known.order) => {}
                    Some(known) => known.order = candidate.order,
                    None => {
                        self.links.insert(marker.id.clone(), candidate);
                    }
                }
                // First `link` by (origin_server_ts, event_id): an older link
                // decides, even when it arrives later.
                let best = self
                    .links
                    .values()
                    .min_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)))
                    .cloned();
                let switched = match (&self.link, &best) {
                    (Some(current), Some(best)) => current.id != best.id,
                    (None, Some(_)) => true,
                    _ => false,
                };
                self.link = best;
                if !switched {
                    return V2Change::Ignored;
                }
                // A link decides the election: the waiting starts are no longer
                // useful (a start absorbed after a link is already `Ignored`).
                // Otherwise the start of a loser that never published its `end`
                // would block any restart after the session, for all the peers.
                self.starts.clear();
                V2Change::Linked
            }
            V2Action::End => {
                self.ends.insert(marker.id.clone());
                self.starts.remove(&marker.id);
                self.links.remove(&marker.id);
                if self.link.as_ref().is_some_and(|link| link.id == marker.id) {
                    // The remaining losing links are abandoned by their
                    // creators: none becomes the session after the end.
                    self.link = None;
                    self.links.clear();
                    V2Change::Ended
                } else {
                    V2Change::Ignored
                }
            }
        }
    }

    /// Oldest active `start` by `(origin_server_ts, event_id)`.
    pub fn oldest_start(&self) -> Option<(&str, &MarkerOrder)> {
        self.starts
            .iter()
            .min_by(|(id_a, ordre_a), (id_b, ordre_b)| {
                ordre_a.cmp(ordre_b).then_with(|| id_a.cmp(id_b))
            })
            .map(|(id, ordre)| (id.as_str(), ordre))
    }

    pub fn is_oldest(&self, id: &str) -> bool {
        self.oldest_start().is_some_and(|(oldest, _)| oldest == id)
    }

    /// Is there an active `start` with another id than the local one?
    /// `local_id` is `None` before any creation: any start seen is then a peer.
    pub fn has_foreign_start(&self, local_id: Option<&str>) -> bool {
        self.starts
            .keys()
            .any(|id| Some(id.as_str()) != local_id)
    }

    /// Forgets the starts older than `V2_START_FRESHNESS_MS`: a start that was
    /// never ended (crash, session of a previous day) must neither block a
    /// proposal nor distort the election. To call before any decision.
    pub fn prune_stale_starts(&mut self, now: i64) {
        let cutoff = now.saturating_sub(V2_START_FRESHNESS_MS);
        self.starts.retain(|_, order| order.0 >= cutoff);
    }
}

/// Decision after the election window. The authoritative `link` first, then the
/// oldest `start`; a start whose id is not linked is ignored as soon as a link
/// exists.
pub fn election_decision(v2: &V2Sessions, local_id: &str) -> ElectionDecision {
    if let Some(link) = v2.link() {
        return if link.id == local_id {
            ElectionDecision::Wait
        } else {
            ElectionDecision::Superseded
        };
    }
    if v2.is_oldest(local_id) {
        ElectionDecision::Create
    } else {
        ElectionDecision::Wait
    }
}

/// A v1 `start` (old client) is only adopted as long as no v2 session is
/// linked: otherwise the engine would switch to the voice room.
pub fn legacy_session_allowed(v2: &V2Sessions) -> bool {
    v2.link().is_none()
}

/// v2 `start` payload: no room, no text.
pub fn v2_start_payload(id: &str, ts: i64) -> Value {
    json!({ "action": "start", "id": id, "ts": ts, "v": 1 })
}

/// Payload v2 `link` (plan 3.3.2).
pub fn v2_link_payload(id: &str, room: &str, parent: &str, ts: i64) -> Value {
    json!({ "action": "link", "id": id, "room": room, "parent": parent, "ts": ts, "v": 1 })
}

/// v2 `end` payload; `room` missing for an id that was never linked.
pub fn v2_end_payload(id: &str, room: Option<&str>, reason: &str, ts: i64) -> Value {
    let mut payload = json!({ "action": "end", "id": id, "reason": reason, "ts": ts, "v": 1 });
    if let Some(room) = room {
        payload["room"] = json!(room);
    }
    payload
}

/// Translates a v2 marker into a v1 event for the display cache of the voice
/// room: the `link` becomes the `start` that the "X is transcribing this call"
/// banner can already read, the `end` its end. No engine consumes this event:
/// it is a projection for the interface, not a published session.
pub fn marker_as_session_event(event: &EvenementSion) -> Option<EvenementSion> {
    let marker = parse_v2_marker(event)?;
    let action = match marker.action {
        V2Action::Link => "start",
        V2Action::End => "end",
        V2Action::Start => return None,
    };
    let mut content = json!({ "action": action, "id": marker.id, "ts": marker.ts, "v": 1 });
    if action == "start" {
        content["com.sion.transcript.room"] = json!(marker.room?);
    }
    Some(EvenementSion {
        salon: event.salon.clone(),
        event_id: event.event_id.clone(),
        type_: SESSION_EVENT_TYPE.into(),
        sender: event.sender.clone(),
        ts: event.ts,
        content,
    })
}

/// v2 end: an `end` in the voice room and, only when the user is a member of
/// the session room, a v1 `end` in that room. The voice marker decides; without
/// a membership, writing in the session room would fail ("unknown room") and
/// the failure must not block the local end. `None` when the session is no
/// longer the linked one.
pub fn end_v2_requests(
    voice_room: &str,
    current_voice_room: Option<&str>,
    session: &str,
    link: Option<&LinkedSession>,
    session_room_member: bool,
    ts: i64,
) -> Option<Vec<(String, &'static str, Value)>> {
    if voice_room.is_empty() || current_voice_room != Some(voice_room) {
        return None;
    }
    let link = link.filter(|link| link.id == session && !link.room.is_empty())?;
    let mut requetes = vec![(
        voice_room.to_owned(),
        V2_MARKER_EVENT_TYPE,
        v2_end_payload(session, Some(&link.room), "call_ended", ts),
    )];
    if session_room_member {
        requetes.push((
            link.room.clone(),
            SESSION_EVENT_TYPE,
            json!({ "action": "end", "id": session, "ts": ts, "v": 1 }),
        ));
    }
    Some(requetes)
}

/// Should the session room created by the LOCAL proposal be abandoned? Only a
/// room never adopted as a link and not finished is a loser (`end superseded`
/// then leave). A room that was the link, or is already finished, carries the
/// history: it is never left by itself.
pub fn should_abandon_created(
    created_id: &str,
    winning_id: &str,
    ended: bool,
    was_linked: bool,
) -> bool {
    created_id != winning_id && !ended && !was_linked
}

/// Must the end of a v2 session still publish a disarming? False once the state
/// has fallen back: a late Matrix echo after a local end replays nothing
/// (idempotence).
pub fn end_requires_disarm(armed: bool, waiting: bool, retry: bool) -> bool {
    armed || waiting || retry
}

/// "Withdraw my participation" that leaves the session room without any other
/// joined member: leaving without publishing `end` would leave an active v2
/// link in the voice room, with nobody to invite or transcribe. The session
/// must be ended before leaving when it is still the current link.
pub fn last_member_should_end_session(
    linked_id: Option<&str>,
    linked_room: Option<&str>,
    session: &str,
    session_room: &str,
    other_members: usize,
) -> bool {
    !session.is_empty()
        && !session_room.is_empty()
        && linked_id == Some(session)
        && linked_room == Some(session_room)
        && other_members == 0
}

#[cfg(test)]
mod delivery_tests {
    use super::{
        LiveSession, SEGMENT_EVENT_TYPE, SESSION_EVENT_TYPE, SegmentOrigin, deliver_segment,
        end_session_request, outgoing_segment,
    };
    use serde_json::json;
    use std::cell::RefCell;

    const ROOM: &str = "!vocal:sion.test";
    const SESSION_ROOM: &str = "!session:sion.test";
    const SESSION: &str = "session-a";

    fn origin() -> SegmentOrigin {
        SegmentOrigin {
            voice_room: ROOM.into(),
            session_room: SESSION_ROOM.into(),
            session: SESSION.into(),
        }
    }

    /// Exact line emitted by `crates/sion-asr/src/lib.rs` (ASR worker).
    fn segment_line() -> String {
        r#"{"type":"segment","text":"Bonjour tout le monde","t0":1000,"t1":2500}"#.to_owned()
    }

    #[test]
    fn un_segment_vivant_est_livre_avec_le_payload_v1() {
        // The gate is open and the session lives. A stop that did not happen
        // (`stopped = false`) must reject nothing.
        let segment = outgoing_segment(&segment_line(), &origin(), true, false)
            .expect("un segment vivant doit être publié");
        assert_eq!(segment.room, SESSION_ROOM);
        assert_eq!(segment.text_chars, 21);
        assert_eq!(segment.duration_ms, 1500);
        assert_eq!(
            segment.payload,
            json!({
                "text": "Bonjour tout le monde",
                "t0": 1000,
                "t1": 2500,
                "session": SESSION,
                "v": 1,
            })
        );
    }

    #[test]
    fn la_livraison_appelle_le_transport_au_point_de_envoyer_evenement() {
        let sent = RefCell::new(Vec::new());
        let delivery = deliver_segment(&segment_line(), &origin(), true, false, |room, event_type, payload| {
            sent.borrow_mut()
                .push((room.to_owned(), event_type.to_owned(), payload));
            true
        })
        .expect("segment livrable");
        assert!(delivery.delivered);
        assert_eq!(delivery.text_chars, 21);
        assert_eq!(delivery.duration_ms, 1500);
        let sent = sent.borrow();
        assert_eq!(sent.len(), 1, "le transport doit être appelé une fois");
        let (room, event_type, payload) = &sent[0];
        assert_eq!(room, SESSION_ROOM);
        assert_eq!(event_type, SEGMENT_EVENT_TYPE);
        assert_eq!(payload["session"], SESSION);
        assert_eq!(payload["v"], 1);
    }

    #[test]
    fn un_echec_du_transport_est_rendu_sans_texte() {
        let delivery = deliver_segment(&segment_line(), &origin(), true, false, |_, _, _| false)
            .expect("la décision reste livrable");
        assert!(!delivery.delivered);
        assert_eq!(delivery.text_chars, 21);
    }

    #[test]
    fn porte_fermee_ou_arret_reel_ne_livrent_rien() {
        let called = RefCell::new(0);
        for (allowed, stopped) in [(false, false), (true, true), (false, true)] {
            let delivery = deliver_segment(&segment_line(), &origin(), allowed, stopped, |_, _, _| {
                *called.borrow_mut() += 1;
                true
            });
            assert!(
                delivery.is_none(),
                "porte={allowed}, arrêt={stopped} ne doit rien livrer"
            );
        }
        assert_eq!(*called.borrow(), 0, "le transport ne doit jamais être invoqué");
    }

    #[test]
    fn texte_vide_autre_type_ligne_illisible_et_sans_session_sont_rejetes() {
        let cases = [
            r#"{"type":"segment","text":"   ","t0":0,"t1":1}"#.to_owned(),
            r#"{"type":"segment","text":"","t0":0,"t1":1}"#.to_owned(),
            r#"{"type":"ready"}"#.to_owned(),
            r#"{"type":"error","message":"boom"}"#.to_owned(),
            r#"{"type":"unknown"}"#.to_owned(),
            "pas du json".to_owned(),
        ];
        for line in cases {
            assert!(
                outgoing_segment(&line, &origin(), true, false).is_none(),
                "ligne acceptée à tort : {line}"
            );
        }
        // Missing session identifier: never an anonymous publication.
        for session in ["", "   "] {
            let origin = SegmentOrigin {
                voice_room: ROOM.into(),
                session_room: SESSION_ROOM.into(),
                session: session.into(),
            };
            assert!(outgoing_segment(&segment_line(), &origin, true, false).is_none());
        }
        // Missing session room: same refusal. The voice room alone is never
        // enough (destination = session_room only).
        for room in [String::new(), "   ".into()] {
            let origin = SegmentOrigin {
                voice_room: ROOM.into(),
                session_room: room,
                session: SESSION.into(),
            };
            assert!(outgoing_segment(&segment_line(), &origin, true, false).is_none());
        }
        let origin = SegmentOrigin {
            voice_room: ROOM.into(),
            session_room: SESSION_ROOM.into(),
            session: SESSION.into(),
        };
        assert_ne!(origin.session_room, origin.voice_room);
    }

    #[test]
    fn le_texte_est_nettoye_mais_jamais_tronque() {
        let line = r#"{"type":"segment","text":"  Salut  ","t0":10,"t1":20}"#;
        let segment = outgoing_segment(line, &origin(), true, false).expect("segment");
        assert_eq!(segment.payload["text"], "Salut");
        assert_eq!(segment.text_chars, 5);
    }

    #[test]
    fn une_fin_nest_envoyee_que_pour_la_session_exacte_du_salon() {
        let live = LiveSession {
            id: SESSION.into(),
            start: 1_000,
        };
        let (room, event_type, payload) =
            end_session_request(ROOM, Some(ROOM), SESSION, Some(&live), 5_000)
                .expect("la session exacte est envoyable");
        assert_eq!(room, ROOM);
        assert_eq!(event_type, SESSION_EVENT_TYPE);
        assert_eq!(
            payload,
            json!({ "action": "end", "id": SESSION, "ts": 5_000, "v": 1 })
        );

        // Stale id: the current session carries another id.
        let other = LiveSession {
            id: "session-b".into(),
            start: 2_000,
        };
        assert!(end_session_request(ROOM, Some(ROOM), SESSION, Some(&other), 5_000).is_none());
        // Finished or lost session: no current session any more.
        assert!(end_session_request(ROOM, Some(ROOM), SESSION, None, 5_000).is_none());
        // Wrong room or voice room left.
        assert!(
            end_session_request(ROOM, Some("!autre:sion.test"), SESSION, Some(&live), 5_000)
                .is_none()
        );
        assert!(end_session_request(ROOM, None, SESSION, Some(&live), 5_000).is_none());
        // Empty identifier or room.
        assert!(end_session_request(ROOM, Some(ROOM), "  ", Some(&live), 5_000).is_none());
        assert!(end_session_request("", Some(""), SESSION, Some(&live), 5_000).is_none());
    }
}

#[cfg(test)]
mod participation_tests {
    use super::{
        LiveSession, SESSION_FRESHNESS_MS, SessionAction, SessionChange, SessionEvent, Sessions,
        engine_should_run, should_propose, start_is_current,
    };

    const NOW: i64 = 1_800_000_000_000;

    fn event(action: SessionAction, id: &str, ts: i64) -> SessionEvent {
        SessionEvent {
            action,
            id: id.into(),
            ts,
        }
    }

    fn live(id: &str, start: i64) -> LiveSession {
        LiveSession {
            id: id.into(),
            start,
        }
    }

    #[test]
    fn une_session_active_suffit_sans_pair_arme() {
        let session = live("aaa", NOW - 60_000);
        let room = "!session:sion.test";
        assert!(engine_should_run(true, Some(room), None));
        assert!(engine_should_run(true, None, Some(&session)));
        // Without a local consent, even an active session starts nothing.
        assert!(!engine_should_run(false, Some(room), Some(&session)));
        // A v2 start alone, without a link, never allows the engine.
        assert!(!engine_should_run(true, None, None));
        assert!(!engine_should_run(true, Some("   "), None));
    }

    #[test]
    fn sans_session_un_pair_arme_propose_mais_ne_demarre_pas() {
        // The engine has no session to transcribe: it does not run.
        assert!(!engine_should_run(true, None, None));
        // On the other hand, the armed peer justifies a single proposal.
        assert!(should_propose(true, None, false, 1, false, false));
        assert!(!should_propose(true, None, false, 0, false, false));
        assert!(!should_propose(true, None, false, 1, true, false));
        assert!(!should_propose(false, None, false, 1, false, false));
        assert!(!should_propose(true, Some(&live("aaa", NOW)), false, 1, false, false));
        // A linked v2 session prevents any new proposal.
        assert!(!should_propose(true, None, true, 1, false, false));
        // A start of a peer is already active: wait for its link, no duplicate.
        assert!(!should_propose(true, None, false, 1, false, true));
    }

    #[test]
    fn le_start_le_plus_ancien_gagne_et_lid_departage() {
        let mut sessions = Sessions::default();
        assert_eq!(
            sessions.absorb(&event(SessionAction::Start, "bbb", NOW - 1_000), NOW),
            SessionChange::Started
        );
        // More recent: ignored.
        assert_eq!(
            sessions.absorb(&event(SessionAction::Start, "zzz", NOW - 500), NOW),
            SessionChange::Ignored
        );
        assert_eq!(sessions.current_id().as_deref(), Some("bbb"));
        // Older: replaces.
        assert_eq!(
            sessions.absorb(&event(SessionAction::Start, "aaa", NOW - 5_000), NOW),
            SessionChange::Started
        );
        assert_eq!(sessions.current_id().as_deref(), Some("aaa"));

        let mut tie = Sessions::default();
        assert_eq!(
            tie.absorb(&event(SessionAction::Start, "bbb", NOW - 1_000), NOW),
            SessionChange::Started
        );
        assert_eq!(
            tie.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW),
            SessionChange::Started
        );
        assert_eq!(tie.current_id().as_deref(), Some("aaa"));
        // The same start, replayed, changes nothing.
        assert_eq!(
            tie.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW),
            SessionChange::Ignored
        );
    }

    #[test]
    fn un_start_perime_ou_deja_termine_ne_ressuscite_pas() {
        let mut sessions = Sessions::default();
        assert_eq!(
            sessions.absorb(
                &event(SessionAction::Start, "old", NOW - SESSION_FRESHNESS_MS - 1),
                NOW
            ),
            SessionChange::Ignored
        );
        assert!(sessions.current().is_none());

        // Inclusive bound: exactly 12 h is still fresh, one more millisecond no
        // longer is.
        let mut boundary = Sessions::default();
        assert_eq!(
            boundary.absorb(
                &event(SessionAction::Start, "edge", NOW - SESSION_FRESHNESS_MS),
                NOW
            ),
            SessionChange::Started
        );

        assert_eq!(
            sessions.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW),
            SessionChange::Started
        );
        assert_eq!(
            sessions.absorb(&event(SessionAction::End, "aaa", NOW - 500), NOW),
            SessionChange::Ended
        );
        assert!(sessions.current().is_none());
        // Late echo or history: never comes back.
        assert_eq!(
            sessions.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW),
            SessionChange::Ignored
        );
        assert!(sessions.current().is_none());
    }

    #[test]
    fn un_end_pour_une_autre_session_ne_touche_pas_la_courante() {
        let mut sessions = Sessions::default();
        sessions.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW);
        assert_eq!(
            sessions.absorb(&event(SessionAction::End, "autre", NOW - 500), NOW),
            SessionChange::Ignored
        );
        assert_eq!(sessions.current_id().as_deref(), Some("aaa"));
    }

    #[test]
    fn le_changement_de_salon_efface_session_et_ids_termines() {
        let mut sessions = Sessions::default();
        sessions.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW);
        sessions.absorb(&event(SessionAction::End, "aaa", NOW - 500), NOW);
        sessions.absorb(&event(SessionAction::Start, "bbb", NOW - 400), NOW);
        sessions.clear();
        assert!(sessions.current().is_none());
        // After clear, a fresh start can be adopted again.
        assert_eq!(
            sessions.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW),
            SessionChange::Started
        );
    }

    #[test]
    fn un_demarrage_devenu_perime_est_abandonne_avant_installation() {
        // All the conditions of the start still hold.
        assert!(start_is_current(
            true,
            "!vocal:sion.test",
            Some("!vocal:sion.test"),
            "session-a",
            Some("session-a"),
            7,
            7
        ));
        // Disarmed while the model was loading.
        assert!(!start_is_current(
            false,
            "!vocal:sion.test",
            Some("!vocal:sion.test"),
            "session-a",
            Some("session-a"),
            7,
            7
        ));
        // Change of room.
        assert!(!start_is_current(
            true,
            "!vocal:sion.test",
            Some("!autre:sion.test"),
            "session-a",
            Some("session-a"),
            7,
            7
        ));
        // Session finished or replaced.
        assert!(!start_is_current(
            true,
            "!vocal:sion.test",
            Some("!vocal:sion.test"),
            "session-a",
            None,
            7,
            7
        ));
        assert!(!start_is_current(
            true,
            "!vocal:sion.test",
            Some("!vocal:sion.test"),
            "session-a",
            Some("session-b"),
            7,
            7
        ));
        // New generation (departure, reconnection, change of account).
        assert!(!start_is_current(
            true,
            "!vocal:sion.test",
            Some("!vocal:sion.test"),
            "session-a",
            Some("session-a"),
            7,
            8
        ));
    }
}

#[cfg(test)]
mod election_tests {
    use super::{
        ElectionDecision, LinkedSession, RecoveredLink, SESSION_FRESHNESS_MS, SegmentOrigin,
        V2Action, V2Change, V2Marker, V2Sessions, dead_transcript_link, deliver_segment,
        election_decision, end_v2_requests, engine_should_run, last_member_should_end_session,
        legacy_session_allowed, recovered_link_decision, v2_end_payload, v2_link_payload,
        v2_start_payload,
    };
    use serde_json::json;

    const VOICE: &str = "!vocal:sion.test";
    const SESSION_ROOM: &str = "!session:sion.test";

    fn marker(action: V2Action, id: &str, room: Option<&str>) -> V2Marker {
        V2Marker {
            action,
            id: id.into(),
            room: room.map(str::to_owned),
            parent: room.map(|_| VOICE.to_owned()),
            ts: 0,
            reason: None,
        }
    }

    fn start(id: &str) -> V2Marker {
        marker(V2Action::Start, id, None)
    }

    fn link(id: &str) -> V2Marker {
        marker(V2Action::Link, id, Some(SESSION_ROOM))
    }

    fn end(id: &str) -> V2Marker {
        marker(V2Action::End, id, None)
    }

    fn order(ts: i64, event_id: &str) -> (i64, String) {
        (ts, event_id.into())
    }

    /// Late clock of the computer: the local start (`~a`, 900) comes before the
    /// server start of a peer (1000), whereas the server received the local one
    /// after (1100). The echo must replace the local order, otherwise both
    /// sides create a room.
    #[test]
    fn l_echo_serveur_remplace_l_ordre_local_d_un_start() {
        let mut v2 = V2Sessions::default();
        v2.absorb(&start("a"), order(900, "~a"));
        v2.absorb(&start("b"), order(1000, "$b"));
        assert_eq!(election_decision(&v2, "a"), ElectionDecision::Create, "intérim local");
        assert_eq!(v2.absorb(&start("a"), order(1100, "$a")), V2Change::Start);
        assert_eq!(election_decision(&v2, "a"), ElectionDecision::Wait);
        assert_eq!(election_decision(&v2, "b"), ElectionDecision::Create);
    }

    /// Two rooms created: the local link (late clock) hid the link of the peer
    /// that arrived before the local echo. The server echo must switch to the
    /// oldest link on the server side, as for the peer, otherwise each one
    /// publishes its segments in a different room.
    #[test]
    fn deux_liens_concurrents_convergent_sur_l_ordre_serveur() {
        let other = "!autre:sion.test";
        let mut v2 = V2Sessions::default();
        assert_eq!(v2.absorb(&link("a"), order(950, "$local-link-a")), V2Change::Linked);
        let foreign = V2Marker { room: Some(other.into()), ..link("b") };
        assert_eq!(v2.absorb(&foreign, order(1000, "$lb")), V2Change::Ignored, "intérim local");
        assert_eq!(v2.absorb(&link("a"), order(1010, "$la")), V2Change::Linked);
        let linked = v2.link().unwrap();
        assert_eq!((linked.id.as_str(), linked.room.as_str()), ("b", other));

        // The local link really was the first: the echo confirms it without a
        // switch.
        let mut v2 = V2Sessions::default();
        v2.absorb(&link("a"), order(950, "$local-link-a"));
        v2.absorb(&foreign, order(1000, "$lb"));
        assert_eq!(v2.absorb(&link("a"), order(990, "$la")), V2Change::Ignored);
        assert_eq!(v2.link().map(|link| link.id.as_str()), Some("a"));

        // The end of the authoritative link does not promote a loser.
        assert_eq!(v2.absorb(&end("a"), order(2000, "$ea")), V2Change::Ended);
        assert!(v2.link().is_none());
        assert_eq!(v2.absorb(&link("c"), order(3000, "$lc")), V2Change::Linked);
    }

    #[test]
    fn deux_starts_concurrents_le_plus_ancien_gagne_et_le_perdant_ne_cree_pas() {
        let mut v2 = V2Sessions::default();
        // `ancien` arrives later, out of order: the server order decides.
        assert_eq!(v2.absorb(&start("recent"), order(200, "$b")), V2Change::Start);
        assert_eq!(v2.absorb(&start("ancien"), order(100, "$a")), V2Change::Start);
        assert_eq!(v2.oldest_start().map(|(id, _)| id), Some("ancien"));
        assert_eq!(election_decision(&v2, "ancien"), ElectionDecision::Create);
        assert_eq!(election_decision(&v2, "recent"), ElectionDecision::Wait);

        // The winner publishes its link: the loser creates nothing, it ends its
        // own id as `superseded`.
        assert_eq!(v2.absorb(&link("ancien"), order(300, "$c")), V2Change::Linked);
        assert_eq!(election_decision(&v2, "recent"), ElectionDecision::Superseded);
        assert_eq!(
            v2_end_payload("recent", None, "superseded", 400),
            json!({ "action": "end", "id": "recent", "reason": "superseded", "ts": 400, "v": 1 })
        );
        assert_eq!(v2.link().map(|link| link.id.as_str()), Some("ancien"));
    }

    #[test]
    fn le_link_est_autoritaire_sur_un_start_non_lie() {
        let mut v2 = V2Sessions::default();
        v2.absorb(&start("non-lie"), order(100, "$a"));
        assert_eq!(election_decision(&v2, "non-lie"), ElectionDecision::Create);
        // The first link, even with an id whose start was not seen, becomes the
        // session.
        assert_eq!(v2.absorb(&link("lie"), order(500, "$b")), V2Change::Linked);
        assert_eq!(v2.link().map(|link| link.id.as_str()), Some("lie"));
        assert_eq!(election_decision(&v2, "non-lie"), ElectionDecision::Superseded);
        // A start with an id that is not linked is ignored as soon as a link
        // exists.
        assert_eq!(v2.absorb(&start("tardif"), order(600, "$c")), V2Change::Ignored);
        assert!(!v2.is_oldest("tardif"));
        // A second link that arrives later does not replace the first one.
        let mut autre = link("autre");
        autre.room = Some("!autre-session:sion.test".into());
        assert_eq!(v2.absorb(&autre, order(700, "$d")), V2Change::Ignored);
        assert_eq!(v2.link().map(|link| link.room.as_str()), Some(SESSION_ROOM));
    }

    #[test]
    fn le_moteur_ne_demarre_qu_apres_le_lien() {
        let mut v2 = V2Sessions::default();
        v2.absorb(&start("s1"), order(100, "$a"));
        // A v2 start alone is not enough: no destination for the segments.
        assert!(!engine_should_run(true, v2.link().map(|link| link.room.as_str()), None));
        v2.absorb(&link("s1"), order(200, "$b"));
        assert!(engine_should_run(true, v2.link().map(|link| link.room.as_str()), None));
        assert_eq!(v2.link().map(|link| link.room.as_str()), Some(SESSION_ROOM));
    }

    #[test]
    fn un_end_v2_arrete_la_session() {
        let mut v2 = V2Sessions::default();
        v2.absorb(&link("s1"), order(100, "$a"));
        assert_eq!(v2.absorb(&end("s1"), order(200, "$b")), V2Change::Ended);
        assert!(v2.link().is_none());
        assert!(!engine_should_run(true, v2.link().map(|link| link.room.as_str()), None));
        // Neither a return through a start, nor a late link.
        assert_eq!(v2.absorb(&start("s1"), order(300, "$c")), V2Change::Ignored);
        assert_eq!(v2.absorb(&link("s1"), order(400, "$d")), V2Change::Ignored);
    }

    #[test]
    fn un_start_v1_est_ignore_quand_v2_est_lie() {
        let mut v2 = V2Sessions::default();
        assert!(legacy_session_allowed(&v2));
        v2.absorb(&link("s1"), order(100, "$a"));
        assert!(!legacy_session_allowed(&v2));
    }

    #[test]
    fn un_segment_ne_part_jamais_dans_le_salon_vocal() {
        let origin = SegmentOrigin {
            voice_room: VOICE.into(),
            session_room: SESSION_ROOM.into(),
            session: "s1".into(),
        };
        let sent = std::cell::RefCell::new(Vec::new());
        let delivery = deliver_segment(
            r#"{"type":"segment","text":"Bonjour","t0":10,"t1":20}"#,
            &origin,
            true,
            false,
            |room, event_type, payload| {
                sent.borrow_mut()
                    .push((room.to_owned(), event_type.to_owned(), payload));
                true
            },
        )
        .expect("segment livrable");
        assert!(delivery.delivered);
        let sent = sent.borrow();
        assert_eq!(sent.len(), 1);
        let (room, event_type, payload) = &sent[0];
        assert_eq!(room, SESSION_ROOM);
        assert_ne!(room, VOICE);
        assert_eq!(*event_type, "com.sion.transcript");
        assert_eq!(
            *payload,
            json!({ "text": "Bonjour", "t0": 10, "t1": 20, "session": "s1", "v": 1 })
        );
    }

    #[test]
    fn la_fin_v2_ecrit_dans_le_vocal_et_dans_le_salon_de_session() {
        let link = LinkedSession {
            id: "s1".into(),
            room: SESSION_ROOM.into(),
            parent: VOICE.into(),
            order: (100, "$a".into()),
        };
        let requetes = end_v2_requests(VOICE, Some(VOICE), "s1", Some(&link), true, 5_000)
            .expect("fin envoyable");
        assert_eq!(requetes.len(), 2);
        assert_eq!(requetes[0].0, VOICE);
        assert_eq!(requetes[0].1, "com.sion.transcript.session.v2");
        assert_eq!(
            requetes[0].2,
            json!({
                "action": "end", "id": "s1", "room": SESSION_ROOM,
                "reason": "call_ended", "ts": 5_000, "v": 1
            })
        );
        assert_eq!(requetes[1].0, SESSION_ROOM);
        assert_eq!(requetes[1].1, "com.sion.transcript.session");
        assert_eq!(
            requetes[1].2,
            json!({ "action": "end", "id": "s1", "ts": 5_000, "v": 1 })
        );
        // Not a member of the session room: only the voice marker leaves.
        let sans_adhesion = end_v2_requests(VOICE, Some(VOICE), "s1", Some(&link), false, 5_000)
            .expect("fin envoyable sans adhésion");
        assert_eq!(sans_adhesion.len(), 1);
        assert_eq!(sans_adhesion[0].0, VOICE);
        assert_eq!(sans_adhesion[0].1, "com.sion.transcript.session.v2");
        // Wrong session, wrong voice room or missing link: nothing is sent.
        assert!(end_v2_requests(VOICE, Some(VOICE), "autre", Some(&link), true, 1).is_none());
        assert!(end_v2_requests(VOICE, Some("!autre:hs"), "s1", Some(&link), true, 1).is_none());
        assert!(end_v2_requests(VOICE, Some(VOICE), "s1", None, true, 1).is_none());
    }

    #[test]
    fn un_salon_de_session_deja_utilise_nest_jamais_abandonne() {
        use super::should_abandon_created;
        // Loser never linked: legitimate abandonment.
        assert!(should_abandon_created("perdant", "gagnant", false, false));
        // The local room has already been the authoritative link: history, keep
        // it.
        assert!(!should_abandon_created("lie", "plus-ancien", false, true));
        // Finished session: nothing left to abandon.
        assert!(!should_abandon_created("finie", "autre", true, false));
        // The winning link is the local one: nothing to do.
        assert!(!should_abandon_created("nous", "nous", false, false));
    }

    #[test]
    fn la_fin_desarme_une_seule_fois() {
        use super::end_requires_disarm;
        // Armed or waiting: the end must publish the disarming.
        assert!(end_requires_disarm(true, false, false));
        assert!(end_requires_disarm(false, true, false));
        assert!(end_requires_disarm(false, false, true));
        // State already fallen back (late echo): nothing to replay.
        assert!(!end_requires_disarm(false, false, false));
    }

    #[test]
    fn un_start_de_pair_actif_bloque_une_seconde_proposition() {
        let mut v2 = V2Sessions::default();
        assert!(!v2.has_foreign_start(None));
        v2.absorb(&start("pair"), order(100, "$a"));
        assert!(v2.has_foreign_start(None));
        assert!(v2.has_foreign_start(Some("nous")));
        assert!(!v2.has_foreign_start(Some("pair")));
        // Once the peer has ended, no active start is left.
        v2.absorb(&end("pair"), order(200, "$b"));
        assert!(!v2.has_foreign_start(None));
    }

    #[test]
    fn un_lien_vide_les_starts_et_la_fin_libere_la_proposition() {
        let mut v2 = V2Sessions::default();
        v2.absorb(&start("a"), order(100, "$a"));
        v2.absorb(&start("b"), order(200, "$b"));
        assert!(v2.has_foreign_start(Some("b")));
        // `a` wins and publishes its link: the start of the loser `b` (never
        // ended) must not stay and block the next start.
        assert_eq!(v2.absorb(&link("a"), order(300, "$c")), V2Change::Linked);
        assert_eq!(v2.oldest_start(), None);
        assert!(!v2.has_foreign_start(Some("b")));
        // End of the session: nothing blocks a new proposal any more.
        assert_eq!(v2.absorb(&end("a"), order(400, "$d")), V2Change::Ended);
        assert!(!v2.has_foreign_start(None));
        // The loser can start again (its start was never ended).
        assert_eq!(v2.absorb(&start("b"), order(500, "$e")), V2Change::Start);
        assert_eq!(election_decision(&v2, "b"), ElectionDecision::Create);
    }

    #[test]
    fn un_start_perime_ne_bloque_ni_la_proposition_ni_l_election() {
        let now = 1_000_000;
        let mut v2 = V2Sessions::default();
        // Leftover of a crash 3 min ago: no longer "active".
        v2.absorb(&start("vieux"), order(now - 180_000, "$a"));
        v2.absorb(&start("nous"), order(now - 1_000, "$b"));
        v2.prune_stale_starts(now);
        assert!(!v2.has_foreign_start(Some("nous")));
        assert_eq!(election_decision(&v2, "nous"), ElectionDecision::Create);
    }

    #[test]
    fn un_start_de_trente_secondes_bloque_toujours() {
        let now = 1_000_000;
        let mut v2 = V2Sessions::default();
        v2.absorb(&start("pair"), order(now - 30_000, "$a"));
        v2.absorb(&start("nous"), order(now - 1_000, "$b"));
        v2.prune_stale_starts(now);
        assert!(v2.has_foreign_start(Some("nous")));
        assert_eq!(election_decision(&v2, "nous"), ElectionDecision::Wait);
    }

    #[test]
    fn le_lien_v2_devient_le_start_affiche_par_la_banniere() {
        use sion_matrix::EvenementSion;
        let event = |action: &str| EvenementSion {
            salon: VOICE.into(),
            event_id: format!("$v2-{action}"),
            type_: "com.sion.transcript.session.v2".into(),
            sender: "@camille:sion.test".into(),
            ts: 100,
            content: json!({
                "action": action, "id": "s1", "room": SESSION_ROOM,
                "parent": VOICE, "ts": 100, "v": 1
            }),
        };
        let start = super::marker_as_session_event(&event("link")).expect("projection");
        assert_eq!(start.type_, "com.sion.transcript.session");
        assert_eq!(start.content["action"], "start");
        assert_eq!(start.content["id"], "s1");
        assert_eq!(start.content["com.sion.transcript.room"], SESSION_ROOM);
        let end = super::marker_as_session_event(&event("end")).expect("projection fin");
        assert_eq!(end.content["action"], "end");
        // A v2 start alone shows nothing: the link decides.
        assert!(super::marker_as_session_event(&event("start")).is_none());
    }

    #[test]
    fn les_payloads_v2_sont_content_free() {
        assert_eq!(
            v2_start_payload("s1", 7),
            json!({ "action": "start", "id": "s1", "ts": 7, "v": 1 })
        );
        assert_eq!(
            v2_link_payload("s1", SESSION_ROOM, VOICE, 8),
            json!({
                "action": "link", "id": "s1", "room": SESSION_ROOM,
                "parent": VOICE, "ts": 8, "v": 1
            })
        );
    }

    #[test]
    fn un_lien_d_historique_n_est_repris_que_s_il_est_vivant() {
        let now = 1_800_000_000_000;
        // A peer still armed covers the session: join it.
        assert_eq!(
            recovered_link_decision(now - 60_000, now, true, false),
            RecoveredLink::Adopt
        );
        // Nobody armed any more: the session outlived the end of the call.
        assert_eq!(
            recovered_link_decision(now - 60_000, now, false, false),
            RecoveredLink::EndStale
        );
        // The window of the UI (12 h) also holds for the engine, even with an
        // armed peer: it is a leftover of the day before.
        assert_eq!(
            recovered_link_decision(now - SESSION_FRESHNESS_MS - 1, now, true, false),
            RecoveredLink::EndStale
        );
        // Seen live during the call: never a leftover, however old it is.
        assert_eq!(
            recovered_link_decision(now - SESSION_FRESHNESS_MS - 1, now, false, true),
            RecoveredLink::Adopt
        );
    }

    #[test]
    fn un_lien_sans_aucun_membre_apres_le_bareme_est_mort() {
        // All sendings used, link still current, no member: dead.
        assert!(dead_transcript_link(true, true, false, 0));
        // The user is a member: the session lives, it is not a leftover.
        assert!(!dead_transcript_link(true, true, true, 0));
        // Another joined member can still invite.
        assert!(!dead_transcript_link(true, true, false, 1));
        // No longer waiting or link replaced: nothing to end.
        assert!(!dead_transcript_link(false, true, false, 0));
        assert!(!dead_transcript_link(true, false, false, 0));
    }

    #[test]
    fn retirer_ma_participation_termine_le_lien_si_je_suis_le_dernier() {
        // Last joined member of the session still linked to the voice room:
        // end.
        assert!(last_member_should_end_session(
            Some("s1"),
            Some(SESSION_ROOM),
            "s1",
            SESSION_ROOM,
            0
        ));
        // Another member stays: their session is not ended.
        assert!(!last_member_should_end_session(
            Some("s1"),
            Some(SESSION_ROOM),
            "s1",
            SESSION_ROOM,
            2
        ));
        // The session is no longer the current link: nothing to publish.
        assert!(!last_member_should_end_session(
            Some("autre"),
            Some(SESSION_ROOM),
            "s1",
            SESSION_ROOM,
            0
        ));
        assert!(!last_member_should_end_session(
            None,
            None,
            "s1",
            SESSION_ROOM,
            0
        ));
    }
}

#[cfg(test)]
mod publish_tests {
    use super::{SegmentOrigin, spawn_reader};
    use crate::backend::Event;
    use crate::sync_ext::LockExt;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    fn origin() -> SegmentOrigin {
        SegmentOrigin {
            voice_room: "!vocal:sion.test".into(),
            session_room: "!session:sion.test".into(),
            session: "session".into(),
        }
    }

    fn segment(index: usize) -> String {
        format!(r#"{{"type":"segment","text":"phrase {index}","t0":{index},"t1":{}}}"#, index + 1)
    }

    fn wait_until(deadline: Duration, done: impl Fn() -> bool) {
        let until = Instant::now() + deadline;
        while Instant::now() < until && !done() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// The engine broadcasts like `broadcast_json`: channel of 32 lines and
    /// subscriber removed as soon as a sending finds the channel full. A slow
    /// Matrix must neither unplug the reader nor lose a segment.
    #[test]
    fn a_slow_transport_never_gets_the_reader_evicted() {
        let (engine, receiver) = std::sync::mpsc::sync_channel::<String>(32);
        let sent = Arc::new(Mutex::new(Vec::<String>::new()));
        let capture = sent.clone();
        let stopped = Arc::new(AtomicBool::new(false));
        let reader = spawn_reader(
            receiver,
            origin(),
            async_channel::unbounded().0,
            Arc::new(AtomicBool::new(true)),
            stopped.clone(),
            Box::new(move |_, _, payload| {
                std::thread::sleep(Duration::from_millis(5));
                capture.lock_or_recover().push(payload["text"].as_str().unwrap().to_owned());
                true
            }),
        )
        .unwrap();
        for index in 0..200 {
            if engine.try_send(segment(index)).is_err() {
                panic!("segment {index}: canal plein, le moteur aurait retiré le lecteur");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        wait_until(Duration::from_secs(10), || sent.lock_or_recover().len() == 200);
        stopped.store(true, Ordering::Release);
        reader.join().unwrap();
        let sent = sent.lock_or_recover();
        let expected: Vec<String> = (0..200).map(|index| format!("phrase {index}")).collect();
        assert_eq!(*sent, expected, "tous les segments, dans l'ordre");
    }

    #[test]
    fn a_refused_send_is_retried_before_being_reported() {
        let (engine, receiver) = std::sync::mpsc::sync_channel::<String>(32);
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let (events, failures) = async_channel::unbounded();
        let stopped = Arc::new(AtomicBool::new(false));
        let reader = spawn_reader(
            receiver,
            origin(),
            events,
            Arc::new(AtomicBool::new(true)),
            stopped.clone(),
            // Transient refusal: the second sending goes through.
            Box::new(move |_, _, _| counter.fetch_add(1, Ordering::AcqRel) >= 1),
        )
        .unwrap();
        engine.send(segment(0)).unwrap();
        wait_until(Duration::from_secs(5), || calls.load(Ordering::Acquire) >= 2);
        stopped.store(true, Ordering::Release);
        reader.join().unwrap();
        assert_eq!(calls.load(Ordering::Acquire), 2);
        assert!(
            !std::iter::from_fn(|| failures.try_recv().ok())
                .any(|event| matches!(event, Event::Failed { .. })),
            "un envoi rattrapé n'affiche aucune erreur"
        );
    }

    #[test]
    fn a_closed_gate_drops_segments_without_calling_the_transport() {
        let (engine, receiver) = std::sync::mpsc::sync_channel::<String>(32);
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let stopped = Arc::new(AtomicBool::new(false));
        let reader = spawn_reader(
            receiver,
            origin(),
            async_channel::unbounded().0,
            Arc::new(AtomicBool::new(false)),
            stopped.clone(),
            Box::new(move |_, _, _| {
                counter.fetch_add(1, Ordering::AcqRel);
                true
            }),
        )
        .unwrap();
        engine.send(segment(0)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        stopped.store(true, Ordering::Release);
        reader.join().unwrap();
        assert_eq!(calls.load(Ordering::Acquire), 0);
    }
}

#[cfg(test)]
mod engine_route_tests {
    use super::{SEGMENT_EVENT_TYPE, SegmentOrigin, spawn_reader};
    use crate::sync_ext::LockExt;
    use serde_json::Value;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// Real end to end: `SION_TEST_ASR_MODEL` = installed GGUF,
    /// `SION_TEST_ASR_PCM` = mono 48 kHz f32le. The test goes through the
    /// direct route used by `Session::start` (native tap → Silero → Parakeet),
    /// then through the shared reader with a fake transport at the
    /// `core.envoyer_evenement` point. Ignored by default: heavy model,
    /// synthetic audio provided by the launcher (`espeak-ng` + stdlib
    /// resampling).
    #[test]
    #[ignore = "nécessite SION_TEST_ASR_MODEL et SION_TEST_ASR_PCM"]
    fn real_tap_and_parakeet_reach_the_fake_transport_through_the_reader() {
        let model = std::env::var("SION_TEST_ASR_MODEL").expect("SION_TEST_ASR_MODEL");
        let pcm_path = std::env::var("SION_TEST_ASR_PCM").expect("SION_TEST_ASR_PCM");
        let bytes = std::fs::read(&pcm_path).expect("lecture PCM");
        let samples: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        assert!(samples.len() > 48_000, "PCM trop court");
        let vad = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../src-tauri/resources/silero-vad-v6.2-F32.gguf");
        assert!(vad.is_file(), "VAD introuvable: {}", vad.display());

        sion_asr::shutdown();
        let receiver = sion_asr::start(model, "fr".into(), Some(vad)).expect("démarrage direct");

        let stopped = Arc::new(AtomicBool::new(false));
        let publish = Arc::new(AtomicBool::new(false));
        let sent = Arc::new(Mutex::new(Vec::<(&'static str, String, Value)>::new()));
        let events = async_channel::unbounded().0;
        let capture = sent.clone();
        let reader = spawn_reader(
            receiver,
            SegmentOrigin {
                voice_room: "!vocal:sion.test".into(),
                session_room: "!session:sion.test".into(),
                session: "session-e2e".into(),
            },
            events,
            publish.clone(),
            stopped.clone(),
            Box::new(move |room, event_type, payload| {
                capture
                    .lock_or_recover()
                    .push((event_type, room.to_owned(), payload));
                true
            }),
        )
        .expect("lecteur");

        // The direct start left the capture closed: replay the validation
        // (room/session already fixed here) then open the publication gate,
        // exactly like `voice.rs`.
        sion_asr::note_native_mic_enabled(true);
        publish.store(true, Ordering::Release);

        for frame in samples.chunks(480) {
            if frame.len() == 480 {
                let scaled: Vec<f32> = frame.iter().map(|s| s * 32768.0).collect();
                sion_native_audio::transcription_tap::forward(&scaled);
            }
            // Real pace: the tap has a channel limited to 64 frames.
            std::thread::sleep(Duration::from_millis(10));
        }
        // End of the utterance: closes the current segment (simulated
        // hangover).
        sion_asr::note_native_mic_enabled(false);

        let deadline = Instant::now() + Duration::from_secs(120);
        while Instant::now() < deadline && sent.lock_or_recover().is_empty() {
            std::thread::sleep(Duration::from_millis(100));
        }
        stopped.store(true, Ordering::Release);
        let _ = reader.join();
        sion_asr::shutdown();

        let sent = sent.lock_or_recover();
        let (event_type, room, payload) = sent
            .first()
            .expect("aucun segment livré au transport par le lecteur réel");
        assert_eq!(*event_type, SEGMENT_EVENT_TYPE);
        assert_eq!(room, "!session:sion.test");
        assert_eq!(payload["session"], "session-e2e");
        assert_eq!(payload["v"], 1);
        let text = payload["text"].as_str().unwrap_or_default();
        assert!(!text.trim().is_empty(), "texte vide");
        assert!(payload["t0"].is_i64() && payload["t1"].is_i64());
        assert!(
            payload["t1"].as_i64().unwrap_or(0) > payload["t0"].as_i64().unwrap_or(0),
            "durée de segment invalide"
        );
    }
}

/// Constants and pure parsers of the v2 markers.
#[cfg(test)]
mod contract_tests {
    use super::{
        JOIN_REQUEST_EVENT_TYPE, JoinRequest, V2Action, V2Marker, V2_MARKER_EVENT_TYPE,
        parse_join_request, parse_v2_marker,
    };
    use sion_matrix::EvenementSion;
    use serde_json::{Value, json};

    fn event(type_: &str, ts: i64, content: Value) -> EvenementSion {
        EvenementSion {
            salon: "!vocal:sion.test".into(),
            event_id: format!("$evt-{ts}"),
            type_: type_.into(),
            sender: "@alice:sion.test".into(),
            ts,
            content,
        }
    }

    #[test]
    fn les_trois_actions_v2_valides_sont_acceptees() {
        let start = parse_v2_marker(&event(
            V2_MARKER_EVENT_TYPE,
            10,
            json!({"action": "start", "id": "s1", "ts": 10, "v": 1}),
        ))
        .expect("start valide");
        assert_eq!(
            start,
            V2Marker {
                action: V2Action::Start,
                id: "s1".into(),
                room: None,
                parent: None,
                ts: 10,
                reason: None,
            }
        );
        let link = parse_v2_marker(&event(
            V2_MARKER_EVENT_TYPE,
            11,
            json!({"action": "link", "id": "s1", "room": "!session:hs", "parent": "!vocal:hs", "ts": 11, "v": 1}),
        ))
        .expect("link valide");
        assert_eq!(link.action, V2Action::Link);
        assert_eq!(link.room.as_deref(), Some("!session:hs"));
        assert_eq!(link.parent.as_deref(), Some("!vocal:hs"));
        let end = parse_v2_marker(&event(
            V2_MARKER_EVENT_TYPE,
            12,
            json!({"action": "end", "id": "s1", "room": "!session:hs", "reason": "superseded", "ts": 12, "v": 1}),
        ))
        .expect("end valide");
        assert_eq!(end.action, V2Action::End);
        assert_eq!(end.reason.as_deref(), Some("superseded"));
    }

    #[test]
    fn un_marqueur_v2_invalide_est_ignore() {
        let invalides = [
            // Missing or different version.
            json!({"action": "start", "id": "s1", "ts": 1}),
            json!({"action": "start", "id": "s1", "ts": 1, "v": 2}),
            // Unknown or missing action.
            json!({"action": "pause", "id": "s1", "ts": 1, "v": 1}),
            json!({"id": "s1", "ts": 1, "v": 1}),
            // Identifiant vide.
            json!({"action": "start", "id": "  ", "ts": 1, "v": 1}),
            // `link` without a room, without a parent, or both.
            json!({"action": "link", "id": "s1", "parent": "!vocal:hs", "ts": 1, "v": 1}),
            json!({"action": "link", "id": "s1", "room": "!session:hs", "ts": 1, "v": 1}),
            json!({"action": "link", "id": "s1", "ts": 1, "v": 1}),
        ];
        for contenu in invalides {
            assert!(
                parse_v2_marker(&event(V2_MARKER_EVENT_TYPE, 1, contenu.clone())).is_none(),
                "payload accepté à tort : {contenu}"
            );
        }
        // The v1 type never becomes a v2 marker.
        assert!(
            parse_v2_marker(&event(
                super::SESSION_EVENT_TYPE,
                1,
                json!({"action": "start", "id": "s1", "ts": 1, "v": 1})
            ))
            .is_none()
        );
    }

    #[test]
    fn une_demande_de_join_exige_action_version_et_salon() {
        let valide = parse_join_request(&event(
            JOIN_REQUEST_EVENT_TYPE,
            20,
            json!({"action": "join", "id": "s1", "room": "!session:hs", "ts": 20, "v": 1}),
        ))
        .expect("demande valide");
        assert_eq!(
            valide,
            JoinRequest {
                id: "s1".into(),
                room: "!session:hs".into(),
                ts: 20,
            }
        );
        let invalides = [
            json!({"action": "leave", "id": "s1", "room": "!session:hs", "v": 1}),
            json!({"action": "join", "id": "s1", "room": "!session:hs"}),
            json!({"action": "join", "id": "", "room": "!session:hs", "v": 1}),
            json!({"action": "join", "id": "s1", "v": 1}),
        ];
        for contenu in invalides {
            assert!(
                parse_join_request(&event(JOIN_REQUEST_EVENT_TYPE, 20, contenu.clone())).is_none(),
                "payload accepté à tort : {contenu}"
            );
        }
    }
}

#[cfg(test)]
mod lot2_tests {
    use super::{
        AutoAcceptDecision, AutoAcceptRefusal, CONSENT_TTL_MS, InviteFacts, JOIN_REQUEST_BACKOFF_MS,
        LocalInviteState, LinkedSession, PendingConsent, PendingConsents, PostJoinDecision,
        PostJoinFacts, PostJoinRefusal, ResponderBook, auto_accept_decision, join_request_delay_ms,
        join_request_payload, post_join_decision, should_invite_requester,
    };
    use serde_json::json;

    const NOW: i64 = 1_800_000_000_000;
    const VOICE: &str = "!vocal:sion.test";
    const ROOM: &str = "!session:sion.test";
    const SESSION: &str = "session-a";

    fn link() -> LinkedSession {
        LinkedSession {
            id: SESSION.into(),
            room: ROOM.into(),
            parent: VOICE.into(),
            order: (1, "$link".into()),
        }
    }

    fn consent(now: i64) -> PendingConsent {
        PendingConsent::new(SESSION, ROOM, VOICE, now)
    }

    fn facts<'a>(session: &'a str, parent: &'a str) -> InviteFacts<'a> {
        InviteFacts {
            room_type: Some("com.sion.transcript"),
            custom_v: Some(1),
            custom_parent: Some(parent),
            custom_session: Some(session),
            encryption: Some("m.megolm.v1.aes-sha2"),
            join_rule: Some("invite"),
            inviter: Some("@camille:sion.test"),
            inviter_joined_voice: true,
            inviter_in_call: true,
        }
    }

    fn local<'a>(consent: Option<&'a PendingConsent>, linked: Option<&'a LinkedSession>) -> LocalInviteState<'a> {
        LocalInviteState {
            now: NOW,
            voice_room: Some(VOICE),
            linked_session: linked,
            session_ended: false,
            consent,
        }
    }

    #[test]
    fn une_invitation_valide_est_acceptee() {
        let pending = consent(NOW);
        let linked = link();
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Accept
        );
        // `join_rules` missing from the stripped state is still acceptable.
        let mut sans_regle = facts(SESSION, VOICE);
        sans_regle.join_rule = None;
        assert_eq!(
            auto_accept_decision(&sans_regle, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Accept
        );
    }

    #[test]
    fn type_parent_session_terminee_et_chiffrement_sont_refuses() {
        let pending = consent(NOW);
        let linked = link();
        let mut mauvais_type = facts(SESSION, VOICE);
        mauvais_type.room_type = Some("m.space");
        assert_eq!(
            auto_accept_decision(&mauvais_type, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongType)
        );
        assert_eq!(
            auto_accept_decision(&facts(SESSION, "!autre:sion.test"), &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongParent)
        );
        assert_eq!(
            auto_accept_decision(&facts("session-b", VOICE), &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongSession)
        );
        let mut terminee = local(Some(&pending), Some(&linked));
        terminee.session_ended = true;
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &terminee),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::SessionEnded)
        );
        // The end has already removed the link: the refusal stays the same.
        let mut terminee_sans_lien = local(Some(&pending), None);
        terminee_sans_lien.session_ended = true;
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &terminee_sans_lien),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::SessionEnded)
        );
        let mut sans_chiffrement = facts(SESSION, VOICE);
        sans_chiffrement.encryption = None;
        assert_eq!(
            auto_accept_decision(&sans_chiffrement, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::MissingEncryption)
        );
        let mut mauvaise_regle = facts(SESSION, VOICE);
        mauvaise_regle.join_rule = Some("public");
        assert_eq!(
            auto_accept_decision(&mauvaise_regle, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::JoinRulesNotInvite)
        );
    }

    #[test]
    fn le_consentement_local_est_la_garde_de_consentement() {
        let linked = link();
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &local(None, Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::NoConsent)
        );
        let expire = PendingConsent {
            expires: NOW - 1,
            ..consent(NOW)
        };
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &local(Some(&expire), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::ConsentExpired)
        );
        // A consent for another session room covers nothing.
        let autre = PendingConsent::new(SESSION, "!autre:sion.test", VOICE, NOW);
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &local(Some(&autre), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongSession)
        );
        // Without a voice state or a link, wait: the invitation can be
        // evaluated again when entering the call.
        let sans_voix = LocalInviteState {
            voice_room: None,
            ..local(None, None)
        };
        assert_eq!(auto_accept_decision(&facts(SESSION, VOICE), &sans_voix), AutoAcceptDecision::Wait);
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &local(None, None)),
            AutoAcceptDecision::Wait
        );
    }

    #[test]
    fn linvitant_doit_etre_membre_du_vocal_et_present_dans_lappel() {
        let pending = consent(NOW);
        let linked = link();
        let mut absent_appel = facts(SESSION, VOICE);
        absent_appel.inviter_in_call = false;
        assert_eq!(
            auto_accept_decision(&absent_appel, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::InviterNotInCall)
        );
        let mut parti_vocal = facts(SESSION, VOICE);
        parti_vocal.inviter_joined_voice = false;
        assert_eq!(
            auto_accept_decision(&parti_vocal, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::InviterNotMember)
        );
        let mut sans_invitant = facts(SESSION, VOICE);
        sans_invitant.inviter = None;
        assert_eq!(
            auto_accept_decision(&sans_invitant, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::MissingInviter)
        );
    }

    #[test]
    fn les_verifications_post_join_imposent_joined_invite_et_megolm() {
        let valide = PostJoinFacts {
            parent: Some(VOICE),
            session: Some(SESSION),
            expected_parent: VOICE,
            expected_session: SESSION,
            history_visibility: Some("joined"),
            join_rule: Some("invite"),
            encrypted: true,
        };
        assert_eq!(post_join_decision(&valide), PostJoinDecision::Keep);
        for (facts, motif) in [
            (PostJoinFacts { parent: Some("!autre:sion.test"), ..valide.clone() }, PostJoinRefusal::WrongParent),
            (PostJoinFacts { session: Some("session-b"), ..valide.clone() }, PostJoinRefusal::WrongSession),
            (PostJoinFacts { history_visibility: Some("shared"), ..valide.clone() }, PostJoinRefusal::HistoryNotJoined),
            (PostJoinFacts { history_visibility: None, ..valide.clone() }, PostJoinRefusal::HistoryNotJoined),
            (PostJoinFacts { join_rule: Some("public"), ..valide.clone() }, PostJoinRefusal::JoinRuleNotInvite),
            (PostJoinFacts { encrypted: false, ..valide.clone() }, PostJoinRefusal::NotEncrypted),
        ] {
            assert_eq!(post_join_decision(&facts), PostJoinDecision::LeaveAndForget(motif));
        }
    }

    #[test]
    fn le_repondant_deduit_et_ne_invite_quun_participant() {
        assert!(should_invite_requester(true, true, false, true, None, false));
        assert!(!should_invite_requester(false, true, false, true, None, false));
        assert!(!should_invite_requester(true, false, false, true, None, false));
        assert!(!should_invite_requester(true, true, true, true, None, false));
        assert!(!should_invite_requester(true, true, false, false, None, false));
        assert!(!should_invite_requester(true, true, false, true, Some("join"), false));
        assert!(!should_invite_requester(true, true, false, true, Some("invite"), false));
        assert!(!should_invite_requester(true, true, false, true, None, true));
        // A "leave" does not prevent the invitation.
        assert!(should_invite_requester(true, true, false, true, Some("leave"), false));

        let mut book = ResponderBook::default();
        assert!(book.begin(SESSION, "@lou:sion.test"));
        assert!(!book.begin(SESSION, "@lou:sion.test"));
        assert!(book.begin("session-b", "@lou:sion.test"));
        book.forget_session(SESSION);
        assert!(book.begin(SESSION, "@lou:sion.test"));
    }

    #[test]
    fn la_demande_est_reemise_selon_le_backoff_puis_attend_un_clic() {
        assert_eq!(JOIN_REQUEST_BACKOFF_MS, [5_000, 15_000, 45_000]);
        assert_eq!(join_request_delay_ms(0), Some(5_000));
        assert_eq!(join_request_delay_ms(1), Some(15_000));
        assert_eq!(join_request_delay_ms(2), Some(45_000));
        assert_eq!(join_request_delay_ms(3), None);
        assert_eq!(
            join_request_payload(SESSION, ROOM, 42),
            json!({"action": "join", "id": SESSION, "room": ROOM, "ts": 42, "v": 1})
        );
    }

    #[test]
    fn un_consentement_persiste_survit_a_un_redemarrage() {
        // The file of the profile is read as it is: an invitation that arrives
        // after the restart is still covered.
        let pending = consent(NOW);
        let texte = serde_json::to_string(&pending).expect("consentement sérialisé");
        let relu: PendingConsent = serde_json::from_str(&texte).expect("consentement relu");
        assert_eq!(relu, pending);
        let linked = link();
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &local(Some(&relu), Some(&linked))),
            AutoAcceptDecision::Accept
        );
    }

    #[test]
    fn la_fin_dune_session_oublie_tous_ses_consentements() {
        let mut consents = PendingConsents::default();
        consents.remember(consent(NOW));
        consents.remember(PendingConsent::new("session-b", ROOM, VOICE, NOW));
        consents.forget_session(SESSION);
        assert!(consents.get(SESSION, ROOM, VOICE, NOW).is_none());
        assert_eq!(consents.len(), 1);
        assert!(consents.get("session-b", ROOM, VOICE, NOW).is_some());
    }

    #[test]
    fn un_consentement_expire_ou_remplace_ne_sapplique_plus() {
        let mut consents = PendingConsents::default();
        consents.remember(consent(NOW));
        assert!(consents.get(SESSION, ROOM, VOICE, NOW + 1).is_some());
        assert!(consents.get(SESSION, ROOM, VOICE, NOW + CONSENT_TTL_MS).is_none());
        assert!(consents.get(SESSION, ROOM, "!autre:sion.test", NOW).is_none());
        consents.remember(consent(NOW + 5));
        assert_eq!(consents.len(), 1);
        consents.forget(SESSION, ROOM);
        assert!(consents.is_empty());
    }
}
