//! Native LiveKit transport. MatrixRTC owns membership and media keys;
//! libwebrtc owns capture/playout and the shared Sion RNNoise processor.
use crate::i18n::t;
use crate::sync_ext::LockExt;
use anyhow::{Context, Result};
use futures_util::StreamExt;
use gpui::RenderImage;
use livekit::{
    e2ee::{
        E2eeOptions, EncryptionType,
        key_provider::{KeyDerivationAlgorithm, KeyProvider, KeyProviderOptions},
    },
    options::TrackPublishOptions,
    prelude::*,
};
use livekit::webrtc::{
    desktop_capturer::{CaptureError, CaptureSource, DesktopCapturer},
    stats::{InboundRtpStats, RtcStats},
    video_source::native::NativeVideoSource,
};
use livekit::track::VideoQuality;
use serde_json::{Value, json};
use sion_matrix::{CoeurMatrix, Meme, Son};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use crate::publish_options::{camera_publish_options, mic_publish_options};
use crate::screenshare_options::{
    ScreenShareConfig, fit_screenshare_dimensions, resolve_share_codec, screenshare_config,
    screenshare_publish_options_for,
};
use crate::video_budget::{
    FrameClass, PendingFrames, StreamInfo, SubscriptionCommand, VideoAdmission,
};
use crate::video_watchdog::StallAction;
use crate::{backend::Event, config::Preferences};

#[path = "voice_settings.rs"]
mod settings;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoiceSnapshot {
    pub room: Option<String>,
    pub connecting: bool,
    pub reconnecting: bool,
    /// Automatic resumption of the lost room: `attempt == 0` before the first
    /// attempt, then the number of the last scheduled one. `None` outside a
    /// resumption.
    pub reprise: Option<RepriseVocale>,
    /// LiveKit session really established: `participants` is authoritative for
    /// the list of the people present (it is filled by `RoomEvent::Connected`).
    pub connected: bool,
    /// Exact LiveKit identity of this device (`@user:server:DEVICE`), set at
    /// the connection and erased at the disconnection. It tells the local line
    /// from that of another device of the same account; `None` outside a
    /// session or while joining, when the aggregated Matrix list stays the only
    /// source.
    pub local_identity: Option<String>,
    pub muted: bool,
    pub deafened: bool,
    pub sharing: bool,
    /// Screen capture being prepared: the system picker may take long, the UI
    /// shows "starting…" and a second click cancels.
    pub share_starting: bool,
    /// The sound of the share was requested but its track could not be
    /// published (platform without a system capture, refused track). The header
    /// then shows the "No sound" badge during the share.
    pub share_audio_missing: bool,
    pub camera: bool,
    /// Identifiable state of the camera attempt: phase, device, attempt token
    /// and error. `camera` stays the only "published" indicator. JSON contract:
    /// `CameraStatus::json` (camelCase).
    pub camera_state: crate::camera_state::CameraStatus,
    pub participants: Vec<String>,
    /// Participants whose client announced the AFK state (`sion-afk`), as
    /// LiveKit identities. Serves the badge and the silence of the speech
    /// indicators; never touches the video nor the published tracks.
    pub afk: Vec<String>,
    pub speakers: Vec<String>,
    pub local_speaking: bool,
    pub transcription_armed: bool,
    pub transcribing: bool,
    pub armed_peers: Vec<String>,
    /// Active v2 link of the current voice room and state of the user's
    /// participation: serves the "Waiting" banner and the joining time. `None`
    /// outside a linked v2 session.
    pub transcript_link: Option<crate::transcription::LinkedSession>,
    /// Is the user a member (`join`) of the linked session room?
    pub transcript_member: bool,
    /// Request to join published, waiting for a participant.
    pub transcript_waiting: bool,
    /// The three retransmissions are used up: the UI offers "Ask again".
    pub transcript_wait_retry: bool,
    /// Local time of the joining of the session room.
    pub transcript_joined_at: Option<i64>,
    /// "Sound in progress" badge of each participant, as LiveKit identities
    /// (device suffix possible): emoji of the soundboard sound or 🎬 of a meme,
    /// and monotonic deadline. Emptied at a change of room and at the
    /// disconnection.
    pub sound_badges: Vec<SoundBadge>,
    /// Published remote video catalogue, including the streams suspended by the
    /// picture budget (`receiving == false`). Never the private preview nor a
    /// local stream; a removed stream or a muted camera is not in it.
    pub video_streams: Vec<StreamInfo>,
}

/// Automatic voice resumption exposed to the UI (stable contract).
#[derive(Clone, Debug, PartialEq)]
pub struct RepriseVocale {
    pub room: String,
    pub attempt: u32,
}

/// A playback badge tied to a LiveKit identity. The deadline never goes back: a
/// late sound extends the badge, it does not shorten it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundBadge {
    pub identity: String,
    pub emoji: String,
    pub until: Instant,
}

/// Fallback when the duration is unknown (failed probe, missing metadata).
const BADGE_DEFAULT_MS: u64 = 3_000;
/// Safety limit of a badge.
const BADGE_MAX_MS: u64 = 60_000;
/// A meme never announces more than ten seconds (`MEME_DUREE_MAX_MS`).
const MEME_BADGE_MAX_MS: u64 = 10_000;

/// Normalisation: 0 or missing → 3 s, beyond 60 s → 60 s.
fn sane_badge_ms(raw: u64) -> u64 {
    if raw == 0 {
        BADGE_DEFAULT_MS
    } else {
        raw.min(BADGE_MAX_MS)
    }
}

/// Duration announced by a sound: the measure of the PCM really played when it
/// exists, otherwise the metadata of the board — then normalised. A meme keeps
/// its own limit and does not take this path.
fn announced_sound_badge_ms(measured: Option<u64>, metadata: u64) -> u64 {
    sane_badge_ms(match measured {
        Some(measured) if measured > 0 => measured,
        _ => metadata,
    })
}

/// Deadline suggested by a new sound, without ever shortening that of a sound
/// still in progress.
fn badge_deadline(now: Instant, current: Option<Instant>, duration_ms: u64) -> Instant {
    let proposed = now + Duration::from_millis(sane_badge_ms(duration_ms));
    current.map_or(proposed, |current| current.max(proposed))
}

/// Sets or extends the badge of an identity. Returns true when the deadline moved
/// (or when the badge is new), that is when an expiry must be armed again. The
/// emoji follows the last sound.
fn apply_sound_badge(
    badges: &mut Vec<SoundBadge>,
    identity: &str,
    emoji: &str,
    duration_ms: u64,
    now: Instant,
) -> bool {
    if let Some(badge) = badges.iter_mut().find(|badge| badge.identity == identity) {
        let until = badge_deadline(now, Some(badge.until), duration_ms);
        let moved = until > badge.until;
        badge.until = until;
        badge.emoji = emoji.to_owned();
        moved
    } else {
        badges.push(SoundBadge {
            identity: identity.to_owned(),
            emoji: emoji.to_owned(),
            until: badge_deadline(now, None, duration_ms),
        });
        true
    }
}

/// Removes the badge of an identity when it reached its deadline. An old timer
/// that wakes up after an extension therefore removes nothing.
fn expire_sound_badge(badges: &mut Vec<SoundBadge>, identity: &str, now: Instant) -> bool {
    let before = badges.len();
    badges.retain(|badge| !(badge.identity == identity && badge.until <= now));
    badges.len() != before
}

/// New session or end of the call: no badge survives the change of room,
/// whatever the deadline that was left.
fn reset_sound_badges(state: &mut VoiceSnapshot) {
    state.sound_badges.clear();
}

/// Emoji of the visible badge for a Matrix user id. A LiveKit identity may
/// carry a device suffix (`@u:server:DEVICE`): the comparison uses the reduced
/// id. Two devices of the same account: the badge that lives the longest wins,
/// never an expired one.
fn badge_emoji_at<'a>(badges: &'a [SoundBadge], user_id: &str, now: Instant) -> Option<&'a str> {
    badges
        .iter()
        .filter(|badge| badge.until > now && matrix_user_id_of(&badge.identity) == user_id)
        .max_by_key(|badge| badge.until)
        .map(|badge| badge.emoji.as_str())
}

impl VoiceSnapshot {
    /// Emoji of the sound in progress for this participant, when it is still
    /// valid.
    pub fn sound_emoji(&self, user_id: &str) -> Option<&str> {
        badge_emoji_at(&self.sound_badges, user_id, Instant::now())
    }

    /// Emoji of the sound in progress for the exact LiveKit identity of a
    /// device line. Two devices of the same account never carry the badge of
    /// each other; `sound_emoji` stays the aggregated reading outside a call.
    pub fn sound_emoji_exact(&self, identity: &str) -> Option<&str> {
        self.sound_badges
            .iter()
            .filter(|badge| badge.until > Instant::now() && badge.identity == identity)
            .max_by_key(|badge| badge.until)
            .map(|badge| badge.emoji.as_str())
    }
}

pub enum VoiceEvent {
    State(Box<VoiceSnapshot>),
    Frames,
    RemoveVideo(String),
    /// Remote stream still published but suspended by the picture budget: the
    /// UI removes its pixels (PiP included) and keeps its entry and its choice.
    /// `RemoveVideo` stays reserved to a real end or to a muted camera.
    VideoSuspended(String),
    Devices(Value),
    /// Available cameras (dedicated request, independent of the audio).
    CameraDevices(Vec<crate::camera::CameraDevice>),
    /// Effect configuration really applied by the engine.
    CameraEffectsApplied {
        version: u64,
        settings: sion_camera_effects::Settings,
    },
    /// Failed configuration: the previous one stays active.
    CameraEffectsFailed {
        version: u64,
        error: String,
    },
    /// Preparation state of the effect processor (probe of the dialog).
    CameraEffectsStatus {
        ready: bool,
        error: Option<String>,
    },
    AudioLevel(f32),
    MutedSpeak,
    Error(String),
    Played { event: String, meme: bool },
    /// End of session published and acknowledged: the UI can paint the ended
    /// state without waiting for the Matrix echo (which will replay nothing).
    TranscriptSessionEnded {
        room: String,
        session: String,
        ts: i64,
    },
    /// Witness of a leave that could not be published: to keep locally so that
    /// the display stops showing the ghost.
    TemoinLocal(crate::call_witness::TemoinLocal),
    /// Kicked from the voice by a moderator: the session is left, the UI keeps
    /// a banner with the author, the reason and "Reconnect".
    Kicked {
        room: String,
        by: String,
        reason: Option<String>,
    },
    /// LiveKit sees the identity again: the local cache is no longer needed.
    TemoinOublie {
        salon: String,
        user_id: String,
        device_id: String,
    },
}

pub enum VoiceCommand {
    Join(String),
    /// Automatic resumption attempt: same path as `Join`, but the
    /// muted/deafened state from before the loss is applied again and the
    /// failure is not reported as a user error.
    RepriseAttempt(String),
    /// The resumption is explicitly given up (button): does not leave the room.
    CancelReprise,
    Leave,
    ConnectionLost,
    Mute(bool),
    Deafen(bool),
    Share,
    /// Applies the settings of the options window during a share ("Apply"):
    /// sound without a restart, video published again when the quality, the
    /// codec, the resolution or the frame rate change.
    ApplyShare,
    ShareFailed(uuid::Uuid),
    /// No first picture after the delay of the picker: message distinct from
    /// the cancellation, so that the user knows that the portal did not answer.
    ShareTimedOut(uuid::Uuid),
    /// First picture received: the screen picker answered, the video track can
    /// be published (the Wayland portal only opens it at this point).
    ShareFirstFrame(uuid::Uuid),
    /// Opens (or replaces) a private preview. `None` = remembered device, then
    /// first available one. Never publishes.
    CameraPreview(Option<String>),
    /// Internal start of an attempt already reserved by `dispatch`
    /// (`attempt`/`session` allocated at the intention). Ignored when a stop or
    /// a replacement happened in the meantime.
    CameraPreviewStart {
        device: Option<String>,
        attempt: u64,
        session: u64,
    },
    /// Explicit publication of the attempt that the UI saw. The `(attempt,
    /// session)` pair forbids publishing a replaced capture.
    CameraPublish { attempt: u64, session: u64 },
    /// Closes the attempt. `attempt == 0` targets the current attempt; a
    /// precise value cannot remove a more recent capture.
    CameraStop { attempt: u64 },
    /// Dedicated list of the cameras, independent of the audio enumeration
    /// (whose failure must not hide the cameras).
    CameraDevices,
    /// Applies camera effects, outside the GPUI thread, under an increasing
    /// version: an outdated answer or command never overwrites a more recent
    /// version. Only a success updates the remembered configuration; a failure
    /// leaves the previous one active.
    CameraEffects {
        version: u64,
        settings: sion_camera_effects::Settings,
    },
    /// Probes the ready/error state of the effect processor.
    CameraEffectsStatus,
    CameraFailed(u64),
    Devices(Preferences),
    Enumerate,
    AudioSettings(bool),
    Sound(Son),
    Meme(Meme),
    /// Explicit intention to take part: targeted room, wanted state and
    /// settings to apply. Two commands in a row converge on the last state
    /// instead of cancelling each other. The room is checked again when it
    /// runs, never the one of the render.
    TranscriptionArmed {
        room: String,
        armed: bool,
        preferences: Preferences,
    },
    Push(bool),
    TranscriptSession(sion_matrix::EvenementSion),
    /// v2 marker (`com.sion.transcript.session.v2`) read in the voice room:
    /// election, authoritative link and end of the session.
    TranscriptMarkerV2(sion_matrix::EvenementSion),
    /// End of session requested by the UI: room and id captured at the click.
    /// The service checks again that the session is still exactly the active
    /// one of this room before publishing; a failure ends nothing here.
    EndTranscriptSession {
        room: String,
        session: String,
    },
    /// "Join" click on a linked v2 session of which the user is not a member:
    /// local consent then `com.sion.transcript.request` in the voice room.
    /// Never arms the microphone.
    TranscriptJoinRequest {
        room: String,
        session: String,
    },
    /// Request to join received from a latecomer: a member of the session room
    /// present in the call can invite them.
    TranscriptJoinOffer(sion_matrix::EvenementSion),
    /// Evaluates the waiting transcription invitations again (entry into the
    /// call, new link, synchronisation of the list of the rooms).
    TranscriptInvitesReevaluate,
    ModerationEvent(sion_matrix::EvenementSion),
    ParticipantVolumes(Preferences),
    /// New share settings (quality, codec, overlay): remembered by the engine
    /// for the next track and for the overlay of the viewers, which is
    /// created/destroyed at once.
    SharePreferences(Preferences),
    /// Shows or hides the video of a share (`video_key` key). Hidden, the
    /// server stops sending it: neither data nor decoding, the sound stays.
    ShareVideoVisible(String, bool),
}

/// At most one unpresented frame per stream. A slow UI can never accumulate
/// a queue of decoded screen frames behind Matrix events. The policy and byte
/// accounting live in `video_budget::PendingFrames` (testable alone) : this
/// wrapper only adds the GPUI image and the wake-up event.
pub struct FrameMailbox {
    pending: Mutex<PendingFrames<Arc<RenderImage>>>,
    pending_event: AtomicBool,
    events: async_channel::Sender<Event>,
}

impl FrameMailbox {
    fn new(events: async_channel::Sender<Event>) -> Self {
        Self {
            pending: Mutex::new(PendingFrames::new()),
            pending_event: AtomicBool::new(false),
            events,
        }
    }

    fn signal(&self) {
        if !self.pending_event.swap(true, Ordering::AcqRel)
            && self
                .events
                .try_send(Event::Voice(VoiceEvent::Frames))
                .is_err()
            {
                self.pending_event.store(false, Ordering::Release);
            }
    }

    fn class_of(key: &str) -> FrameClass {
        if key == crate::camera::PREVIEW_KEY {
            FrameClass::Local
        } else {
            FrameClass::Remote
        }
    }

    /// Insertion without a generation: UI fixtures and published local track. A
    /// remote production frame goes through `push_current` and its token.
    pub fn push(&self, key: String, frame: Arc<RenderImage>) {
        let bytes = frame.as_bytes(0).map_or(0, |bytes| bytes.len() as u64);
        let inserted =
            self.pending
                .lock_or_recover()
                .insert_fixture(&key, frame, bytes, Self::class_of(&key));
        if inserted {
            self.signal();
        }
    }

    /// Opens the generation of the pump of a key. A previous pump can no longer
    /// insert a frame, even after a new subscription to the same SID.
    pub fn begin_stream(&self, key: &str) -> u64 {
        self.pending.lock_or_recover().begin_stream(key)
    }

    pub fn is_current(&self, key: &str, token: u64) -> bool {
        self.pending.lock_or_recover().current_token(key) == Some(token)
    }

    /// Inserts a frame only when its generation is current and when the byte
    /// budget of the mailbox accepts it.
    pub fn push_current(&self, key: &str, token: u64, frame: Arc<RenderImage>) -> bool {
        let bytes = frame.as_bytes(0).map_or(0, |bytes| bytes.len() as u64);
        let inserted =
            self.pending
                .lock_or_recover()
                .insert(key, token, frame, bytes, Self::class_of(key));
        if inserted {
            self.signal();
        }
        inserted
    }

    pub fn take(&self) -> HashMap<String, Arc<RenderImage>> {
        let mut pending = self.pending.lock_or_recover();
        self.pending_event.store(false, Ordering::Release);
        pending.take()
    }

    fn clear(&self) {
        self.pending.lock_or_recover().clear();
    }

    /// Removes the waiting frame of a stream and invalidates its generation: a
    /// mute, a suspension or an unsubscription must never paint the previous
    /// picture again, even when it was already in the mailbox at the time of
    /// the event.
    pub fn remove(&self, key: &str) {
        self.pending.lock_or_recover().remove(key);
    }
}

/// Publication deferred until the first picture: on Wayland, the portal only
/// opens its picker at the first `capture_frame`, so the video track and the
/// sound must only be published at that point.
struct PendingPublish {
    /// Limits chosen at the start (or revised by "Apply" before the choice of
    /// the screen).
    config: ScreenShareConfig,
    codec: &'static str,
    hardware: bool,
    with_audio: bool,
}

struct Capture {
    stop: Arc<AtomicBool>,
    sid: Option<TrackSid>,
    audio_sid: Option<TrackSid>,
    /// Waiting publication: `Some` as long as the first picture was not
    /// received, `None` once the video track is published.
    pending: Option<PendingPublish>,
    id: uuid::Uuid,
    /// Video source of the capture in progress: "Apply" publishes a track from
    /// it again with the new options without opening a screen picker.
    video: NativeVideoSource,
    /// Limits read by the capture thread at each picture: a new publication
    /// changes the definition and the frame rate without interrupting the
    /// portal.
    limits: Arc<ShareLimits>,
    /// Settings really published, to decide what to do again on "Apply".
    applied: PartageCapturePrefs,
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if self.audio_sid.is_some() {
            std::thread::spawn(crate::system_audio::system_audio_stop);
        }
    }
}

/// Local camera capture of an attempt. The preview stays private: the usable
/// pictures are kept in `capture.preview`, never in `videos`.
struct Camera {
    attempt: u64,
    session: u64,
    capture: crate::camera::CameraCapture,
    /// Only filled once the track is published; `None` in preview.
    sid: Option<TrackSid>,
    track: LocalVideoTrack,
}

struct Session {
    room: Arc<Room>,
    // Deliberate order: room, microphone, tasks, audio ADM. An implicit drop
    // (task cancelled at the last moment) keeps the same safe order as
    // `fermer`.
    microphone: LocalAudioTrack,
    tasks: SessionTasks,
    audio: PlatformAudio,
    audio_selection: [String; 2],
    audio_quality: String,
    capture: Option<Capture>,
    camera: Option<Camera>,
}

/// Tasks of the session: explicitly aborted when the session is torn down,
/// never left to an implicit drop.
struct SessionTasks(Vec<tokio::task::JoinHandle<()>>);
impl SessionTasks {
    fn abort(&self) {
        for task in &self.0 {
            task.abort();
        }
    }
}
impl Drop for SessionTasks {
    fn drop(&mut self) {
        self.abort();
    }
}

impl Session {
    /// Closes the room to the end (30 s safety limit), then frees the resources
    /// in the safe order: room, microphone, audio ADM. Called in a detached
    /// task that owns the whole session: a cancellation in the middle of
    /// `close()` would let the ADM deliver to a destroyed stream.
    async fn fermer(self) {
        let debut = Instant::now();
        match tokio::time::timeout(Duration::from_secs(30), self.room.close()).await {
            Ok(Ok(())) => log::info!(
                "[Sion][vocal] sortie : salle fermée en {}ms",
                debut.elapsed().as_millis()
            ),
            Ok(Err(error)) => log::warn!(
                "[Sion][vocal] sortie : fermeture de salle en erreur ({error:?})"
            ),
            Err(_) => log::warn!(
                "[Sion][vocal] sortie : fermeture de salle toujours en cours après 30 s, libération forcée"
            ),
        }
        let Session {
            room,
            microphone,
            audio,
            tasks,
            capture,
            camera,
            ..
        } = self;
        drop(room);
        drop(microphone);
        drop(capture);
        drop(camera);
        drop(tasks);
        drop(audio);
        log::info!(
            "[Sion][vocal] sortie : audio libéré en {}ms",
            debut.elapsed().as_millis()
        );
    }
}

/// Tokio detaches dropped JoinHandles. Keep ownership even when the room's
/// event loop is itself aborted during leave or reconnect. The number of
/// pumps is decided by `VideoAdmission`, never by a silent count cap here.
struct VideoPump {
    task: tokio::task::JoinHandle<()>,
    /// The render limit of this pump (2560×1440 when focused, 1920×1080 as a
    /// thumbnail) follows the focus without restarting the pump.
    focus: Arc<AtomicBool>,
}
#[derive(Default)]
struct VideoTasks(HashMap<String, VideoPump>);
impl VideoTasks {
    fn insert(
        &mut self,
        key: String,
        task: tokio::task::JoinHandle<()>,
        focus: Arc<AtomicBool>,
    ) {
        if let Some(previous) = self.0.remove(&key) {
            previous.task.abort();
        }
        self.0.insert(key, VideoPump { task, focus });
    }
    fn remove(&mut self, key: &str) {
        if let Some(pump) = self.0.remove(key) {
            pump.task.abort();
        }
    }
    fn contains(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }
    fn keys(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }
    fn set_focus(&self, key: &str, focus: bool) -> bool {
        if let Some(pump) = self.0.get(key) {
            return pump.focus.swap(focus, Ordering::AcqRel) != focus;
        }
        false
    }
}
impl Drop for VideoTasks {
    fn drop(&mut self) {
        for pump in self.0.values() {
            pump.task.abort();
        }
    }
}

/// Resumption in progress, internal to the service: the public snapshot only
/// exposes the room and the attempt number.
#[derive(Clone)]
struct RepriseEnCours {
    room: String,
    attempt: u32,
    debut: Instant,
    muet: bool,
    sourd: bool,
}

pub struct VoiceService {
    core: Arc<CoeurMatrix>,
    events: async_channel::Sender<Event>,
    runtime: Arc<crate::runtime::Runtime>,
    directory: PathBuf,
    session: tokio::sync::Mutex<Option<Session>>,
    /// Detached closing of the previous session: `connect` waits for it before
    /// preparing a new ADM, so as never to have two of them alive.
    pending_close: tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
    transition: tokio::sync::Mutex<()>,
    state: Mutex<VoiceSnapshot>,
    preferences: Mutex<Preferences>,
    controls: Mutex<crate::audio_controls::AudioControls>,
    commands: async_channel::Sender<(u64, VoiceCommand)>,
    generation: AtomicU64,
    capture_generation: AtomicU64,
    /// Token of the share start in progress: incremented to cancel the Wayland
    /// portal without waiting for its return.
    share_attempt: AtomicU64,
    /// Pure machine of the camera attempt (preview → ready → published).
    camera: Mutex<crate::camera_state::CameraMachine>,
    /// Current token of the camera attempt: incremented at each request,
    /// replacement, stop, failure and end of the call. An asynchronous return
    /// that does not carry the current value is ignored.
    camera_attempt: AtomicU64,
    /// Last usable picture, for the private preview: never in
    /// `frames`/`videos`, so invisible to the shared panel and to the PiP. The
    /// attempt number keeps a late stop from erasing the picture of a more
    /// recent capture.
    camera_preview: Mutex<Option<(u64, Arc<Mutex<Option<crate::camera::PreviewFrame>>>)>>,
    /// Coalesced wake-up of the private preview and of the local tile: a
    /// monotonic counter, never a queue. A burst of identical copies only wakes
    /// the consumer once, and an invalidation also wakes it so that it stops
    /// without waiting for a timer.
    camera_preview_wake: tokio::sync::watch::Sender<u64>,
    /// Stop flag of the current capture, readable without an asynchronous lock
    /// to cut the stream as soon as the closing is intended.
    camera_stop: Mutex<Option<(u64, Arc<std::sync::atomic::AtomicBool>)>>,
    /// Subscribed remote cameras: key `camera:<identity>` -> current SID and
    /// mute state. A frame is only painted when this SID is active; a late
    /// event that carries the old SID is ignored.
    camera_tracks: Mutex<crate::camera_reception::CameraTracks>,
    /// Single authority of the camera effects: `Settings` really installed,
    /// version and engine revision. The persisted preferences only seed it at
    /// the first need; a capture never reads them again.
    camera_effects: Arc<crate::camera_effects_service::CameraEffectsAuthority>,
    cancel_join: tokio::sync::Notify,
    /// Authority of the life cycle of the session of the current room: adoption of
    /// the `start`, 12 h window, ended ids. No activation is decided at the render
    /// nor on a mere announcement; everything goes through `update_transcription`.
    transcript_sessions: Mutex<crate::transcription::Sessions>,
    /// v2 markers of the current voice room: election, authoritative link and
    /// end. The link alone allows the engine to run and sets its destination.
    v2_sessions: Mutex<crate::transcription::V2Sessions>,
    /// Room created by this client's v2 proposal `(session, room)`, to abandon
    /// it when a concurrent `link` wins.
    v2_created: Mutex<Option<(String, String)>>,
    /// Was the created room already the authoritative link? A room that may
    /// have received segments is history: it is never left on its own again.
    v2_created_linked: AtomicBool,
    /// Requests to join already triggered by the Start click, per session: a
    /// single request per session, even when `update` runs again.
    v2_join_requested: Mutex<HashSet<String>>,
    /// A single retransmission loop (5/15/45 s) per session: an "Ask again"
    /// click or another `update` must not stack loops that would publish
    /// several requests in parallel.
    transcript_join_retrying: Mutex<HashSet<String>>,
    /// A `start` proposal is in flight: a repeated computation (arming packet,
    /// departure of a peer) does not publish it again.
    transcript_proposed: AtomicBool,
    /// Local consents to join, persisted in the profile folder to survive a
    /// restart.
    pending_consents: Mutex<crate::transcription::PendingConsents>,
    consents_loaded: AtomicBool,
    /// A single invitation sent per `(session, requester)`.
    responder: Mutex<crate::transcription::ResponderBook>,
    /// Serialises the auto-acceptance passes (evaluations close to each other).
    transcript_invites: tokio::sync::Mutex<()>,
    keys: KeyProvider,
    own_key: Mutex<Option<sion_matrix::CleMedia>>,
    pub frames: Arc<FrameMailbox>,
    /// Shares displayed in large (full screen, PiP, detached window): for those
    /// the native frame is kept. The tiles make do with 1920×1080 at most,
    /// which is enough and costs ten times less memory.
    pub net: Arc<Mutex<std::collections::HashSet<String>>>,
    /// Videos hidden by the user, applied again at each (new) subscription and
    /// forgotten when the voice room is left.
    hidden_videos: Mutex<std::collections::HashSet<String>>,
    /// Remote video admission: published catalogue, focus/visible and picture
    /// budget. Never touches LiveKit directly; the UI only states its
    /// preference, the event pump applies the plan.
    video: Mutex<VideoAdmission>,
    /// Wakes the event pump when the visible view/focus changes. `send_replace`
    /// merges the render bursts into a single pass.
    video_wake: tokio::sync::watch::Sender<u64>,
    /// Watchdog of the received shares: without a decoded picture for 10 s, it
    /// unsubscribes then subscribes the track again to restart the decoder.
    /// Pure and tested rules in `video_watchdog`.
    video_watchdog: Arc<Mutex<crate::video_watchdog::StallWatchdog>>,
    /// Keys whose expected `TrackUnsubscribed` comes from THIS client's
    /// suspension. It may arrive after a mute (camera out of the catalogue) or
    /// after a promotion: it must never pass for a real end nor forget the SID
    /// of a camera still published.
    suspended_unsubscribes: Mutex<std::collections::HashSet<String>>,
    /// Current SID of each published video key. A late `TrackUnpublished` that
    /// carries the old SID after a replacement does not remove the new track
    /// from the catalogue.
    video_sids: Mutex<HashMap<String, String>>,
    /// Suspensions already announced to the UI, so that a stream born suspended
    /// receives its `VideoSuspended` once without repeating it at each
    /// reconciliation.
    video_suspended: Mutex<std::collections::HashSet<String>>,
    meme_times: Mutex<HashMap<String, std::time::Instant>>,
    /// Matrix names of the room (user id -> displayed name), so as never to
    /// show the identifier in the overlay of the memes.
    display_names: Mutex<HashMap<String, String>>,
    cues: Arc<crate::cues::Player>,
    /// Anti-flicker of the reconnections: the departure of a peer is delayed by
    /// `cues::LEAVE_GRACE`, a return within the window cancels both cues.
    anti_rebond: Mutex<crate::cues::AntiRebond>,
    recent_kicks: Mutex<HashMap<String, std::time::Instant>>,
    /// Disconnections waiting for the grace period, by LiveKit identity: a
    /// reconnection of the same identity (user + device) cancels the deferred
    /// publication of the witness.
    temoins_en_attente: Mutex<crate::call_witness::AttentesTemoin>,
    /// Local time of the last connection event of THIS LiveKit session
    /// (Reconnecting, Reconnected, change of state, lost quality). A local cut
    /// must never produce a witness against the peers, who only disappeared
    /// from this client's view.
    dernier_evenement_connexion: Mutex<Option<Instant>>,
    /// Recent disconnections of peers (LiveKit identity, local time): two
    /// distinct identities "gone" less than 3 s apart are the signature of a
    /// local cut, not of two real departures.
    deconnexions_recentes: Mutex<Vec<(String, Instant)>>,
    /// Automatic voice resumption in progress (lost room, muted/deafened state
    /// from before the cut). `reprise_token` invalidates the outdated loops.
    reprise: Mutex<Option<RepriseEnCours>>,
    reprise_token: AtomicU64,
    /// Result of the last resumption attempt: wakes the loop without waiting
    /// for a poll.
    reprise_issue: tokio::sync::Notify,
    reprise_resultat: Mutex<Option<bool>>,
    /// A Join (manual or resumed) is queued or running: the resumption never
    /// starts a second concurrent attempt.
    join_in_flight: AtomicBool,
    settings_meter: Mutex<Option<settings::SettingsMeter>>,
    /// Local LiveKit identity (`@user:server:device`), target of the
    /// `sion-cursor` packets that the sharer redirects to their overlay.
    own_identity: Mutex<Option<String>>,
    /// "My mouse is shared" setting: common guard of the pointer and click
    /// sendings of the share surfaces (panel, full screen). The PiP has its own
    /// option and goes through `CursorSource::Pip`.
    share_cursor: AtomicBool,
    /// Generation of the pointer sendings: incremented when turned OFF and at a
    /// change of session. A packet already queued is thrown away at the last
    /// point before the publication when it no longer carries the current
    /// generation.
    cursor_generation: AtomicU64,
    /// Targets that received a position from the shared surface, expired when
    /// turned OFF. The PiP keeps its own set: turning off the setting of the
    /// panel must not erase a pointer that the PiP enabled separately.
    cursor_targets: Mutex<HashSet<String>>,
    pip_cursor_targets: Mutex<HashSet<String>>,
    transcription: tokio::sync::Mutex<
        Option<(
            crate::transcription::Session,
            crate::transcription::SegmentOrigin,
        )>,
    >,
    /// Fake transport of the harness: keys really subscribed, fed by the plan
    /// of `VideoAdmission` (no SFU call).
    #[cfg(debug_assertions)]
    preview_transport: Mutex<Vec<String>>,
    /// Last applied plan, exposed to the report of the harness.
    #[cfg(debug_assertions)]
    preview_last_plan: Mutex<Vec<SubscriptionCommand>>,
    /// Log of the sendings really attempted at the border of the service, only
    /// enabled by the share harness (`preview-share-stream`).
    #[cfg(debug_assertions)]
    preview_cursor_entries: Mutex<Vec<Value>>,
    #[cfg(debug_assertions)]
    preview_cursor_active: AtomicBool,
}

static CAMERA_SERVICE: OnceLock<Mutex<Weak<VoiceService>>> = OnceLock::new();

/// Origin of a pointer sent to a share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CursorSource {
    /// Share panel and full screen: subject to the user setting.
    Share,
    /// System overlay: its own option, already applied by the view.
    Pip,
}

impl CursorSource {
    #[cfg(debug_assertions)]
    fn label(self) -> &'static str {
        match self {
            Self::Share => "share",
            Self::Pip => "pip",
        }
    }
}

/// Pure decision to send a pointer. The PiP keeps its own option; for the
/// share, the setting must be enabled and the packet must belong to the current
/// generation (an OFF that came after the queuing throws it away).
fn cursor_emission_allowed(
    source: CursorSource,
    enabled: bool,
    queued_generation: u64,
    current_generation: u64,
) -> bool {
    source == CursorSource::Pip || (enabled && queued_generation == current_generation)
}

/// Fate of a packet that had to go through the session lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LockedEmission {
    /// No session: the share harness has no real transport.
    NoSession,
    /// The lock was obtained, but the setting was turned off during the wait:
    /// this packet never reached `publish_data`.
    Dropped,
    /// `publish_data` was called successfully: the packet is submitted.
    Submitted,
}

/// Decision taken **after** the session lock is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LockedGate {
    NoSession,
    Refused,
    Open,
}

/// Takes the session lock, and only then checks the guard again. The lock stays
/// held by the caller, which sends as close as possible to `publish_data`: a
/// packet that was waiting for a sending in progress is refused when the
/// setting went OFF in the meantime. A packet already submitted is never called
/// back.
async fn gate_under_session_lock<'a, T>(
    lock: &'a tokio::sync::Mutex<Option<T>>,
    allowed: impl FnOnce() -> bool,
) -> (tokio::sync::MutexGuard<'a, Option<T>>, LockedGate) {
    let guard = lock.lock().await;
    // The guard is read again under the lock, even without a session: an OFF
    // must never be logged as an attempted sending.
    let gate = if !allowed() {
        LockedGate::Refused
    } else if guard.is_none() {
        LockedGate::NoSession
    } else {
        LockedGate::Open
    };
    (guard, gate)
}

/// Applies a `sion-transcribe-arm` packet of a peer. The local identity is
/// never a peer: LiveKit does not send a client's own packets back, but a
/// reconnection or a test must not count the user. Another device of the same
/// account stays a peer.
fn note_remote_arm(
    local_identity: Option<&str>,
    peer: &str,
    armed: bool,
    peers: &mut Vec<String>,
) -> bool {
    if peer.is_empty() || local_identity == Some(peer) {
        return false;
    }
    let present = peers.iter().any(|known| known == peer);
    if armed == present {
        return false;
    }
    if armed {
        peers.push(peer.to_owned());
    } else {
        peers.retain(|known| known != peer);
    }
    true
}

/// Number of distinct remote participants by Matrix account. A second device of
/// the same account expresses the same consent: it does not count as the second
/// participant required before a session opens. Several LiveKit identities of a
/// same account therefore only count once.
fn distinct_remote_users(local_identity: Option<&str>, peers: &[String]) -> usize {
    let local = local_identity.map(matrix_user_id_of);
    let mut users: Vec<&str> = peers
        .iter()
        .map(|peer| matrix_user_id_of(peer))
        .filter(|user| Some(*user) != local)
        .collect();
    users.sort_unstable();
    users.dedup();
    users.len()
}

/// Extracts the session event of a `com.sion.transcript.session`. An unknown
/// action, an empty id or a missing timestamp are ignored: no session is born
/// from a partial content. The timestamp of the content is authoritative, with
/// `event.ts` as a fallback, as in `ui/transcripts.rs`.
fn transcript_session_event(
    event: &sion_matrix::EvenementSion,
) -> Option<crate::transcription::SessionEvent> {
    use crate::transcription::{SessionAction, SessionEvent};
    if event.type_ != "com.sion.transcript.session" {
        return None;
    }
    let action = match event.content["action"].as_str()? {
        "start" => SessionAction::Start,
        "end" => SessionAction::End,
        _ => return None,
    };
    let id = event.content["id"].as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let ts = event.content["ts"].as_i64().unwrap_or(event.ts);
    Some(SessionEvent {
        action,
        id: id.to_owned(),
        ts,
    })
}

pub fn camera_failed(token: u64) {
    if let Some(service) = CAMERA_SERVICE
        .get()
        .and_then(|slot| slot.lock().ok()?.upgrade())
    {
        service.dispatch(VoiceCommand::CameraFailed(token));
    }
}

impl VoiceService {
    pub fn new(
        core: Arc<CoeurMatrix>,
        events: async_channel::Sender<Event>,
        runtime: Arc<crate::runtime::Runtime>,
        preferences: Preferences,
        directory: PathBuf,
    ) -> Arc<Self> {
        let frames = Arc::new(FrameMailbox::new(events.clone()));
        let (commands, receiver) = async_channel::bounded(64);
        let mut controls = crate::audio_controls::AudioControls::default();
        controls.set_push_to_talk(preferences.push_to_talk);
        let camera_effects = Arc::new(
            crate::camera_effects_service::CameraEffectsAuthority::new(
                preferences.camera_settings.clone(),
            ),
        );
        let (video_wake, _) = tokio::sync::watch::channel(0u64);
        let (camera_preview_wake, _) = tokio::sync::watch::channel(0u64);
        let share_cursor = preferences.layout.share_cursor;
        let service = Arc::new(Self {
            core,
            events,
            runtime,
            frames,
            net: Arc::new(Mutex::new(std::collections::HashSet::new())),
            hidden_videos: Mutex::new(std::collections::HashSet::new()),
            video: Mutex::new(VideoAdmission::default()),
            video_wake,
            video_watchdog: Arc::new(Mutex::new(
                crate::video_watchdog::StallWatchdog::default(),
            )),
            suspended_unsubscribes: Mutex::new(std::collections::HashSet::new()),
            video_sids: Mutex::new(HashMap::new()),
            video_suspended: Mutex::new(std::collections::HashSet::new()),
            directory,
            session: tokio::sync::Mutex::new(None),
            pending_close: tokio::sync::Mutex::new(None),
            transition: tokio::sync::Mutex::new(()),
            state: Mutex::new(VoiceSnapshot {
                muted: preferences.push_to_talk,
                ..Default::default()
            }),
            preferences: Mutex::new(preferences),
            controls: Mutex::new(controls),
            commands,
            generation: AtomicU64::new(0),
            capture_generation: AtomicU64::new(0),
            share_attempt: AtomicU64::new(0),
            camera: Mutex::new(crate::camera_state::CameraMachine::default()),
            camera_attempt: AtomicU64::new(0),
            camera_preview: Mutex::new(None),
            camera_preview_wake,
            camera_stop: Mutex::new(None),
            camera_tracks: Mutex::new(crate::camera_reception::CameraTracks::default()),
            camera_effects,
            cancel_join: tokio::sync::Notify::new(),
            transcript_sessions: Mutex::new(crate::transcription::Sessions::default()),
            v2_sessions: Mutex::new(crate::transcription::V2Sessions::default()),
            v2_created: Mutex::new(None),
            v2_created_linked: AtomicBool::new(false),
            v2_join_requested: Mutex::new(HashSet::new()),
            transcript_join_retrying: Mutex::new(HashSet::new()),
            transcript_proposed: AtomicBool::new(false),
            pending_consents: Mutex::new(crate::transcription::PendingConsents::default()),
            consents_loaded: AtomicBool::new(false),
            responder: Mutex::new(crate::transcription::ResponderBook::default()),
            transcript_invites: tokio::sync::Mutex::new(()),
            keys: KeyProvider::new(KeyProviderOptions {
                ratchet_window_size: 10,
                key_ring_size: 256,
                failure_tolerance: 10,
                key_derivation_algorithm: KeyDerivationAlgorithm::HKDF,
                ..Default::default()
            }),
            own_key: Mutex::new(None),
            meme_times: Mutex::new(HashMap::new()),
            display_names: Mutex::new(HashMap::new()),
            cues: Arc::new(crate::cues::Player::default()),
            anti_rebond: Mutex::new(crate::cues::AntiRebond::default()),
            recent_kicks: Mutex::new(HashMap::new()),
            temoins_en_attente: Mutex::new(crate::call_witness::AttentesTemoin::default()),
            dernier_evenement_connexion: Mutex::new(None),
            deconnexions_recentes: Mutex::new(Vec::new()),
            reprise: Mutex::new(None),
            reprise_token: AtomicU64::new(0),
            reprise_issue: tokio::sync::Notify::new(),
            reprise_resultat: Mutex::new(None),
            join_in_flight: AtomicBool::new(false),
            settings_meter: Mutex::new(None),
            own_identity: Mutex::new(None),
            share_cursor: AtomicBool::new(share_cursor),
            cursor_generation: AtomicU64::new(0),
            cursor_targets: Mutex::new(HashSet::new()),
            pip_cursor_targets: Mutex::new(HashSet::new()),
            transcription: tokio::sync::Mutex::new(None),
            #[cfg(debug_assertions)]
            preview_transport: Mutex::new(Vec::new()),
            #[cfg(debug_assertions)]
            preview_last_plan: Mutex::new(Vec::new()),
            #[cfg(debug_assertions)]
            preview_cursor_entries: Mutex::new(Vec::new()),
            #[cfg(debug_assertions)]
            preview_cursor_active: AtomicBool::new(false),
        });
        let weak = Arc::downgrade(&service);
        service.runtime.spawn(async move {
            while let Ok((generation, command)) = receiver.recv().await {
                let Some(service) = weak.upgrade() else { break };
                let est_join = matches!(
                    &command,
                    VoiceCommand::Join(_) | VoiceCommand::RepriseAttempt(_)
                );
                if generation != service.generation.load(Ordering::Acquire)
                    && !matches!(
                        &command,
                        VoiceCommand::AudioSettings(_)
                            | VoiceCommand::CameraEffects { .. }
                            | VoiceCommand::CameraEffectsStatus
                    )
                {
                    continue;
                }
                let result = service.execute(command, generation).await;
                if est_join {
                    service.join_in_flight.store(false, Ordering::Release);
                }
                if let Err(error) = result {
                    service.emit(VoiceEvent::Error(format!("{error:#}"))).await;
                }
            }
        });
        service.refresh_capture_gate();
        service
    }

    /// Replaces the known names (Matrix user id -> name in the room). The UI
    /// synchronises them again each time details arrive or the room changes.
    pub fn set_display_names(&self, names: HashMap<String, String>) {
        *self.display_names.lock_or_recover() = names;
    }

    /// States the video view requested by the UI. `room` must be the current
    /// voice room, otherwise the request is ignored. `focus = None` and
    /// `visible = None` mean "every eligible stream is visible"; `visible =
    /// Some(vec![])` means "no visible demand". The view is put in a canonical
    /// form: a render that repeats the same demand triggers nothing. It is
    /// really applied (subscriptions, pictures) in the event pump, never from
    /// the GPUI thread.
    pub fn set_video_view(
        &self,
        room: &str,
        focus: Option<String>,
        visible: Option<Vec<String>>,
    ) {
        {
            let state = self.state.lock_or_recover();
            if state.room.as_deref() != Some(room) {
                return;
            }
        }
        let changed = self.video.lock_or_recover()
            .set_view(focus.as_deref(), visible.as_deref());
        if changed {
            self.video_wake
                .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
        }
    }

    /// Production path that decides whether a frame can still be displayed. A
    /// remote stream suspended, removed or never admitted answers false; the
    /// published local track only answers true when the camera is really
    /// published. The caller keeps its own guards (camera attempt, SID, mute).
    pub fn video_frame_allowed(&self, key: &str) -> bool {
        if key == crate::camera::PREVIEW_KEY {
            return self.camera_status().published();
        }
        self.video.lock_or_recover().is_admitted(key)
    }

    fn video_listed(&self, key: &str) -> bool {
        self.video.lock_or_recover().is_listed(key)
    }

    fn video_add(&self, key: &str, camera: bool) -> bool {
        self.video.lock_or_recover().add_stream(key, camera)
    }

    fn video_remove(&self, key: &str) -> bool {
        self.video.lock_or_recover().remove_stream(key)
    }

    fn video_replace_catalog(&self, streams: Vec<(String, bool)>) -> bool {
        self.video.lock_or_recover().replace_catalog(streams)
    }

    fn mark_suspended_unsubscribe(&self, key: &str) {
        self.suspended_unsubscribes
            .lock_or_recover()
            .insert(key.to_owned());
    }

    /// Returns true when this unsubscription is that of this client's
    /// suspension, and consumes the mark. A promotion removes the mark: a key
    /// still listed is protected by `video_listed` anyway.
    fn take_suspended_unsubscribe(&self, key: &str) -> bool {
        self.suspended_unsubscribes.lock_or_recover().remove(key)
    }

    /// Lists a published video, before its first picture. A camera follows its
    /// track and its mute state: one already muted when we join is not listed.
    fn announce_video(&self, participant: &RemoteParticipant, publication: &RemoteTrackPublication) {
        let key = video_key(&participant.identity().to_string(), publication.source());
        let sid = publication.sid().to_string();
        self.remember_video_sid(&key, &sid);
        let camera = publication.source() == TrackSource::Camera;
        let active = !camera || !publication.is_muted();
        if camera {
            self.camera_track(&key, &sid, active);
        }
        if active {
            self.video_add(&key, camera);
        } else {
            self.video_remove(&key);
        }
    }

    fn remember_video_sid(&self, key: &str, sid: &str) {
        self.video_sids
            .lock_or_recover()
            .insert(key.to_owned(), sid.to_owned());
    }

    /// A key without a remembered SID accepts the event (race at the very start
    /// of the session); otherwise only the current SID can remove the track.
    fn video_sid_is_current(&self, key: &str, sid: &str) -> bool {
        self.video_sids
            .lock_or_recover()
            .get(key)
            .map_or(true, |current| current.as_str() == sid)
    }

    fn forget_video_sid(&self, key: &str) {
        self.video_sids.lock_or_recover().remove(key);
    }

    /// Name to display for a LiveKit participant: name in the room, then
    /// LiveKit name when it is not an identifier, then local part of the user
    /// id.
    fn display_name(&self, identity: &str, livekit_name: &str) -> String {
        resolve_display_name(
            &self.display_names.lock_or_recover(),
            identity,
            livekit_name,
        )
    }

    /// Cuts the local stream of an attempt at once, without waiting for the
    /// command loop: the stop flag is shared with the capture threads and no
    /// asynchronous lock is taken on the GPUI thread.
    fn signal_camera_stop(&self, attempt: u64) {
        let mut slot = self.camera_stop.lock_or_recover();
        if let Some((current, flag)) = slot.as_ref()
            && *current == attempt {
                flag.store(true, Ordering::Release);
            }
        if slot.as_ref().is_some_and(|(current, _)| *current == attempt) {
            slot.take();
        }
    }

    /// Erases the preview picture only when it belongs to `attempt`: a late
    /// stop must not empty the capture that replaced it. Any invalidation wakes
    /// the consumer, even without an installed copy, so that an attempt that
    /// failed before the first picture does not leave its loop asleep.
    fn forget_camera_preview(&self, attempt: u64) {
        {
            let mut slot = self.camera_preview.lock_or_recover();
            if slot.as_ref().is_some_and(|(current, _)| *current == attempt)
                && let Some((_, frame)) = slot.take() {
                    *frame.lock_or_recover() = None;
                }
        }
        self.notify_camera_preview();
    }

    /// Wakes the consumers of the private preview/local tile. `watch` merges
    /// the bursts: only the last version counts.
    pub(crate) fn notify_camera_preview(&self) {
        self.camera_preview_wake
            .send_modify(|version| *version = version.wrapping_add(1));
    }

    fn spawn_emit_camera(self: &Arc<Self>, status: crate::camera_state::CameraStatus) {
        let service = self.clone();
        self.runtime.spawn(async move {
            service.emit_camera(status).await;
        });
    }

    fn spawn_camera_teardown(self: &Arc<Self>, attempt: u64) {
        let service = self.clone();
        self.runtime.spawn(async move {
            service.teardown_camera(Some(attempt)).await;
        });
    }

    /// Stop intention: invalidates the attempt **before** any queue, cuts the
    /// local stream at once, then frees the capture and removes the track in an
    /// asynchronous task. A stop that targets an old attempt never touches a
    /// more recent capture.
    pub fn camera_stop_intent(self: &Arc<Self>, requested_attempt: u64) {
        let status = self.camera_status();
        if requested_attempt != 0 {
            if status.attempt != requested_attempt {
                return;
            }
        } else if status.attempt == 0 && !status.phase.active() {
            return;
        }
        let attempt = status.attempt;
        self.next_camera_attempt();
        self.signal_camera_stop(attempt);
        self.forget_camera_preview(attempt);
        let status = {
            let mut machine = self.camera.lock_or_recover();
            machine.stop()
        };
        self.spawn_emit_camera(status);
        if attempt != 0 {
            self.spawn_camera_teardown(attempt);
        }
    }

    /// Preview intention: reserves the attempt that the UI will see,
    /// invalidates the old one and signals its stop at once. The blocking start
    /// (enumeration, opening of the device) then goes to the command loop with
    /// this `(attempt, session)` pair.
    pub fn camera_preview_intent(self: &Arc<Self>, device: Option<String>) {
        let connected = self.state.lock_or_recover().room.is_some();
        if !connected {
            let _ = self.events.try_send(Event::Voice(VoiceEvent::Error(
                t("gpui.ui.join_a_voice_channel_before_enabling_the_camera").into(),
            )));
            return;
        }
        let session = self.generation.load(Ordering::Acquire);
        let previous = self.camera_status();
        let attempt = self.next_camera_attempt();
        if previous.phase.active() {
            self.signal_camera_stop(previous.attempt);
            self.forget_camera_preview(previous.attempt);
            self.spawn_camera_teardown(previous.attempt);
        }
        let status = {
            let mut machine = self.camera.lock_or_recover();
            machine.preview(attempt, session, device.clone())
        };
        self.spawn_emit_camera(status);
        if self
            .commands
            .try_send((
                session,
                VoiceCommand::CameraPreviewStart {
                    device,
                    attempt,
                    session,
                },
            ))
            .is_err()
        {
            let message = t(
                "gpui.ui.a_voice_operation_is_already_in_progress_try_again_in_a_moment",
            )
            .to_owned();
            let changed = {
                let mut machine = self.camera.lock_or_recover();
                machine.fail(attempt, session, message)
            };
            if changed {
                self.spawn_emit_camera(self.camera_status());
            }
        }
    }

    pub fn dispatch(self: &Arc<Self>, command: VoiceCommand) {
        if let VoiceCommand::CancelReprise = &command {
            self.arreter_reprise("abandon demandé");
            return;
        }
        if matches!(&command, VoiceCommand::RepriseAttempt(_))
            && self.reprise_courante().is_none()
        {
            return;
        }
        // The camera intentions never go through the queue: a closing must
        // invalidate and cut the stream even when a publication keeps the loop
        // busy or when the queue is full.
        if let VoiceCommand::CameraStop { attempt } = &command {
            self.camera_stop_intent(*attempt);
            return;
        }
        if let VoiceCommand::CameraPreview(device) = &command {
            self.camera_preview_intent(device.clone());
            return;
        }
        let updates_capture = matches!(
            &command,
            VoiceCommand::Mute(_)
                | VoiceCommand::Deafen(_)
                | VoiceCommand::Push(_)
                | VoiceCommand::Join(_)
                | VoiceCommand::RepriseAttempt(_)
                | VoiceCommand::Leave
                | VoiceCommand::Devices(_)
                | VoiceCommand::TranscriptionArmed { .. }
        );
        let mut feedback = None;
        {
            let mut controls = self.controls.lock_or_recover();
            let previous = *controls;
            match &command {
                VoiceCommand::Mute(value) => controls.muted = *value,
                VoiceCommand::Deafen(value) => controls.deafened = *value,
                VoiceCommand::Push(value) => controls.push(*value),
                VoiceCommand::Join(room) => {
                    let autre = self
                        .reprise_courante()
                        .is_some_and(|reprise| reprise.room != *room);
                    if autre {
                        self.arreter_reprise("autre salon rejoint");
                    }
                    controls.release();
                    if self.preferences.lock_or_recover().join_muted {
                        controls.muted = true;
                    }
                }
                VoiceCommand::RepriseAttempt(_) => {
                    if let Some(reprise) = self.reprise.lock_or_recover().as_ref() {
                        controls.release();
                        controls.muted = reprise.muet;
                        controls.deafened = reprise.sourd;
                    }
                }
                VoiceCommand::Leave => {
                    self.arreter_reprise("départ volontaire");
                    controls.release();
                }
                VoiceCommand::Devices(preferences)
                | VoiceCommand::TranscriptionArmed { preferences, .. } => {
                    controls.set_push_to_talk(preferences.push_to_talk);
                    *self.preferences.lock_or_recover() = preferences.clone();
                }
                VoiceCommand::ParticipantVolumes(preferences) => {
                    *self.preferences.lock_or_recover() = preferences.clone();
                }
                VoiceCommand::SharePreferences(preferences) => {
                    *self.preferences.lock_or_recover() = preferences.clone();
                    // Opening the overlay may wait for the native host (up to 5
                    // s): never on the GPUI thread.
                    let service = self.clone();
                    self.runtime.spawn(async move {
                        service.sync_cursor_overlay();
                    });
                }
                _ => {}
            }
            feedback = match &command {
                VoiceCommand::Mute(value) if previous.muted != *value => Some(if *value {
                    crate::cues::Cue::Mute
                } else {
                    crate::cues::Cue::Unmute
                }),
                VoiceCommand::Deafen(value) if previous.deafened != *value => Some(if *value {
                    crate::cues::Cue::Deafen
                } else {
                    crate::cues::Cue::Undeafen
                }),
                _ => feedback,
            };
            if matches!(
                &command,
                VoiceCommand::Mute(_) | VoiceCommand::Deafen(_) | VoiceCommand::Push(_)
            ) && previous == *controls
            {
                return;
            }
        }
        if matches!(
            &command,
            VoiceCommand::Join(_) | VoiceCommand::RepriseAttempt(_) | VoiceCommand::Leave
        ) {
            self.cues.cancel_automatic();
            self.reset_anti_rebond();
        }
        if let Some(cue) = feedback {
            self.play_cue(cue);
        }
        if matches!(&command, VoiceCommand::Leave) && self.state.lock_or_recover().room.is_some() {
            self.play_cue(crate::cues::Cue::Leave);
        }
        if matches!(
            &command,
            VoiceCommand::Join(_)
                | VoiceCommand::RepriseAttempt(_)
                | VoiceCommand::Leave
                | VoiceCommand::ConnectionLost
                | VoiceCommand::Deafen(true)
        ) || matches!(
            &command,
            VoiceCommand::Devices(p)
                | VoiceCommand::TranscriptionArmed { preferences: p, .. }
                if !p.memeboard_enabled
        )
        {
            crate::meme_overlay::arreter();
        }
        let est_join = matches!(
            command,
            VoiceCommand::Join(_) | VoiceCommand::RepriseAttempt(_)
        );
        let generation = if matches!(
            command,
            VoiceCommand::Join(_) | VoiceCommand::RepriseAttempt(_) | VoiceCommand::Leave
        ) {
            let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
            self.cancel_join.notify_waiters();
            generation
        } else {
            self.generation.load(Ordering::Acquire)
        };
        if matches!(command, VoiceCommand::Leave) {
            self.join_in_flight.store(false, Ordering::Release);
        }
        if est_join {
            self.join_in_flight.store(true, Ordering::Release);
        }
        if updates_capture {
            self.refresh_capture_gate();
        }
        if !self.enqueue(generation, command) && est_join {
            self.join_in_flight.store(false, Ordering::Release);
        }
    }

    fn enqueue(&self, generation: u64, command: VoiceCommand) -> bool {
        if self.commands.try_send((generation, command)).is_err() {
            let _ = self.events.try_send(Event::Voice(VoiceEvent::Error(
                t("gpui.ui.a_voice_operation_is_already_in_progress_try_again_in_a_moment").into(),
            )));
            false
        } else {
            true
        }
    }

    fn refresh_capture_gate(&self) {
        let controls = self.controls.lock_or_recover();
        let active = self.capture_generation.load(Ordering::Acquire);
        let allowed = active != 0
            && active == self.generation.load(Ordering::Acquire)
            && !controls.capture_muted();
        sion_native_audio::set_device_capture_allowed(allowed);
        sion_asr::note_native_mic_enabled(allowed);
        let mut state = self.state.lock_or_recover();
        state.muted = controls.capture_muted();
        state.deafened = controls.deafened;
        if !allowed {
            state.local_speaking = false;
        }
        let _ = self
            .events
            .try_send(Event::Voice(VoiceEvent::State(Box::new(state.clone()))));
    }

    pub fn play_cue(&self, cue: crate::cues::Cue) {
        self.play_cue_detail(cue, None);
    }

    /// Like [`Self::play_cue`], with the identity of the peer and/or the
    /// LiveKit reason added to the "requested" / "refused" lines.
    pub fn play_cue_detail(&self, cue: crate::cues::Cue, detail: Option<&str>) {
        let deafened = self.controls.lock_or_recover()
            .deafened;
        let preferences = self.preferences.lock_or_recover();
        self.cues.play_with_detail(cue, &preferences, deafened, detail);
    }

    /// Leaves the room (local command, kick, disconnection): no departure of a
    /// peer is waiting any more.
    fn reset_anti_rebond(&self) {
        self.anti_rebond.lock_or_recover().reset();
    }

    /// The overlay of the cursors of the viewers only exists when the setting
    /// is enabled **and** a share is running here: no permanent window (memory
    /// constraint of the project). Called at each transition (start/stop of a
    /// share, change of the setting during a share).
    fn sync_cursor_overlay(&self) {
        {
            let enabled = self.preferences.lock_or_recover()
                .share_cursor_overlay;
            let sharing = self.state.lock_or_recover()
                .sharing;
            if overlay_visible(enabled, sharing) {
                if crate::cursor_overlay::cursor_overlay_open() {
                    log::info!("[Sion][partage] overlay des curseurs ouvert");
                } else {
                    log::warn!(
                        "[Sion][partage] overlay des curseurs demandé mais hôte indisponible"
                    );
                }
            } else {
                if crate::cursor_overlay::cursor_overlay_is_open() {
                    log::info!("[Sion][partage] overlay des curseurs fermé");
                }
                crate::cursor_overlay::cursor_overlay_close();
            }
        }
    }

    /// `rejoindre_voix` publishes the membership with muted and deafened set to
    /// false. A microphone already off when entering (mute kept from one call
    /// to the next, automatic return at startup) would only be announced at the
    /// next change: the others would see an open microphone while this client
    /// shows it muted. The resumption after a cut already does the same; the
    /// AFK state already leaves from `connect` with the real state.
    async fn announce_controls_after_join(&self) {
        let (muted, deafened) = {
            let controls = self.controls.lock_or_recover();
            (controls.capture_muted(), controls.deafened)
        };
        if muted || deafened {
            log::info!("[Sion][vocal] entrée dans l'appel : muet={muted} sourd={deafened} annoncés");
            self.apply_controls().await;
        }
    }

    /// The AFK state (`sion-afk`) describes the user: cut for themselves (the
    /// audio tracks are no longer received), never the video nor their
    /// publications. Announced at the connection, at each toggle and with a 30
    /// s heartbeat.
    async fn publish_afk(&self, changed: bool) {
        let deafened = self.controls.lock_or_recover().deafened;
        if changed {
            log::info!("[Sion][vocal] AFK tx deafened={deafened}");
        } else {
            log::debug!("[Sion][vocal] AFK tx (battement) deafened={deafened}");
        }
        let _ = self
            .publish("sion-afk", json!({ "deafened": deafened }))
            .await;
    }

    /// Viewer packets received: those that target THIS client's share feed the
    /// native overlay of the sharer. A hiding without a target erases
    /// everything.
    fn push_cursor_to_overlay(
        &self,
        topic: &str,
        data: &Value,
        sender: &str,
        name: Option<&str>,
        coords: Option<(f32, f32)>,
    ) {
        if !crate::cursor_overlay::cursor_overlay_is_open() {
            return;
        }
        let untargeted_expire = topic == "sion-cursor"
            && data["expire"] == true
            && data["t"].as_str().is_none();
        let cible = data["t"].as_str();
        if !untargeted_expire && !self.overlay_target_is_me(cible) {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if data["expire"] == true {
            crate::cursor_overlay::cursor_overlay_clear(sender.to_owned());
            return;
        }
        if topic == "sion-cursor-click" && data["click"] == true {
            if let Some((x, y)) = coords {
                crate::cursor_overlay::cursor_overlay_push_click(
                    sender.to_owned(),
                    x,
                    y,
                    now + 800,
                );
            }
            return;
        }
        if let (Some((x, y)), Some(name)) = (coords, name) {
            crate::cursor_overlay::cursor_overlay_push(
                sender.to_owned(),
                name.to_owned(),
                x,
                y,
                now + 5_000,
            );
        }
    }

    fn overlay_target_is_me(&self, target: Option<&str>) -> bool {
        let Some(target) = target else {
            return false;
        };
        self.own_identity.lock_or_recover().as_deref() == Some(target)
    }

    async fn emit(&self, event: VoiceEvent) {
        let _ = self.events.send(Event::Voice(event)).await;
    }

    /// Records a disconnection waiting for the grace period for this LiveKit
    /// identity and returns its token. Called synchronously when
    /// `ParticipantDisconnected` arrives, before any network reading: an
    /// immediate reconnection can therefore not go before the recording.
    fn ouvrir_attente_temoin(&self, identite: &str) -> u64 {
        self.temoins_en_attente.lock_or_recover().ouvrir(identite)
    }

    /// The same identity (user + device) appeared again in LiveKit: cancels the
    /// deferred publication of its witness. Another device of the same user
    /// does not touch the wait.
    fn annuler_attente_temoin(&self, identite: &str) {
        let annulee = self.temoins_en_attente.lock_or_recover().annuler(identite);
        if annulee {
            log::info!("[Sion][vocal] témoin annulé : {identite} est revenue pendant la grâce");
        }
    }

    /// True when this disconnection still waits for its grace period (neither
    /// cancelled by a reconnection nor replaced by a more recent one).
    fn attente_temoin_ouverte(&self, identite: &str, jeton: u64) -> bool {
        self.temoins_en_attente
            .lock_or_recover()
            .en_attente(identite, jeton)
    }

    /// Removes the wait when it is still that of this token.
    fn clore_attente_temoin(&self, identite: &str, jeton: u64) {
        self.temoins_en_attente
            .lock_or_recover()
            .clore(identite, jeton);
    }

    /// Cancels all the waits for a witness: a probable local cut (several peers
    /// gone together) makes all the "departures" suspicious.
    fn annuler_toutes_attentes_temoin(&self, raison: &str) {
        let n = self.temoins_en_attente.lock_or_recover().vider();
        if n > 0 {
            log::info!("[Sion][vocal] {n} témoin(s) annulé(s) : {raison}");
        }
    }

    /// Records a connection event of THIS LiveKit session. It blocks any
    /// publication of a witness within its window: the peers who "disappeared"
    /// at that time left this client's view, not the call.
    fn noter_evenement_connexion(&self) {
        *self.dernier_evenement_connexion.lock_or_recover() = Some(Instant::now());
    }

    /// True when this session had a connection event within the `[disconnection
    /// - 10 s, now]` window.
    fn coupure_locale_recente(&self, debut_coupure: Instant) -> bool {
        let dernier = *self.dernier_evenement_connexion.lock_or_recover();
        crate::call_witness::evenement_local_dans_fenetre(dernier, debut_coupure)
    }

    /// Records the disconnection of a peer and returns `true` when it completes
    /// the signature of a local cut (at least two distinct peers gone less than
    /// 3 s apart).
    fn noter_deconnexion_pair(&self, identite: &str) -> bool {
        let maintenant = Instant::now();
        let mut recentes = self.deconnexions_recentes.lock_or_recover();
        recentes.retain(|(_, instant)| {
            maintenant.duration_since(*instant) <= crate::call_witness::FENETRE_COUPURE_LOCALE
        });
        recentes.push((identite.to_owned(), maintenant));
        crate::call_witness::coupure_locale_signature(&recentes)
    }

    /// A peer is back: their disconnection no longer counts in the signature of
    /// a local cut for the next departures.
    fn oublier_deconnexion_pair(&self, identite: &str) {
        self.deconnexions_recentes
            .lock_or_recover()
            .retain(|(id, _)| id != identite);
    }

    /// A peer has just been cut by LiveKit: publishes a witness that
    /// invalidates their `call.member` declaration, after the `GRACE_TEMOIN`
    /// grace period. A reconnection of the same identity or the end of the
    /// voice session during this delay cancels the publication. Those who are
    /// not elected wait `ATTENTE_AUTRE_PUBLIEUR` longer, then read the state
    /// again. Failed publication (rights, network): local cache, without a user
    /// error.
    #[allow(clippy::too_many_arguments)]
    async fn observer_deconnexion(
        self: &Arc<Self>,
        identite: &str,
        raison: &str,
        connectes: &[String],
        mon_identite: &str,
        left_ts: i64,
        generation: u64,
        jeton: u64,
        room: Arc<Room>,
        debut_coupure: Instant,
        pairs_partis_ensemble: bool,
    ) {
        let Some((user_id, device_id)) = crate::call_witness::identite_decomposee(identite) else {
            self.clore_attente_temoin(identite, jeton);
            return;
        };
        let Some(salon) = self.state.lock_or_recover().room.clone() else {
            self.clore_attente_temoin(identite, jeton);
            return;
        };
        let declarations = match self.core.declarations_appel(&salon).await {
            Ok(declarations) => declarations,
            Err(error) => {
                log::warn!("[Sion][vocal] témoin : déclarations illisibles dans {salon} : {error}");
                self.clore_attente_temoin(identite, jeton);
                return;
            }
        };
        // Several devices: target the one whose LiveKit identity carries the
        // id.
        let Some(declaration) = declarations
            .iter()
            .find(|d| d.user_id == user_id && d.device_id == device_id)
        else {
            self.clore_attente_temoin(identite, jeton);
            return;
        };
        // Time of the disconnection, taken when the event arrives — not after
        // the reading of the declarations: someone who reconnected in the
        // meantime would have written their declaration again AFTER this
        // `left_ts` and must not be hidden.
        let temoin = crate::call_witness::TemoinLocal {
            salon: salon.clone(),
            state_key: declaration.state_key.clone(),
            user_id: user_id.clone(),
            device_id: device_id.clone(),
            membership_ts: declaration.membership_ts,
            left_ts,
        };
        let contenu = json!({
            "user_id": temoin.user_id.clone(),
            "device_id": temoin.device_id.clone(),
            "membership_ts": temoin.membership_ts,
            "left_ts": temoin.left_ts,
            "reason": raison,
        });
        // Election frozen at the disconnection: the elected client publishes
        // after the grace period, the others also give it time to publish
        // before reading the state again.
        let est_elu = crate::call_witness::elu(connectes, mon_identite)
            .is_some_and(|elu| elu == mon_identite);
        let delai = if est_elu {
            crate::call_witness::GRACE_TEMOIN
        } else {
            crate::call_witness::GRACE_TEMOIN + crate::call_witness::ATTENTE_AUTRE_PUBLIEUR
        };
        tokio::time::sleep(delai).await;
        let reconnecte = !self.attente_temoin_ouverte(identite, jeton);
        let session_active = generation == self.generation.load(Ordering::Acquire);
        let coupure_locale = pairs_partis_ensemble || self.coupure_locale_recente(debut_coupure);
        match crate::call_witness::suite_apres_grace(reconnecte, session_active, coupure_locale) {
            crate::call_witness::SuiteTemoin::Publier => {}
            crate::call_witness::SuiteTemoin::AnnulerReconnexion => {
                if pairs_partis_ensemble || self.coupure_locale_recente(debut_coupure) {
                    log::info!(
                        "[Sion][vocal] témoin non publié pour {} ({}) : coupure locale de notre session LiveKit (attente annulée)",
                        temoin.user_id,
                        temoin.device_id
                    );
                } else {
                    log::info!(
                        "[Sion][vocal] témoin non publié pour {} ({}) : revenue pendant la grâce",
                        temoin.user_id,
                        temoin.device_id
                    );
                }
                self.clore_attente_temoin(identite, jeton);
                return;
            }
            crate::call_witness::SuiteTemoin::AnnulerCoupureLocale => {
                log::info!(
                    "[Sion][vocal] témoin non publié pour {} ({}) : coupure locale de notre session LiveKit (reconnexion/reprise ou pairs partis ensemble)",
                    temoin.user_id,
                    temoin.device_id
                );
                self.clore_attente_temoin(identite, jeton);
                return;
            }
            crate::call_witness::SuiteTemoin::AnnulerSession => {
                log::info!(
                    "[Sion][vocal] témoin non publié pour {} ({}) : session vocale quittée",
                    temoin.user_id,
                    temoin.device_id
                );
                self.clore_attente_temoin(identite, jeton);
                return;
            }
        }
        // Direct source of truth: when the identity came back to the SFU during
        // the grace period without a `ParticipantConnected` (LiveKit session
        // resumed), there is nothing to hide.
        if room
            .remote_participants()
            .keys()
            .any(|presente| presente.as_str() == identite)
        {
            log::info!(
                "[Sion][vocal] témoin non publié pour {} ({}) : présent dans LiveKit à la fin de la grâce",
                temoin.user_id,
                temoin.device_id
            );
            self.clore_attente_temoin(identite, jeton);
            return;
        }
        // The declaration carries `com.sion.delayed_leave`: its client
        // registered an MSC4140 delayed leave, the server will write `{}` by
        // itself. Publishing a witness too would hide a declaration that the
        // server is going to remove anyway — and would give a third party a
        // right that they do not have. The local cache keeps its immediate
        // effect for the display.
        if !crate::call_witness::doit_temoigner(declaration.depart_differe) {
            log::info!(
                "[Sion][vocal] témoin non publié pour {} ({}) : départ différé MSC4140 déposé",
                temoin.user_id,
                temoin.device_id
            );
            self.emit(VoiceEvent::TemoinLocal(temoin.clone())).await;
            self.clore_attente_temoin(identite, jeton);
            return;
        }
        // Last barrier: a local connection event may have arrived during the
        // reading of the existing state (publication by those who are not
        // elected).
        if pairs_partis_ensemble || self.coupure_locale_recente(debut_coupure) {
            log::info!(
                "[Sion][vocal] témoin non publié pour {} ({}) : coupure locale de notre session LiveKit (avant publication)",
                temoin.user_id,
                temoin.device_id
            );
            self.clore_attente_temoin(identite, jeton);
            return;
        }
        if est_elu {
            self.publier_temoin(&temoin, contenu).await;
        } else {
            let existant = self.temoin_existant(&temoin.salon, &temoin.state_key).await;
            if crate::call_witness::doit_publier(existant.as_ref(), temoin.left_ts) {
                self.publier_temoin(&temoin, contenu).await;
            }
        }
        self.clore_attente_temoin(identite, jeton);
    }

    /// A leave witness published against THIS client's declaration, after its
    /// last writing, hides it everywhere: it is written again at once through
    /// the same path as the periodic renewal (`Etat::annoncer`). Once per
    /// witness (`deja`), from the Tokio runtime of the service.
    async fn reparer_temoin(
        &self,
        salon: &str,
        user_id: &str,
        device_id: &str,
        deja: &mut Option<i64>,
    ) {
        let Ok(declarations) = self.core.declarations_appel(salon).await else {
            return;
        };
        let Some(ma) = declarations
            .iter()
            .find(|d| d.user_id == user_id && d.device_id == device_id)
        else {
            return;
        };
        let Ok(temoins) = self
            .core
            .etats(salon, sion_matrix::TYPE_TEMOIN_APPEL)
            .await
        else {
            return;
        };
        let Some(left_ts) = crate::call_witness::reparation_necessaire(
            &ma.state_key,
            ma.origin_server_ts,
            &temoins,
            *deja,
        ) else {
            return;
        };
        if self.core.annoncer_voix().await {
            *deja = Some(left_ts);
            log::info!("[Sion][vocal] témoin contre moi, déclaration réécrite");
        }
    }

    /// Content of the witness already written at this key, if any.
    async fn temoin_existant(&self, salon: &str, cle: &str) -> Option<Value> {
        self.core
            .etats(salon, sion_matrix::TYPE_TEMOIN_APPEL)
            .await
            .ok()?
            .into_iter()
            .find(|etat| etat.state_key == cle)
            .map(|etat| etat.content)
    }

    /// Publishes the witness; on a failure (403, network…), keeps it locally.
    async fn publier_temoin(&self, temoin: &crate::call_witness::TemoinLocal, contenu: Value) {
        match self
            .core
            .envoyer_etat(
                &temoin.salon,
                sion_matrix::TYPE_TEMOIN_APPEL,
                &temoin.state_key,
                contenu,
            )
            .await
        {
            Ok(()) => log::info!(
                "[Sion][vocal] témoin publié pour {} ({}) dans {}",
                temoin.user_id,
                temoin.device_id,
                temoin.salon
            ),
            Err(error) => {
                log::warn!(
                    "[Sion][vocal] témoin non publié pour {} ({}) dans {} : {error} — repli cache local",
                    temoin.user_id,
                    temoin.device_id,
                    temoin.salon
                );
                self.emit(VoiceEvent::TemoinLocal(temoin.clone())).await;
            }
        }
    }
    /// Retracts the witnesses that hide a peer who IS present in LiveKit: the
    /// person is in the call, the declaration is valid, the witness is wrong
    /// (it targets a cut that was not one). Any connected GPUI client can do
    /// it; the election is that of the publication (smallest user id), the
    /// others wait then read again. The retraction content has NO `left_ts`:
    /// the engine ignores it, and the clients that do not repair themselves
    /// become right again. A single writing per witness (`deja`: state key ->
    /// left_ts).
    async fn retracter_temoins(
        &self,
        salon: &str,
        mon_identite: &str,
        room: &Room,
        deja: &mut HashMap<String, i64>,
    ) {
        let presentes: Vec<String> = room
            .remote_participants()
            .keys()
            .map(|identite| identite.as_str().to_owned())
            .collect();
        if presentes.is_empty() {
            return;
        }
        let Ok(declarations) = self.core.declarations_appel(salon).await else {
            return;
        };
        let Ok(temoins) = self
            .core
            .etats(salon, sion_matrix::TYPE_TEMOIN_APPEL)
            .await
        else {
            return;
        };
        let Some((moi, _)) = crate::call_witness::identite_decomposee(mon_identite) else {
            return;
        };
        let retractations = crate::call_witness::retractations_necessaires(
            &declarations,
            &temoins,
            &presentes,
            &moi,
        );
        let elu = crate::call_witness::elu(&presentes, mon_identite);
        for retractation in retractations {
            if deja.get(&retractation.state_key) == Some(&retractation.left_ts) {
                continue;
            }
            if elu.as_deref() != Some(mon_identite) {
                // The elected client has priority: it is given time to write,
                // then the state is read again before acting in its place.
                tokio::time::sleep(crate::call_witness::ATTENTE_AUTRE_PUBLIEUR).await;
                let Ok(actuels) = self
                    .core
                    .etats(salon, sion_matrix::TYPE_TEMOIN_APPEL)
                    .await
                else {
                    continue;
                };
                let encore = actuels.iter().any(|etat| {
                    crate::call_witness::temoin_encore_actif(
                        etat,
                        &retractation.state_key,
                        retractation.left_ts,
                    )
                });
                if !encore {
                    deja.insert(retractation.state_key.clone(), retractation.left_ts);
                    continue;
                }
            }
            let contenu = json!({
                "retracted": true,
                "retracted_ts": self.core.maintenant_serveur(),
                "retracted_by": moi,
                "user_id": retractation.user_id,
                "device_id": retractation.device_id,
            });
            match self
                .core
                .envoyer_etat(
                    salon,
                    sion_matrix::TYPE_TEMOIN_APPEL,
                    &retractation.state_key,
                    contenu,
                )
                .await
            {
                Ok(()) => {
                    deja.insert(retractation.state_key.clone(), retractation.left_ts);
                    log::info!(
                        "[Sion][vocal] témoin rétracté pour {} ({}) dans {}",
                        retractation.user_id,
                        retractation.device_id,
                        salon
                    );
                    // The local fallback cache must not go on hiding this peer
                    // when this client's own publication had failed.
                    self.emit(VoiceEvent::TemoinOublie {
                        salon: salon.to_owned(),
                        user_id: retractation.user_id,
                        device_id: retractation.device_id,
                    })
                    .await;
                }
                Err(error) => log::warn!(
                    "[Sion][vocal] témoin non rétracté pour {} ({}) dans {} : {error}",
                    retractation.user_id,
                    retractation.device_id,
                    salon
                ),
            }
        }
    }

    async fn change<T>(&self, apply: impl FnOnce(&mut VoiceSnapshot) -> T) -> T {
        let (snapshot, result) = {
            let mut state = self.state.lock_or_recover();
            let previous = state.clone();
            let result = apply(&mut state);
            // LiveKit can report audio levels repeatedly while the same people
            // keep speaking. The UI displays identities, not those levels.
            if *state == previous {
                return result;
            }
            (state.clone(), result)
        };
        self.emit(VoiceEvent::State(Box::new(snapshot))).await;
        result
    }

    async fn execute(self: &Arc<Self>, command: VoiceCommand, generation: u64) -> Result<()> {
        match command {
            VoiceCommand::ParticipantVolumes(_) => self.apply_participant_volumes().await,
            VoiceCommand::SharePreferences(_) => self.sync_cursor_overlay(),
            VoiceCommand::ApplyShare => self.apply_share().await?,
            VoiceCommand::ShareVideoVisible(key, visible) => {
                self.set_video_visible(key, visible).await
            }
            VoiceCommand::ModerationEvent(event) => {
                self.moderation_event(event, generation).await?
            }
            VoiceCommand::Join(room) => {
                let result = self.join(room.clone(), generation).await;
                self.fin_join(&room, generation, &result).await;
                if result.is_ok()
                    && self.state.lock_or_recover().room.as_deref() == Some(room.as_str())
                {
                    self.announce_controls_after_join().await;
                }
                result?
            }
            VoiceCommand::RepriseAttempt(room) => {
                let result = self.join(room.clone(), generation).await;
                let ok = result.is_ok()
                    && self.state.lock_or_recover().room.as_deref() == Some(room.as_str());
                match &result {
                    Ok(()) if ok => {
                        // The deafened state comes back after the resumption;
                        // the microphone was already published muted by
                        // `connect`.
                        self.apply_controls().await;
                        self.publish_afk(true).await;
                        self.arreter_reprise("salon rejoint");
                    }
                    Ok(()) => {}
                    Err(error) => {
                        log::warn!(
                            "[Sion][voix] reconnexion : essai échoué pour {room} ({error:#})"
                        );
                        // Retrying would not lift this refusal (missing audio
                        // service, access refused): it is said once.
                        if echec_connexion_definitif(error) {
                            self.arreter_reprise("échec définitif");
                            self.emit(VoiceEvent::Error(format!("{error:#}"))).await;
                        }
                    }
                }
                self.noter_resultat_reprise(ok);
            }
            VoiceCommand::CancelReprise => {}
            VoiceCommand::Leave | VoiceCommand::ConnectionLost => {
                let _transition = self.transition.lock().await;
                self.leave_inner().await;
            }
            VoiceCommand::Deafen(_) => {
                self.apply_controls().await;
                // Immediate AFK announcement.
                self.publish_afk(true).await;
            }
            VoiceCommand::Mute(_) | VoiceCommand::Push(_) => self.apply_controls().await,
            VoiceCommand::Share => self.toggle_share().await?,
            VoiceCommand::ShareFirstFrame(id) => {
                self.publish_share_after_first_frame(id).await?
            }
            VoiceCommand::ShareFailed(id) | VoiceCommand::ShareTimedOut(id) => {
                let timed_out = matches!(command, VoiceCommand::ShareTimedOut(_));
                let current = self
                    .session
                    .lock()
                    .await
                    .as_ref()
                    .and_then(|session| session.capture.as_ref())
                    .is_some_and(|capture| capture.id == id);
                if current {
                    self.toggle_share().await?;
                    if timed_out {
                        // On Linux, the picker is that of the portal: the
                        // message explains how to unblock a silent portal.
                        #[cfg(target_os = "linux")]
                        anyhow::bail!(t("gpui.ui.share_selector_never_answered_portal"));
                        #[cfg(not(target_os = "linux"))]
                        anyhow::bail!(t("gpui.ui.share_selector_never_answered"));
                    }
                    anyhow::bail!(t("gpui.ui.screen_sharing_was_canceled_or_interrupted"));
                }
            }
            VoiceCommand::CameraPreviewStart {
                device,
                attempt,
                session,
            } => self.camera_preview_start(device, attempt, session).await?,
            VoiceCommand::CameraPublish { attempt, session } => {
                self.camera_publish(attempt, session).await?
            }
            VoiceCommand::CameraDevices => {
                let devices = tokio::task::spawn_blocking(crate::camera::devices).await;
                match devices {
                    Ok(Ok(list)) => {
                        self.emit(VoiceEvent::CameraDevices(list)).await;
                    }
                    Ok(Err(error)) => {
                        self.emit(VoiceEvent::CameraDevices(Vec::new())).await;
                        log::warn!("[Sion][caméra] énumération dédiée échouée : {error:?}");
                    }
                    Err(error) => {
                        self.emit(VoiceEvent::CameraDevices(Vec::new())).await;
                        log::warn!("[Sion][caméra] énumération dédiée interrompue : {error:?}");
                    }
                }
            }
            VoiceCommand::CameraStop { attempt } => {
                // Intercepted in `dispatch`: never queued.
                self.camera_stop_intent(attempt);
            }
            VoiceCommand::CameraPreview(device) => {
                // Intercepted in `dispatch`: never queued.
                self.camera_preview_intent(device);
            }
            VoiceCommand::CameraEffects { version, settings } => {
                // The version check, the configuration and the commit are made
                // under the lock of the authority, on a blocking job: an
                // outdated answer never saves anything and a concurrent capture
                // reads the same truth again.
                let authority = self.camera_effects.clone();
                let control = crate::camera_effects::control();
                let outcome = tokio::task::spawn_blocking(move || {
                    authority.apply(control.as_ref(), version, settings)
                })
                .await?;
                match outcome {
                    crate::camera_effects_service::ApplyOutcome::Applied(effective) => {
                        // The new revision is already installed: wake the
                        // preview without waiting for the next picture,
                        // otherwise a slow camera keeps a copy of the old
                        // revision.
                        self.notify_camera_preview();
                        self.emit(VoiceEvent::CameraEffectsApplied {
                            version,
                            settings: effective.settings,
                        })
                        .await;
                    }
                    crate::camera_effects_service::ApplyOutcome::Stale
                    | crate::camera_effects_service::ApplyOutcome::Superseded => {}
                    crate::camera_effects_service::ApplyOutcome::Failed(error) => {
                        // Nothing is saved: the UI goes back to the last
                        // configuration really applied.
                        self.emit(VoiceEvent::CameraEffectsFailed { version, error })
                            .await;
                    }
                }
            }
            VoiceCommand::CameraEffectsStatus => {
                let status = tokio::task::spawn_blocking(|| {
                    let control = crate::camera_effects::control();
                    let status = control.status.lock_or_recover();
                    (status.ready, status.error.clone())
                })
                .await?;
                self.emit(VoiceEvent::CameraEffectsStatus {
                    ready: status.0,
                    error: status.1,
                })
                .await;
            }
            VoiceCommand::CameraFailed(token) => self.camera_capture_failed(token).await?,
            VoiceCommand::Devices(_) => {
                let preferences = self.preferences.lock_or_recover().clone();
                configure_processing(&preferences);
                if let Some(session) = self.session.lock().await.as_mut() {
                    let requested = [
                        preferences.input_device.clone(),
                        preferences.output_device.clone(),
                    ];
                    if requested != session.audio_selection {
                        let audio = session.audio.clone();
                        let old = session.audio_selection.clone();
                        let next = preferences.clone();
                        session.audio_selection = tokio::task::spawn_blocking(move || {
                            configure_devices(&audio, &next, Some(&old))
                        })
                        .await??;
                    }
                    settings::update_quality(session, &preferences.audio_quality).await?;
                }
                self.update_meter_devices(&preferences).await?;
                // The camera effects have their own versioned command
                // (`CameraEffects`): `Devices` does not apply them, so that a
                // single logic owns the effective configuration.
                self.apply_controls().await;
            }
            VoiceCommand::Enumerate => {
                let devices = tokio::task::spawn_blocking(|| -> Result<Value> {
                    let audio = ouvrir_audio()?;
                    let mut devices = audio_device_list(&audio);
                    devices["camera"] = json!(crate::camera::devices().unwrap_or_default());
                    Ok(devices)
                })
                .await??;
                self.emit(VoiceEvent::Devices(devices)).await;
            }
            VoiceCommand::AudioSettings(active) => self.set_audio_settings(active).await?,
            VoiceCommand::Sound(sound) => {
                let played = self.play_sound(&sound.mxc_url, sound.gain as f32).await?;
                // Announced duration: the one really read when the playback
                // measured it, otherwise the metadata of the board (3 s
                // fallback).
                let metadata = sound
                    .duration
                    .and_then(|duration| u64::try_from(duration).ok())
                    .unwrap_or(0);
                let duration = announced_sound_badge_ms(played, metadata);
                let emoji = sound
                    .emoji
                    .clone()
                    .filter(|emoji| !emoji.trim().is_empty())
                    .unwrap_or_else(|| "🔊".to_owned());
                self.publish("sion-soundboard", json!({ "mxc": sound.mxc_url, "emoji": emoji, "duration": duration, "gain": sound.gain })).await?;
                // Local badge only after a successful sending: LiveKit does not
                // send the packet back to its sender.
                if let Some(identity) = self.local_identity() {
                    self.show_sound_badge(&identity, &emoji, duration, generation)
                        .await;
                }
                self.emit(VoiceEvent::Played {
                    event: sound.event_id,
                    meme: false,
                })
                .await;
            }
            VoiceCommand::Meme(meme) => {
                if self.allow_meme("local") {
                    let request = self.reserve_meme(generation);
                    let sender = self
                        .session
                        .lock()
                        .await
                        .as_ref()
                        .map(|session| {
                            let local = session.room.local_participant();
                            let identity = local.identity().to_string();
                            self.display_name(&identity, &local.name())
                        })
                        .unwrap_or_else(|| "Moi".into());
                    let service = self.clone();
                    let source = meme.mxc_url.clone();
                    let gain = meme.gain as f32;
                    // Do not hold the command worker during a download. All
                    // receivers can start fetching at the same time as us.
                    if let Some(request) = request {
                        self.runtime.spawn(async move {
                            if let Err(error) = service
                                .play_meme(request, &source, gain, sender, generation)
                                .await
                            {
                                service.emit(VoiceEvent::Error(error.to_string())).await;
                            }
                        });
                    }
                    let announced = meme
                        .duration_ms
                        .unwrap_or(MEME_BADGE_MAX_MS as i64)
                        .min(MEME_BADGE_MAX_MS as i64);
                    self.publish("sion-memeboard", json!({ "mxc": meme.mxc_url, "emoji": "🎬", "duration": announced, "gain": meme.gain })).await?;
                    // Local meme: 🎬 badge after the successful sending, with
                    // the announced duration (limited to 10 s).
                    if let Some(identity) = self.local_identity() {
                        self.show_sound_badge(
                            &identity,
                            "🎬",
                            u64::try_from(announced).unwrap_or(0),
                            generation,
                        )
                        .await;
                    }
                    self.emit(VoiceEvent::Played {
                        event: meme.event_id,
                        meme: true,
                    })
                    .await;
                } else {
                    anyhow::bail!(t("gpui.ui.wait_a_few_seconds_before_playing_another_meme"));
                }
            }
            VoiceCommand::TranscriptionArmed {
                room,
                armed,
                preferences,
            } => {
                self.set_transcription(room, armed, preferences, generation)
                    .await?;
            }
            VoiceCommand::TranscriptSession(_event) => {
                self.apply_transcript_session(_event).await?;
            }
            VoiceCommand::TranscriptMarkerV2(_event) => {
                self.apply_transcript_marker_v2(_event).await?;
            }
            VoiceCommand::EndTranscriptSession { room, session } => {
                self.end_transcript_session(room, session).await?;
            }
            VoiceCommand::TranscriptJoinRequest { room, session } => {
                self.request_transcript_join(room, session, generation).await?;
            }
            VoiceCommand::TranscriptJoinOffer(event) => {
                self.transcript_join_offer(event, generation).await?;
            }
            VoiceCommand::TranscriptInvitesReevaluate => {
                self.reevaluate_transcript_invites().await?;
            }
        }
        Ok(())
    }

    /// Common path of a transcription session: authenticated Matrix echo or
    /// local ACK of an `end` that this client has just published.
    /// `Sessions::absorb` returns `Ignored` for an id already ended, so the
    /// local stop is only played once and an echo restarts neither a sending
    /// nor a toggle.
    async fn apply_transcript_session(
        self: &Arc<Self>,
        event: sion_matrix::EvenementSion,
    ) -> Result<()> {
        let room = self.state.lock_or_recover().room.clone();
        // Room guard: an event of another room (or received after a departure)
        // touches neither the session nor the engine.
        if room.as_deref() != Some(&event.salon) {
            return Ok(());
        }
        let Some(parsed) = transcript_session_event(&event) else {
            return Ok(());
        };
        // A linked v2 session is authoritative: the v1 markers of an older
        // client must not move the engine to the voice room.
        if !crate::transcription::legacy_session_allowed(&self.v2_sessions.lock_or_recover()) {
            log::info!("[Sion][transcribe] marqueur v1 ignoré : session v2 liée");
            return Ok(());
        }
        let now = chrono::Utc::now().timestamp_millis();
        let change = self.transcript_sessions.lock_or_recover()
            .absorb(&parsed, now);
        match change {
            crate::transcription::SessionChange::Ignored => {}
            crate::transcription::SessionChange::Started => {
                self.transcript_proposed
                    .store(false, Ordering::Release);
                let armed = self.state.lock_or_recover()
                    .transcription_armed;
                log::info!(
                    "[Sion][transcribe] session adoptée : armé={armed}, moteur recalculé"
                );
                // Immediate computation: an active session is enough, even
                // without any armed peer.
                self.update_transcription().await?;
            }
            crate::transcription::SessionChange::Ended => {
                self.transcript_proposed
                    .store(false, Ordering::Release);
                let was_active = {
                    let state = self.state.lock_or_recover();
                    state.transcription_armed || state.transcribing
                };
                if was_active {
                    self.change(|state| state.transcription_armed = false)
                        .await;
                    if self
                        .publish("sion-transcribe-arm", json!({ "armed": false }))
                        .await
                        .is_err()
                    {
                        log::warn!("[Sion][transcribe] désarmement non publié");
                    }
                }
                log::info!(
                    "[Sion][transcribe] session terminée : participation locale arrêtée"
                );
                // Stop the engine before considering the session closed: `stop`
                // also closes the publication and joins the thread, so no
                // segment later than the end is sent.
                self.update_transcription().await?;
            }
        }
        Ok(())
    }

    /// v2 marker of the voice room: the first `link` (server order) becomes the
    /// authoritative session; an `end` of this id stops the engine. A losing
    /// proposal of this client publishes an `end superseded` and writes nothing
    /// else in the voice room.
    async fn apply_transcript_marker_v2(
        self: &Arc<Self>,
        event: sion_matrix::EvenementSion,
    ) -> Result<()> {
        let room = self.state.lock_or_recover().room.clone();
        if room.as_deref() != Some(event.salon.as_str()) {
            return Ok(());
        }
        let Some(marker) = crate::transcription::parse_v2_marker(&event) else {
            return Ok(());
        };
        let order = (event.ts, event.event_id.clone());
        let change = self.v2_sessions.lock_or_recover().absorb(&marker, order);
        match change {
            crate::transcription::V2Change::Ignored => {}
            crate::transcription::V2Change::Start => {
                log::info!(
                    "[Sion][transcribe] start v2 vu (id {}, salon {})",
                    marker.id,
                    event.salon
                );
            }
            crate::transcription::V2Change::Linked => {
                self.transcript_proposed.store(false, Ordering::Release);
                // This client's proposal was adopted as the link: this room
                // carries the history and will never be abandoned automatically
                // again.
                if self.v2_created.lock_or_recover()
                    .as_ref()
                    .is_some_and(|(id, _)| id == &marker.id)
                {
                    self.v2_created_linked.store(true, Ordering::Release);
                }
                // Cuts the legacy publication before any switch: even a segment
                // already read must not go to the voice room.
                if let Some((running, _)) = self.transcription.lock().await.as_ref() {
                    running.suspend_publication();
                }
                self.abandon_superseded_room(&event.salon, &marker.id).await;
                log::info!(
                    "[Sion][transcribe] lien v2 adopté : session {} -> {}",
                    marker.id,
                    marker.room.as_deref().unwrap_or_default()
                );
                self.update_transcription().await?;
                // An invitation already received can now be validated, and the
                // request of a latecomer may be waiting for an answer.
                self.reevaluate_transcript_invites().await?;
                self.respond_to_recent_requests(&event.salon).await;
                // Armed but not a member yet: the Start click is a consent, the
                // joining is requested without waiting for another click.
                self.maybe_request_transcript_join(&event.salon, &marker.id);
            }
            crate::transcription::V2Change::Ended => {
                log::info!("[Sion][transcribe] fin v2 reçue (session {})", marker.id);
                self.responder.lock_or_recover().forget_session(&marker.id);
                // A `stale` end comes from the recovery of a dead link: it does
                // not disarm the click that has just started and that will
                // propose a new session.
                let disarm = marker.reason.as_deref() != Some(crate::transcription::V2_END_REASON_STALE);
                self.on_v2_session_ended(&marker.id, disarm).await;
                self.update_transcription().await?;
            }
        }
        Ok(())
    }

    /// End of a v2 session, local or Matrix echo: the end disarms. No client
    /// publishes a `start` again before a new Start click. Idempotent: the echo
    /// of a local end replays nothing. `disarm` is false for a `stale` end,
    /// which comes from the recovery of a history link and must not cut the
    /// click in progress.
    async fn on_v2_session_ended(self: &Arc<Self>, session: &str, disarm: bool) {
        self.transcript_proposed.store(false, Ordering::Release);
        {
            let mut created = self.v2_created.lock_or_recover();
            if created.as_ref().is_some_and(|(id, _)| id == session) {
                created.take();
                self.v2_created_linked.store(false, Ordering::Release);
            }
        }
        self.v2_join_requested.lock_or_recover().remove(session);
        self.pending_consents
            .lock_or_recover()
            .forget_session(session);
        self.persist_consents().await;
        let (armed, waiting, retry) = {
            let state = self.state.lock_or_recover();
            (
                state.transcription_armed,
                state.transcript_waiting,
                state.transcript_wait_retry,
            )
        };
        if disarm && crate::transcription::end_requires_disarm(armed, waiting, retry) {
            self.change(|state| {
                state.transcription_armed = false;
                state.transcript_waiting = false;
                state.transcript_wait_retry = false;
            })
            .await;
            if self
                .publish("sion-transcribe-arm", json!({ "armed": false }))
                .await
                .is_err()
            {
                log::warn!("[Sion][transcribe] désarmement de fin v2 non publié");
            }
            log::info!(
                "[Sion][transcribe] session v2 terminée : participation désarmée ({session})"
            );
        }
    }

    /// A v2 link is adopted and the microphone is armed, but the user is not a
    /// member of the session room yet: the Start click is a consent. A single
    /// request per session; `request_transcript_join` handles the retries, the
    /// invitation and the real joining.
    fn maybe_request_transcript_join(self: &Arc<Self>, voice_room: &str, session: &str) {
        let armed = self.state.lock_or_recover().transcription_armed;
        if !armed {
            return;
        }
        let first = self.v2_join_requested.lock_or_recover()
            .insert(session.to_owned());
        if !first {
            return;
        }
        log::info!("[Sion][transcribe] armé sans adhésion : demande de join ({session})");
        let service = self.clone();
        let room = voice_room.to_owned();
        let session = session.to_owned();
        let generation = self.generation.load(Ordering::Acquire);
        self.runtime.spawn(async move {
            if let Err(error) = service
                .request_transcript_join(room, session.clone(), generation)
                .await
            {
                log::warn!(
                    "[Sion][transcribe] demande de join automatique échouée ({session}) : {error:#}"
                );
            }
        });
    }

    /// Abandons the room that THIS client's proposal created when a concurrent
    /// `link` wins: `end superseded` for its id, then exit from the room.
    async fn abandon_superseded_room(
        self: &Arc<Self>,
        voice_room: &str,
        winning_id: &str,
    ) {
        let created = self.v2_created.lock_or_recover()
            .clone();
        let Some((id, session_room)) = created else {
            return;
        };
        if id == winning_id {
            return;
        }
        let ended = self.v2_sessions.lock_or_recover().is_ended(&id);
        let was_linked = self.v2_created_linked.load(Ordering::Acquire);
        if !crate::transcription::should_abandon_created(&id, winning_id, ended, was_linked) {
            // Room already authoritative or ended: it is the history of the
            // session, never left on its own.
            self.v2_created.lock_or_recover().take();
            self.v2_created_linked.store(false, Ordering::Release);
            log::info!(
                "[Sion][transcribe] salon v2 conservé (session {id}, terminé={ended}, lié={was_linked})"
            );
            return;
        }
        let now = chrono::Utc::now().timestamp_millis();
        let payload = crate::transcription::v2_end_payload(
            &id,
            Some(&session_room),
            "superseded",
            now,
        );
        if let Err(error) = self
            .core
            .envoyer_evenement(
                voice_room,
                crate::transcription::V2_MARKER_EVENT_TYPE,
                payload,
            )
            .await
        {
            log::warn!("[Sion][transcribe] end superseded non publié : {error}");
        }
        if let Err(error) = self.core.quitter(&session_room).await {
            log::warn!("[Sion][transcribe] salon perdant non quitté : {error}");
        }
        self.v2_created.lock_or_recover().take();
        self.v2_created_linked.store(false, Ordering::Release);
        log::info!(
            "[Sion][transcribe] salon v2 perdant abandonné (session {id})"
        );
    }


    /// "Join" click on a linked v2 session of which the user is not a member:
    /// saves the local consent (10 min) and publishes the request in the voice
    /// room. The microphone is **not** armed before the real joining.
    async fn request_transcript_join(
        self: &Arc<Self>,
        room: String,
        session: String,
        generation: u64,
    ) -> Result<()> {
        // A retransmission loop is already in flight for this session: a second
        // "Join/Ask again" click does not publish a request again.
        if self.transcript_join_retrying.lock_or_recover()
            .contains(&session)
        {
            return Ok(());
        }
        self.load_consents().await;
        let courant = self.state.lock_or_recover().room.clone();
        if courant.as_deref() != Some(room.as_str()) {
            return Ok(());
        }
        let lien = self.v2_sessions.lock_or_recover().link().cloned();
        let Some(lien) = lien.filter(|lien| lien.id == session && lien.parent == room) else {
            log::info!("[Sion][transcribe] join ignoré : session {session} non liée à ce vocal");
            return Ok(());
        };
        if self.v2_sessions.lock_or_recover().is_ended(&session) {
            log::info!("[Sion][transcribe] join ignoré : session {session} terminée");
            return Ok(());
        }
        if self.core.est_membre(&lien.room).await.unwrap_or(false) {
            self.finish_transcript_join(&room).await;
            return Ok(());
        }
        let now = chrono::Utc::now().timestamp_millis();
        self.pending_consents
            .lock_or_recover()
            .remember(crate::transcription::PendingConsent::new(
                &session,
                &lien.room,
                &room,
                now,
            ));
        self.persist_consents().await;
        self.change(|state| {
            state.transcript_waiting = true;
            state.transcript_wait_retry = false;
        })
        .await;
        if self
            .publish_transcript_request(&room, &session, &lien.room, generation)
            .await
        {
            self.spawn_transcript_request_retries(room, session, generation);
        } else {
            self.change(|state| state.transcript_wait_retry = true).await;
        }
        Ok(())
    }


    /// Sends the request again following the 5 s / 15 s / 45 s schedule. A
    /// single loop per session: an "Ask again" click must not stack loops that
    /// would publish several requests in parallel. Schedule used up without an
    /// invitation: when the session room has no member left, the link is dead
    /// and it is ended (`stale`) to let the normal proposal create a new
    /// session.
    fn spawn_transcript_request_retries(self: &Arc<Self>, room: String, session: String, generation: u64) {
        {
            let mut retrying = self.transcript_join_retrying.lock_or_recover();
            if !retrying.insert(session.clone()) {
                return;
            }
        }
        let service = self.clone();
        self.runtime.spawn(async move {
            // The return leaves this block, not the task: the guard is always
            // removed, even when given up (generation, link, membership).
            let completed = async {
                for attempt in 0..crate::transcription::JOIN_REQUEST_BACKOFF_MS.len() {
                    let Some(delay) = crate::transcription::join_request_delay_ms(attempt) else {
                        break;
                    };
                    tokio::time::sleep(Duration::from_millis(delay as u64)).await;
                    if service.generation.load(Ordering::Acquire) != generation {
                        return false;
                    }
                    let (courant, waiting) = {
                        let state = service.state.lock_or_recover();
                        (state.room.clone(), state.transcript_waiting)
                    };
                    if courant.as_deref() != Some(room.as_str()) || !waiting {
                        return false;
                    }
                    let lien = service
                        .v2_sessions
                        .lock_or_recover()
                        .link()
                        .cloned();
                    let Some(lien) = lien.filter(|lien| lien.id == session && lien.parent == room) else {
                        return false;
                    };
                    if service.core.est_membre(&lien.room).await.unwrap_or(false) {
                        service.finish_transcript_join(&room).await;
                        return false;
                    }
                    let consentement = {
                        let store = service.pending_consents.lock_or_recover();
                        store
                            .get(
                                &session,
                                &lien.room,
                                &room,
                                chrono::Utc::now().timestamp_millis(),
                            )
                            .is_some()
                    };
                    if !consentement {
                        return false;
                    }
                    if !service
                        .publish_transcript_request(&room, &session, &lien.room, generation)
                        .await
                    {
                        return false;
                    }
                }
                true
            }
            .await;
            service
                .transcript_join_retrying
                .lock_or_recover()
                .remove(&session);
            if !completed {
                return;
            }
            service
                .end_dead_transcript_link(&room, &session, generation)
                .await;
            service
                .change(|state| {
                    if state.transcript_waiting {
                        state.transcript_wait_retry = true;
                    }
                })
                .await;
        });
    }

    /// Publishes the `stale` end of a transcription session in the voice room
    /// and forgets it here. Returns whether it was still the current session.
    async fn end_stale_link(self: &Arc<Self>, room: &str, link: &crate::transcription::LinkedSession, now: i64) -> bool {
        let reason = crate::transcription::V2_END_REASON_STALE;
        if let Err(error) = self
            .core
            .envoyer_evenement(
                room,
                crate::transcription::V2_MARKER_EVENT_TYPE,
                crate::transcription::v2_end_payload(&link.id, Some(&link.room), reason, now),
            )
            .await
        {
            log::warn!("[Sion][transcribe] fin stale non publiée : {error}");
        }
        let marker = crate::transcription::V2Marker {
            action: crate::transcription::V2Action::End,
            id: link.id.clone(),
            room: Some(link.room.clone()),
            parent: Some(link.parent.clone()),
            ts: now,
            reason: Some(reason.into()),
        };
        let ended = {
            let mut v2 = self.v2_sessions.lock_or_recover();
            v2.link().is_some_and(|current| current.id == link.id)
                && v2.absorb(&marker, (now, format!("$local-v2-stale-{}", link.id)))
                    == crate::transcription::V2Change::Ended
        };
        if ended {
            self.on_v2_session_ended(&link.id, false).await;
        }
        ended
    }

    /// Schedule of the request to join used up without an invitation: when the
    /// session room has no member left (nobody to invite, nothing to
    /// transcribe), the link is dead. Its `stale` end is published in the voice
    /// room and absorbed locally without disarming; `update_transcription` then
    /// proposes a new session when the user is still armed.
    async fn end_dead_transcript_link(self: &Arc<Self>, room: &str, session: &str, generation: u64) {
        if self.generation.load(Ordering::Acquire) != generation {
            return;
        }
        let (courant, waiting, armed) = {
            let state = self.state.lock_or_recover();
            (
                state.room.clone(),
                state.transcript_waiting,
                state.transcription_armed,
            )
        };
        if courant.as_deref() != Some(room) || !waiting || !armed {
            return;
        }
        let link = self.v2_sessions.lock_or_recover()
            .link()
            .filter(|link| link.id == session && link.parent == room)
            .cloned();
        let Some(link) = link else {
            return;
        };
        let membre = self.core.est_membre(&link.room).await.unwrap_or(false);
        let autres = self
            .core
            .membres_a_expulser(&link.room)
            .await
            .map(|membres| membres.len())
            .unwrap_or(0);
        if !crate::transcription::dead_transcript_link(waiting, true, membre, autres) {
            return;
        }
        let now = chrono::Utc::now().timestamp_millis();
        if self.end_stale_link(room, &link, now).await {
            log::info!(
                "[Sion][transcribe] lien v2 mort terminé (stale) : session {}",
                link.id
            );
            if let Err(error) = self.update_transcription().await {
                log::warn!("[Sion][transcribe] recalcul après lien mort : {error}");
            }
        }
    }

    /// Real joining: the consent is consumed, the joining time is kept and the
    /// engine is computed again (the membership gate opens).
    async fn finish_transcript_join(self: &Arc<Self>, room: &str) {
        let now = chrono::Utc::now().timestamp_millis();
        self.change(|state| {
            if state.room.as_deref() == Some(room) {
                state.transcript_waiting = false;
                state.transcript_wait_retry = false;
                // Consent already given: the joining allows the microphone.
                state.transcription_armed = true;
                if state.transcript_joined_at.is_none() {
                    state.transcript_joined_at = Some(now);
                }
            }
        })
        .await;
        if let Err(error) = self.update_transcription().await {
            log::warn!("[Sion][transcribe] recalcul après jonction : {error}");
        }
    }


    /// Joins a validated invitation then applies the checks that follow the
    /// joining: any failure leaves and forgets the room; a success sets the
    /// `dont_notify` push rule and opens the engine.
    async fn accept_transcript_invitation(
        self: &Arc<Self>,
        invitation: &sion_matrix::InvitationTranscription,
        session: &str,
        voice_room: &str,
        now: i64,
    ) {
        if let Err(error) = self.core.rejoindre(&invitation.salon).await {
            log::warn!("[Sion][transcribe] join {} échoué : {error}", invitation.salon);
            return;
        }
        // The state after the joining may arrive with the synchronisation: it
        // is read again for a few moments; a value that stays unknown is a
        // failure.
        let mut etat = None;
        for _ in 0..20 {
            match self.core.etat_transcription(&invitation.salon).await {
                Ok(valeur) if valeur.parent.is_some() && valeur.visibilite.is_some() => {
                    etat = Some(valeur);
                    break;
                }
                Ok(valeur) => etat = Some(valeur),
                Err(error) => log::warn!("[Sion][transcribe] état post-join illisible : {error}"),
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let Some(etat) = etat else {
            let _ = self.core.oublier_salon(&invitation.salon).await;
            return;
        };
        let post = crate::transcription::post_join_decision(&crate::transcription::PostJoinFacts {
            parent: etat.parent.as_deref(),
            session: etat.session.as_deref(),
            expected_parent: voice_room,
            expected_session: session,
            history_visibility: etat.visibilite.as_deref(),
            join_rule: etat.regle_acces.as_deref(),
            encrypted: etat.chiffre,
        });
        match post {
            crate::transcription::PostJoinDecision::Keep => {
                if let Err(error) = self
                    .core
                    .definir_regle_push(
                        "global",
                        "room",
                        &invitation.salon,
                        serde_json::json!({ "actions": ["dont_notify"] }),
                    )
                    .await
                {
                    log::warn!("[Sion][transcribe] règle push du salon rejoint non posée : {error}");
                }
                self.pending_consents
                    .lock_or_recover()
                    .forget(session, &invitation.salon);
                self.persist_consents().await;
                self.change(|state| {
                    if state.room.as_deref() == Some(voice_room) {
                        state.transcript_waiting = false;
                        state.transcript_wait_retry = false;
                        // The local consent was an agreement: the joining opens
                        // the microphone.
                        state.transcription_armed = true;
                        state.transcript_joined_at = Some(now);
                    }
                })
                .await;
                log::info!(
                    "[Sion][transcribe] invitation acceptée : session {session} -> {}",
                    invitation.salon
                );
                if let Err(error) = self.update_transcription().await {
                    log::warn!("[Sion][transcribe] recalcul après auto-acceptation : {error}");
                }
            }
            crate::transcription::PostJoinDecision::LeaveAndForget(motif) => {
                log::warn!(
                    "[Sion][transcribe] vérification post-join échouée ({}), salon {} quitté",
                    motif.label(),
                    invitation.salon
                );
                let _ = self.core.oublier_salon(&invitation.salon).await;
                self.pending_consents
                    .lock_or_recover()
                    .forget(session, &invitation.salon);
                self.persist_consents().await;
            }
        }
    }


    /// Evaluates the waiting transcription invitations again: entry into the
    /// call, adoption of a link, synchronisation of the rooms. Returns early
    /// when the voice state is missing; a refused invitation is left and
    /// forgotten.
    async fn reevaluate_transcript_invites(self: &Arc<Self>) -> Result<()> {
        let _passe = self.transcript_invites.lock().await;
        self.load_consents().await;
        let (voice_room, connected) = {
            let state = self.state.lock_or_recover();
            (state.room.clone(), state.connected)
        };
        let Some(voice_room) = voice_room.filter(|_| connected) else {
            return Ok(());
        };
        let invitations = self.core.invitations_transcription().await?;
        let now = chrono::Utc::now().timestamp_millis();
        for invitation in invitations {
            let creation = &invitation.creation;
            let custom = creation.get(crate::transcription::TRANSCRIPT_ROOM_TYPE);
            let session = custom
                .and_then(|value| value.get("session"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let (link, ended) = {
                let v2 = self.v2_sessions.lock_or_recover();
                (v2.link().cloned(), v2.is_ended(&session))
            };
            let consentement = {
                let store = self.pending_consents.lock_or_recover();
                store.get(&session, &invitation.salon, &voice_room, now).cloned()
            };
            let invitant = invitation.invitant.clone();
            let inviter_joined_voice = match invitant.as_deref() {
                Some(id) => self.core.adhesion_dans(&voice_room, id).await.ok().flatten().as_deref() == Some("join"),
                None => false,
            };
            let inviter_in_call = match invitant.as_deref() {
                Some(id) => self.transcript_user_in_call(&voice_room, id).await,
                None => false,
            };
            let facts = crate::transcription::InviteFacts {
                room_type: creation.get("type").and_then(Value::as_str),
                custom_v: custom.and_then(|value| value.get("v")).and_then(Value::as_i64),
                custom_parent: custom.and_then(|value| value.get("parent")).and_then(Value::as_str),
                custom_session: custom.and_then(|value| value.get("session")).and_then(Value::as_str),
                encryption: invitation.chiffrement.as_deref(),
                join_rule: invitation.regle_acces.as_deref(),
                inviter: invitant.as_deref(),
                inviter_joined_voice,
                inviter_in_call,
            };
            let local = crate::transcription::LocalInviteState {
                now,
                voice_room: Some(&voice_room),
                linked_session: link.as_ref(),
                session_ended: ended,
                consent: consentement.as_ref(),
            };
            match crate::transcription::auto_accept_decision(&facts, &local) {
                crate::transcription::AutoAcceptDecision::Wait => {}
                crate::transcription::AutoAcceptDecision::Decline(motif) => {
                    log::info!("[Sion][transcribe] invitation {} refusée : {}", invitation.salon, motif.label());
                    let _ = self.core.oublier_salon(&invitation.salon).await;
                }
                crate::transcription::AutoAcceptDecision::Accept => {
                    self.accept_transcript_invitation(&invitation, &session, &voice_room, now)
                        .await;
                }
            }
        }
        Ok(())
    }


    /// Handles the requests to join still recent in the history of the voice
    /// room (a member who comes online later answers).
    async fn respond_to_recent_requests(self: &Arc<Self>, voice_room: &str) {
        let now = chrono::Utc::now().timestamp_millis();
        let events = match self
            .core
            .historique_filtre(
                voice_room,
                &[crate::transcription::JOIN_REQUEST_EVENT_TYPE.to_owned()],
            )
            .await
        {
            Ok(events) => events,
            Err(error) => {
                log::warn!("[Sion][transcribe] historique des demandes illisible : {error}");
                return;
            }
        };
        for event in events.into_iter().filter(|event| {
            now.saturating_sub(event.ts) <= crate::transcription::JOIN_REQUEST_FRESHNESS_MS
        }) {
            let generation = self.generation.load(Ordering::Acquire);
            if let Err(error) = self.transcript_join_offer(event, generation).await {
                log::warn!("[Sion][transcribe] réponse à une demande ancienne : {error}");
            }
        }
    }

    /// True when this user takes part in the call of the voice room: the
    /// LiveKit identities are authoritative when the session is connected;
    /// otherwise the `m.call.member` declarations are used.
    async fn transcript_user_in_call(&self, voice_room: &str, user: &str) -> bool {
        let (connected, participants) = {
            let state = self.state.lock_or_recover();
            (state.connected, state.participants.clone())
        };
        if connected && !participants.is_empty() {
            return participants.iter().any(|identity| {
                crate::call_witness::identite_decomposee(identity)
                    .is_some_and(|(id, _)| id == user)
            });
        }
        match self.core.declarations_appel(voice_room).await {
            Ok(liste) => liste
                .iter()
                .any(|declaration| declaration.user_id == user && !declaration.depart_differe),
            Err(_) => false,
        }
    }

    /// Request to join received (`com.sion.transcript.request`): as a member of
    /// the session room present in the call, invite the sender when they are a
    /// current participant and not a member yet.
    async fn transcript_join_offer(self: &Arc<Self>, event: sion_matrix::EvenementSion, generation: u64) -> Result<()> {
        let Some(demande) = crate::transcription::parse_join_request(&event) else {
            return Ok(());
        };
        let courant = self.state.lock_or_recover().room.clone();
        if courant.as_deref() != Some(event.salon.as_str()) {
            return Ok(());
        }
        let lien = self.v2_sessions.lock_or_recover().link().cloned();
        let Some(lien) = lien.filter(|lien| {
            lien.id == demande.id && lien.room == demande.room && lien.parent == event.salon
        }) else {
            return Ok(());
        };
        // An ended session receives no invitation any more.
        if self.v2_sessions.lock_or_recover().is_ended(&lien.id) {
            return Ok(());
        }
        if !self.core.est_membre(&lien.room).await.unwrap_or(false) {
            return Ok(());
        }
        let moi = self
            .core
            .client()
            .await
            .and_then(|client| client.user_id().map(ToString::to_string));
        let participant = self
            .transcript_user_in_call(&event.salon, &event.sender)
            .await;
        let adhesion = self
            .core
            .adhesion_dans(&lien.room, &event.sender)
            .await
            .ok()
            .flatten();
        let deja_tente = self.responder.lock_or_recover()
            .contains(&demande.id, &event.sender);
        if !crate::transcription::should_invite_requester(
            true,
            true,
            moi.as_deref() == Some(event.sender.as_str()),
            participant,
            adhesion.as_deref(),
            deja_tente,
        ) {
            return Ok(());
        }
        if !self.responder.lock_or_recover()
            .begin(&demande.id, &event.sender)
        {
            return Ok(());
        }
        let service = self.clone();
        let session = demande.id.clone();
        let cible = event.sender.clone();
        let salon_session = lien.room.clone();
        self.runtime.spawn(async move {
            // Small random delay: avoids N parallel invitations when several
            // members answer the same request.
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duree| duree.subsec_nanos())
                .unwrap_or(0);
            tokio::time::sleep(Duration::from_millis(u64::from(nanos % 1_500))).await;
            if service.generation.load(Ordering::Acquire) != generation {
                return;
            }
            // Someone may have sent the invitation during the delay: the
            // membership state settles it before a second one is sent.
            let adhesion = service
                .core
                .adhesion_dans(&salon_session, &cible)
                .await
                .ok()
                .flatten();
            if matches!(adhesion.as_deref(), Some("join") | Some("invite")) {
                log::info!("[Sion][transcribe] {cible} déjà membre/invité, invitation sautée");
                return;
            }
            match service.core.inviter_si_absent(&salon_session, &cible).await {
                Ok(true) => log::info!("[Sion][transcribe] {cible} invité au salon de session"),
                Ok(false) => log::info!("[Sion][transcribe] {cible} déjà présent, invitation idempotente"),
                Err(error) => {
                    log::warn!("[Sion][transcribe] invitation de {cible} refusée : {error}");
                    service.responder.lock_or_recover().forget(&session, &cible);
                }
            }
        });
        Ok(())
    }


    /// Publishes `com.sion.transcript.request` when the link and the room are
    /// still those of the click. Returns true when the event left.
    async fn publish_transcript_request(
        &self,
        room: &str,
        session: &str,
        session_room: &str,
        generation: u64,
    ) -> bool {
        if self.generation.load(Ordering::Acquire) != generation {
            return false;
        }
        let courant = self.state.lock_or_recover().room.clone();
        let lien = self.v2_sessions.lock_or_recover().link().cloned();
        if courant.as_deref() != Some(room)
            || !lien.is_some_and(|lien| {
                lien.id == session && lien.room == session_room && lien.parent == room
            })
        {
            return false;
        }
        let now = chrono::Utc::now().timestamp_millis();
        let payload = crate::transcription::join_request_payload(session, session_room, now);
        match self
            .core
            .envoyer_evenement(room, crate::transcription::JOIN_REQUEST_EVENT_TYPE, payload)
            .await
        {
            Ok(_) => {
                log::info!("[Sion][transcribe] demande de join publiée ({session})");
                true
            }
            Err(error) => {
                log::warn!("[Sion][transcribe] demande de join non publiée : {error}");
                false
            }
        }
    }

    /// Loads the persisted consents of the profile once.
    async fn load_consents(&self) {
        if self.consents_loaded.swap(true, Ordering::AcqRel) {
            return;
        }
        let Ok(texte) = tokio::fs::read_to_string(self.directory.join("transcript-consent.json")).await else {
            return;
        };
        let Ok(entrees) = serde_json::from_str::<Vec<crate::transcription::PendingConsent>>(&texte) else {
            return;
        };
        let now = chrono::Utc::now().timestamp_millis();
        let mut store = self.pending_consents.lock_or_recover();
        for entree in entrees {
            if entree.valid(now) {
                store.remember(entree);
            }
        }
    }

    /// Writes the valid consents to the profile folder: an invitation received
    /// after a restart must still be accepted.
    async fn persist_consents(&self) {
        let entrees = {
            let mut store = self.pending_consents.lock_or_recover();
            store.prune(chrono::Utc::now().timestamp_millis());
            store.entries().to_vec()
        };
        let Ok(texte) = serde_json::to_string(&entrees) else {
            return;
        };
        if let Err(error) = tokio::fs::write(self.directory.join("transcript-consent.json"), texte).await {
            log::warn!("[Sion][transcribe] consentement non persisté : {error}");
        }
    }


    /// "End for everyone": publishes `end` for the exact session of the
    /// captured room, then takes the common path for the ACK. Nothing is ended
    /// locally as long as the sending did not succeed; a refusal is reported as
    /// a visible error and the gesture can be retried.
    async fn end_transcript_session(self: &Arc<Self>, room: String, session: String) -> Result<()> {
        let current_room = self.state.lock_or_recover().room.clone();
        let current = self.transcript_sessions.lock_or_recover()
            .current()
            .cloned();
        let now = chrono::Utc::now().timestamp_millis();
        let link = self.v2_sessions.lock_or_recover().link().cloned();
        if let Some(link) = link.as_ref() {
            // The marker of the session room can only be sent by a member;
            // otherwise "unknown room" would make the end fail.
            let membre = self.core.est_membre(&link.room).await.unwrap_or(false);
            let Some(requetes) = crate::transcription::end_v2_requests(
                &room,
                current_room.as_deref(),
                &session,
                Some(link),
                membre,
                now,
            ) else {
                anyhow::bail!(t("gpui.ui.the_transcription_session_is_no_longer_active"));
            };
            // Marker of the voice room: authoritative, its failure is visible.
            let mut requetes = requetes.into_iter();
            let Some((salon, event_type, payload)) = requetes.next() else {
                anyhow::bail!(t("gpui.ui.the_transcription_session_is_no_longer_active"));
            };
            self.core
                .envoyer_evenement(&salon, event_type, payload)
                .await?;
            // Session room: best effort, never blocks the end.
            for (salon, event_type, payload) in requetes {
                if let Err(error) = self
                    .core
                    .envoyer_evenement(&salon, event_type, payload)
                    .await
                {
                    log::warn!(
                        "[Sion][transcribe] fin dans le salon de session non publiée : {error}"
                    );
                }
            }
            let marker = crate::transcription::V2Marker {
                action: crate::transcription::V2Action::End,
                id: session.clone(),
                room: Some(link.room.clone()),
                parent: Some(link.parent.clone()),
                ts: now,
                reason: Some("call_ended".into()),
            };
            self.v2_sessions
                .lock_or_recover()
                .absorb(&marker, (now, format!("$local-v2-end-{session}")));
            log::info!("[Sion][transcribe] fin v2 publiée ({session})");
            self.on_v2_session_ended(&session, true).await;
            self.update_transcription().await?;
            self.emit(VoiceEvent::TranscriptSessionEnded {
                room,
                session,
                ts: now,
            })
            .await;
            return Ok(());
        }
        // Checked again by the engine, not only by the UI: a session lost,
        // ended, replaced or from another room sends nothing.
        let Some((room, event_type, payload)) = crate::transcription::end_session_request(
            &room,
            current_room.as_deref(),
            &session,
            current.as_ref(),
            now,
        ) else {
            anyhow::bail!(t("gpui.ui.the_transcription_session_is_no_longer_active"));
        };
        self.core
            .envoyer_evenement(&room, event_type, payload.clone())
            .await?;
        log::info!("[Sion][transcribe] fin de session publiée ({session})");
        // Authenticated ACK: same path as the echo. `Sessions::absorb` keeps
        // the ended id, so the Matrix echo that follows will be `Ignored` and
        // will replay neither the stop nor a publication.
        self.apply_transcript_session(sion_matrix::EvenementSion {
            salon: room.clone(),
            event_id: format!("$local-transcript-end-{session}"),
            type_: event_type.to_owned(),
            sender: String::new(),
            ts: now,
            content: payload,
        })
        .await?;
        self.emit(VoiceEvent::TranscriptSessionEnded {
            room,
            session,
            ts: now,
        })
        .await;
        Ok(())
    }

    /// `set_enabled(false)` keeps the subscription but cuts the sending by the
    /// SFU and the decoding; the share stays listed. Turning it back on asks
    /// for a key frame.
    async fn set_video_visible(&self, key: String, visible: bool) {
        {
            let mut masquees = self.hidden_videos.lock_or_recover();
            if visible {
                masquees.remove(&key);
            } else {
                masquees.insert(key.clone());
            }
        }
        let mut found = false;
        if let Some(session) = self.session.lock().await.as_ref() {
            for participant in session.room.remote_participants().values() {
                let identity = participant.identity().to_string();
                for publication in participant.track_publications().values() {
                    if publication.kind() == TrackKind::Video
                        && video_key(&identity, publication.source()) == key
                    {
                        found = true;
                        // The hiding by the user only touches the video already
                        // subscribed and really present; the audio and a track
                        // that is only suspended by the budget stay intact.
                        if publication.is_subscribed() && publication.track().is_some() {
                            publication.set_enabled(visible);
                        }
                    }
                }
            }
        }
        log::info!(
            "[Sion][voix] vidéo {key} : {} (piste trouvée : {found})",
            if visible { "affichée" } else { "masquée, plus reçue" }
        );
    }

    async fn apply_controls(&self) {
        let controls = *self.controls.lock_or_recover();
        if let Some(session) = self.session.lock().await.as_ref() {
            for participant in session.room.remote_participants().values() {
                for publication in participant.track_publications().values() {
                    if publication.kind() == TrackKind::Audio {
                        publication.set_subscribed(abonner_audio_apres_afk(controls.deafened));
                    }
                }
            }
            if controls.capture_muted() {
                session.microphone.mute();
            } else {
                session.microphone.unmute();
            }
        }
        // A key release closes the APM capture gate synchronously in dispatch;
        // this slower Matrix update cannot reopen it when it finishes late.
        self.core
            .etat_voix(controls.capture_muted(), controls.deafened)
            .await;
        self.refresh_capture_gate();
    }

    async fn join(self: &Arc<Self>, room_id: String, generation: u64) -> Result<()> {
        let _transition = self.transition.lock().await;
        self.leave_inner().await;
        let cancelled = self.cancel_join.notified();
        tokio::pin!(cancelled);
        cancelled.as_mut().enable();
        if generation != self.generation.load(Ordering::Acquire) {
            return Ok(());
        }
        self.change(|state| state.connecting = true).await;
        let result = tokio::select! {
            result = self.connect(room_id, generation) => result,
            _ = &mut cancelled => Ok(()),
        };
        if result.is_err() || generation != self.generation.load(Ordering::Acquire) {
            self.leave_inner().await;
        }
        result
    }

    async fn connect(self: &Arc<Self>, room_id: String, generation: u64) -> Result<()> {
        // Never two PlatformAudio ADMs alive: the closing of the previous
        // session is detached by `leave_inner`, it is awaited here before the
        // new audio is prepared (resumption or quick second click).
        let fermeture = self.pending_close.lock().await.take();
        if let Some(fermeture) = fermeture
            && tokio::time::timeout(Duration::from_secs(35), fermeture)
                .await
                .is_err()
            {
                log::warn!(
                    "[Sion][vocal] connexion : fermeture précédente toujours en cours après 35 s, poursuite"
                );
            }
        // Create the platform ADM and choose the devices before joining, but
        // WITHOUT starting the capture: WebRTC initialises the voice engine at
        // the first PeerConnection (`ConnectionContext::AddRefMediaEngine` ->
        // `adm_helpers::Init` -> `SetRecordingDevice(0)`), and the PulseAudio
        // ADM refuses this change when `_recIsInitialized` is already true
        // (`audio_device_pulse_linux.cc`: `SetRecordingDevice` returns -1).
        // Starting the microphone here would produce "Unable to set recording
        // device" and leave the selection on the default device.
        let preferences = self.preferences.lock_or_recover().clone();
        configure_processing(&preferences);
        let audio_preferences = preferences.clone();
        let audio =
            tokio::task::spawn_blocking(move || prepare_audio(&audio_preferences)).await??;
        let mut key_events = self.core.cles_voix();
        let connection = self.core.rejoindre_voix(&room_id).await.map_err(|error| {
            log::warn!(
                "[Sion][vocal] connexion à {room_id} : jeton ou appartenance refusés ({error})"
            );
            anyhow::Error::new(EchecConnexion {
                message: crate::i18n::args(
                    "gpui.voiceConnectFailed",
                    &[("reason", t("gpui.voiceConnectRejected").to_owned())],
                ),
                definitif: echec_definitif(&error.to_string()),
            })
        })?;
        for key in self.core.cles_voix_connues().await {
            self.import_key(&key, None);
        }
        let mut options = RoomOptions::default();
        options.dynacast = true;
        if connection.chiffre {
            options.encryption = Some(E2eeOptions {
                encryption_type: EncryptionType::Gcm,
                key_provider: self.keys.clone(),
            });
        }
        // The SDK makes three attempts of about 15 s each; a cut at 40 s would
        // kill the third one. 90 s let them succeed or fail cleanly.
        let (room, mut events) = match tokio::time::timeout(
            Duration::from_secs(90),
            Room::connect(&connection.url, &connection.jeton, options),
        )
        .await
        {
            Ok(Ok(connexion)) => connexion,
            Ok(Err(error)) => {
                log::warn!("[Sion][vocal] connexion LiveKit à {room_id} échouée : {error}");
                return Err(anyhow::Error::new(EchecConnexion {
                    message: crate::i18n::args(
                        "gpui.voiceConnectFailed",
                        &[("reason", t("gpui.voiceConnectSdk").to_owned())],
                    ),
                    definitif: echec_definitif(&error.to_string()),
                }));
            }
            Err(_) => {
                log::warn!(
                    "[Sion][vocal] connexion LiveKit à {room_id} : délai de 90 s dépassé (essais du SDK épuisés)"
                );
                return Err(anyhow::Error::new(EchecConnexion {
                    message: crate::i18n::args(
                        "gpui.voiceConnectFailed",
                        &[("reason", t("gpui.voiceConnectTimeout").to_owned())],
                    ),
                    definitif: false,
                }));
            }
        };
        let room = Arc::new(room);
        // The PeerConnection exists: the voice engine took the ADM over and set
        // the default device again. The choice of the user is applied again
        // then the capture starts, right before the track is published.
        let activate_preferences = preferences.clone();
        let (audio, audio_selection, devices) = tokio::task::spawn_blocking(move || {
            activate_audio(audio, &activate_preferences).map(|(audio, selection)| {
                let devices = audio_device_list(&audio);
                (audio, selection, devices)
            })
        })
        .await??;
        // The interface saves the name of the device used, or its new
        // identifier when it was found by its name.
        self.emit(VoiceEvent::Devices(devices)).await;
        let microphone = LocalAudioTrack::create_audio_track("microphone", audio.rtc_source());
        let desired = self.state.lock_or_recover().clone();
        if desired.muted || desired.deafened {
            microphone.mute();
        }
        room.local_participant()
            .publish_track(
                LocalTrack::Audio(microphone.clone()),
                mic_publish_options(settings::audio_bitrate(&preferences.audio_quality)),
            )
            .await?;
        let identity = room.local_participant().identity().to_string();
        *self.own_identity.lock_or_recover() = Some(identity.clone());
        for key in self.core.cles_voix_connues().await {
            self.import_key(&key, Some(&room));
        }
        let service = self.clone();
        let key_room = room.clone();
        let key_task = self.runtime.spawn(async move {
            loop {
                match key_events.recv().await {
                    Ok(key) => service.import_key(&key, Some(&key_room)),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        for key in service.core.cles_voix_connues().await {
                            service.import_key(&key, Some(&key_room));
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        let service = self.clone();
        let repair_room = room_id.clone();
        let repair_identity = connection.identite.clone();
        let repair_livekit = room.clone();
        let mut synchronisations = self.core.synchronisations_voix();
        let repair_task = self.runtime.spawn(async move {
            let Some((user_id, device_id)) = crate::call_witness::identite_decomposee(&repair_identity) else {
                return;
            };
            let mut deja = None;
            let mut deja_retractations = HashMap::new();
            loop {
                if generation != service.generation.load(Ordering::Acquire) {
                    break;
                }
                service
                    .reparer_temoin(&repair_room, &user_id, &device_id, &mut deja)
                    .await;
                // The wrong witnesses (person present in LiveKit) are retracted
                // here: the voice synchronisation wakes the loop, and a 30 s
                // heartbeat covers a missed retraction.
                service
                    .retracter_temoins(
                        &repair_room,
                        &repair_identity,
                        &repair_livekit,
                        &mut deja_retractations,
                    )
                    .await;
                match tokio::time::timeout(
                    std::time::Duration::from_secs(30),
                    synchronisations.recv(),
                )
                .await
                {
                    Ok(Ok(())) | Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {}
                    Ok(Err(_)) => break,
                    Err(_) => {}
                }
            }
        });
        let service = self.clone();
        let event_room = room.clone();
        let local_identity = identity.clone();
        let event_task = self.runtime.spawn(async move {
            // New call: no memory of the recoveries of a past session.
            service
                .video_watchdog
                .lock_or_recover()
                .clear();
            let mut videos = VideoTasks::default();
            let mut participants = HashSet::new();
            // View preference stated by the UI: coalesced wake-up, a single
            // reconciliation per burst, never from the GPUI thread.
            let mut video_wake = service.video_wake.subscribe();
            // Poll of the watchdog every 2 s, without catching up with the
            // missed ticks.
            let mut video_watchdog_tick = tokio::time::interval(Duration::from_secs(2));
            video_watchdog_tick
                .set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            // Report of the sent videos: the first round sets the reference.
            let mut video_stats_tick = tokio::time::interval(Duration::from_secs(30));
            video_stats_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                let event = tokio::select! {
                    event = events.recv() => match event {
                        Some(event) => event,
                        None => break,
                    },
                    changed = video_wake.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        service.reconcile_videos(&event_room, &mut videos).await;
                        continue;
                    }
                    _ = video_watchdog_tick.tick() => {
                        service
                            .check_video_stalls(&event_room, &mut videos)
                            .await;
                        continue;
                    }
                    _ = video_stats_tick.tick() => {
                        service.log_video_send_stats(&event_room);
                        continue;
                    }
                };
                if generation != service.generation.load(Ordering::Acquire) {
                    break;
                }
                match event {
                    RoomEvent::Connected {
                        participants_with_tracks,
                    } => {
                        for (participant, publications) in participants_with_tracks {
                            participants.insert(participant.identity().to_string());
                            for publication in publications {
                                if publication.source() == TrackSource::Microphone
                                    && let Some(RemoteTrack::Audio(track)) = publication.track() {
                                        service.apply_participant_gain(
                                            &participant.identity().to_string(),
                                            &track,
                                        );
                                    }
                                if publication.source() == TrackSource::ScreenshareAudio
                                    && let Some(RemoteTrack::Audio(track)) = publication.track() {
                                        service.apply_share_gain(
                                            &participant.identity().to_string(),
                                            &track,
                                        );
                                    }
                                if publication.kind() == TrackKind::Video {
                                    service.announce_video(&participant, &publication);
                                }
                            }
                        }
                        service
                            .change(|state| {
                                state.connected = true;
                                state.participants = participants.iter().cloned().collect()
                            })
                            .await;
                        service.reconcile_videos(&event_room, &mut videos).await;
                        // Entry into the call: the transcription invitations
                        // received before the connection can now be evaluated,
                        // and the recent requests to join can be served.
                        // Outside the LiveKit pump: the joining and the
                        // synchronisation must not delay it.
                        let eval = service.clone();
                        let runtime = eval.runtime.clone();
                        let _ = runtime.spawn(async move {
                            let salon = eval
                                .state
                                .lock_or_recover()
                                .room
                                .clone();
                            let _ = eval.reevaluate_transcript_invites().await;
                            if let Some(salon) = salon {
                                eval.respond_to_recent_requests(&salon).await;
                            }
                        });
                    }
                    RoomEvent::ParticipantConnected(participant) => {
                        let identite = participant.identity().to_string();
                        if participants.insert(identite.clone())
                            && service
                                .state
                                .lock_or_recover()
                                .room
                                .is_some()
                        {
                            // A return within the grace window of a departure
                            // cancels both cues; a double return right after a
                            // flicker stays silent too. Both decisions are
                            // logged by `AntiRebond`.
                            if service
                                .anti_rebond
                                .lock_or_recover()
                                .on_joined(&identite, Instant::now())
                            {
                                service.play_cue_detail(
                                    crate::cues::Cue::Join,
                                    Some(&format!("pair={identite}")),
                                );
                            }
                        }
                        // LiveKit sees them again: the local fallback witness is
                        // no longer needed. The same identity (user + device)
                        // back during the grace period also cancels the deferred
                        // publication of the witness; another device of the same
                        // user does not touch it.
                        service.annuler_attente_temoin(participant.identity().as_str());
                        // Their previous disconnection no longer counts in the
                        // signature of a local cut.
                        service.oublier_deconnexion_pair(participant.identity().as_str());
                        // New peer while the user is deafened: they must learn
                        // the AFK state without waiting for the heartbeat.
                        if service
                            .controls
                            .lock_or_recover()
                            .deafened
                        {
                            service.publish_afk(false).await;
                        }
                        if let Some((user_id, device_id)) =
                            crate::call_witness::identite_decomposee(&participant.identity().to_string())
                        {
                            let salon = service
                                .state
                                .lock_or_recover()
                                .room
                                .clone();
                            if let Some(salon) = salon {
                                service
                                    .emit(VoiceEvent::TemoinOublie {
                                        salon,
                                        user_id,
                                        device_id,
                                    })
                                    .await;
                            }
                        }
                        service
                            .change(|state| {
                                state.participants = participants.iter().cloned().collect();
                            })
                            .await;
                    }
                    RoomEvent::ParticipantDisconnected(participant) => {
                        let id = participant.identity().to_string();
                        let raison = participant.disconnect_reason();
                        // Accidental cut (neither a clean departure nor a
                        // kick): their Matrix declaration will stay valid for
                        // an hour, a witness neutralises it.
                        let raison_temoin = match raison {
                            livekit::prelude::DisconnectReason::ConnectionTimeout => Some("timeout"),
                            livekit::prelude::DisconnectReason::SignalClose => Some("signal_close"),
                            livekit::prelude::DisconnectReason::MediaFailure => Some("media_failure"),
                            _ => None,
                        };
                        if participants.remove(&id) {
                            let cue = match raison {
                                livekit::prelude::DisconnectReason::ParticipantRemoved => {
                                    crate::cues::Cue::MemberKicked
                                }
                                livekit::prelude::DisconnectReason::ConnectionTimeout
                                | livekit::prelude::DisconnectReason::SignalClose
                                | livekit::prelude::DisconnectReason::MediaFailure => {
                                    crate::cues::Cue::Timeout
                                }
                                _ => crate::cues::Cue::Leave,
                            };
                            let detail = format!("pair={id} raison={raison:?}");
                            if matches!(cue, crate::cues::Cue::MemberKicked) {
                                // Kick: announced at once.
                                if !service.recently_kicked(&id) {
                                    service.play_cue_detail(cue, Some(&detail));
                                }
                            } else {
                                // Order: deduplication, then wait, then
                                // departure mark — before the removal for a
                                // kick, so that it applies too.
                                let jeton = service
                                    .anti_rebond
                                    .lock_or_recover()
                                    .on_left(&id, Instant::now());
                                match jeton {
                                    None => {
                                        log::info!("[Sion][cue] départ {id} en double ignoré")
                                    }
                                    Some(jeton) if service.recently_kicked(&id) => {
                                        // The kick cue already played: the wait
                                        // is removed without a sound.
                                        service
                                            .anti_rebond
                                            .lock_or_recover()
                                            .fire(&id, jeton);
                                    }
                                    Some(jeton) => {
                                        log::info!(
                                            "[Sion][cue] départ {id} différé de {} ms (raison={raison:?})",
                                            crate::cues::LEAVE_GRACE_MS
                                        );
                                        let epoque = service.cues.automatic_epoch();
                                        let runtime = service.runtime.clone();
                                        let service = service.clone();
                                        let id = id.clone();
                                        // Detached task: the token and the
                                        // epoch alone decide whether the sound
                                        // plays.
                                        drop(runtime.spawn(async move {
                                            tokio::time::sleep(crate::cues::LEAVE_GRACE).await;
                                            let toujours_en_attente = service
                                                .anti_rebond
                                                .lock_or_recover()
                                                .fire(&id, jeton);
                                            if toujours_en_attente
                                                && service.cues.automatic_epoch() == epoque
                                            {
                                                service.play_cue_detail(cue, Some(&detail));
                                            } else {
                                                log::debug!(
                                                    "[Sion][cue] départ {id} abandonné (retour du pair ou changement de session)"
                                                );
                                            }
                                        }));
                                    }
                                }
                            }
                        }
                        if let Some(raison) = raison_temoin
                            && id != local_identity {
                                // Two peers who "leave" less than 3 s apart:
                                // this client's link to the SFU broke, not
                                // theirs. No witness allowed.
                                let pairs_partis_ensemble = service.noter_deconnexion_pair(&id);
                                if pairs_partis_ensemble {
                                    service.annuler_toutes_attentes_temoin(
                                        "plusieurs pairs partis ensemble (coupure locale probable)",
                                    );
                                } else {
                                    // Recorded before any network reading: an
                                    // immediate reconnection of the same identity
                                    // must cancel the deferred publication.
                                    let jeton = service.ouvrir_attente_temoin(&id);
                                    // Never from the GPUI context: this task
                                    // runs in the Tokio runtime of the service.
                                    let connectes: Vec<String> = participants.iter().cloned().collect();
                                    let runtime = service.runtime.clone();
                                    let service = service.clone();
                                    let identite = id.clone();
                                    let mon_identite = local_identity.clone();
                                    let left_ts = service.core.maintenant_serveur();
                                    let debut_coupure = Instant::now();
                                    let room = event_room.clone();
                                    runtime.spawn(async move {
                                        service
                                            .observer_deconnexion(
                                                &identite,
                                                raison,
                                                &connectes,
                                                &mon_identite,
                                                left_ts,
                                                generation,
                                                jeton,
                                                room,
                                                debut_coupure,
                                                pairs_partis_ensemble,
                                            )
                                            .await;
                                    });
                                }
                            }
                        let camera_key = format!("camera:{id}");
                        service.forget_camera_track(&camera_key);
                        for key in [id.clone(), camera_key] {
                            service.take_suspended_unsubscribe(&key);
                            service.forget_video_sid(&key);
                            service.video_remove(&key);
                            videos.remove(&key);
                            service.frames.remove(&key);
                            service.emit(VoiceEvent::RemoveVideo(key)).await;
                        }
                        service.reconcile_videos(&event_room, &mut videos).await;
                        service
                            .change(|state| {
                                state.participants = participants.iter().cloned().collect();
                                state.afk.retain(|peer| peer != &id);
                            })
                            .await;
                        service
                            .change(|state| state.armed_peers.retain(|peer| peer != &id))
                            .await;
                        let _ = service.update_transcription().await;
                    }
                    RoomEvent::ParticipantActive(_) => {
                        let armed = service
                            .state
                            .lock_or_recover()
                            .transcription_armed;
                        if armed {
                            let _ = service
                                .publish("sion-transcribe-arm", json!({ "armed": true }))
                                .await;
                        }
                    }
                    RoomEvent::ActiveSpeakersChanged { speakers } => {
                        service
                            .change(|state| {
                                state.speakers = speakers
                                    .iter()
                                    .map(|speaker| speaker.identity().to_string())
                                    .filter(|speaker| speaker != &local_identity)
                                    .collect()
                            })
                            .await
                    }
                    RoomEvent::TrackPublished {
                        publication,
                        participant,
                    } => {
                        // The catalogue follows the publication, not the first
                        // picture: a stream published but never subscribed yet
                        // is already listed and clickable, so it can be
                        // admitted.
                        if publication.kind() == TrackKind::Video {
                            service.announce_video(&participant, &publication);
                            service.reconcile_videos(&event_room, &mut videos).await;
                        }
                    }
                    RoomEvent::TrackSubscribed {
                        track,
                        publication,
                        participant,
                    } => {
                        if let RemoteTrack::Audio(track) = &track {
                            match publication.source() {
                                TrackSource::Microphone => service.apply_participant_gain(
                                    &participant.identity().to_string(),
                                    track,
                                ),
                                TrackSource::ScreenshareAudio => service.apply_share_gain(
                                    &participant.identity().to_string(),
                                    track,
                                ),
                                _ => {}
                            }
                        }
                        if let RemoteTrack::Video(_) = track {
                            let key = video_key(
                                &participant.identity().to_string(),
                                publication.source(),
                            );
                            service.remember_video_sid(&key, &publication.sid().to_string());
                            let camera = publication.source() == TrackSource::Camera;
                            if camera {
                                // Same rule as at Connected: current SID,
                                // initial mute respected.
                                let sid = publication.sid().to_string();
                                let active = !publication.is_muted();
                                service.camera_track(&key, &sid, active);
                                Self::apply_camera_receive_quality(&publication);
                                if !active {
                                    service.video_remove(&key);
                                }
                            }
                            if !camera || !publication.is_muted() {
                                service.video_add(&key, camera);
                            }
                            // Hidden by the user before this (new)
                            // subscription: it stays hidden. `set_enabled` is
                            // only touched on a track really subscribed and
                            // present, never on the audio.
                            if service
                                .hidden_videos
                                .lock_or_recover()
                                .contains(&key)
                                && publication.is_subscribed()
                                && publication.track().is_some()
                            {
                                publication.set_enabled(false);
                            }
                            service.reconcile_videos(&event_room, &mut videos).await;
                        } else if service
                            .state
                            .lock_or_recover()
                            .deafened
                        {
                            // AFK: the sound is cut, the video above stays
                            // published and received.
                            publication.set_subscribed(abonner_audio_apres_afk(true));
                        }
                    }
                    RoomEvent::TrackUnsubscribed {
                        publication,
                        participant,
                        ..
                    } => {
                        if publication.kind() == TrackKind::Video {
                            let key = video_key(
                                &participant.identity().to_string(),
                                publication.source(),
                            );
                            // A key still listed AND admitted is protected:
                            // this is the unsubscription of THIS client's
                            // suspension, or that of a suspension already
                            // promoted that arrived late. `TrackUnpublished`
                            // handles the real end of an admitted stream. A key
                            // listed but not admitted without a mark is a real
                            // unsubscription: it leaves the catalogue so as not
                            // to leave a ghost.
                            let listed = service.video_listed(&key);
                            let admitted = service.video_frame_allowed(&key);
                            // A late unsubscription of a replaced track does
                            // not consume the mark and never removes the new
                            // pump/catalogue entry, for a camera as for a
                            // share.
                            let sid = publication.sid().to_string();
                            if !service.video_sid_is_current(&key, &sid) {
                                continue;
                            }
                            let ours = service.take_suspended_unsubscribe(&key);
                            if !(listed && admitted) && !ours {
                                if publication.source() == TrackSource::Camera {
                                    // Cleaning targeted by SID, then forgotten.
                                    let _ = service.camera_unsubscribed(&key, &sid);
                                    service.forget_camera_track(&key);
                                }
                                videos.remove(&key);
                                service.frames.remove(&key);
                                service.video_remove(&key);
                                service.forget_video_sid(&key);
                                service.emit(VoiceEvent::RemoveVideo(key)).await;
                                service.reconcile_videos(&event_room, &mut videos).await;
                            }
                        }
                    }
                    RoomEvent::TrackUnpublished {
                        publication,
                        participant,
                    } => {
                        // Real end: the owner removed their track. A camera and
                        // a share both leave the catalogue, which frees a place
                        // for a waiting stream.
                        if publication.kind() == TrackKind::Video {
                            let key = video_key(
                                &participant.identity().to_string(),
                                publication.source(),
                            );
                            let sid = publication.sid().to_string();
                            if !service.video_sid_is_current(&key, &sid) {
                                // Replaced publication: a late
                                // `TrackUnpublished` of the old SID does not
                                // remove the new track from the catalogue.
                                continue;
                            }
                            service.take_suspended_unsubscribe(&key);
                            if publication.source() == TrackSource::Camera {
                                let _ = service.camera_unsubscribed(&key, &sid);
                                service.forget_camera_track(&key);
                            }
                            service.forget_video_sid(&key);
                            videos.remove(&key);
                            service.frames.remove(&key);
                            service.video_remove(&key);
                            service.emit(VoiceEvent::RemoveVideo(key)).await;
                            service.reconcile_videos(&event_room, &mut videos).await;
                        }
                    }
                    RoomEvent::TrackMuted {
                        participant,
                        publication,
                    } => {
                        // Camera only: the mute of the microphone and of the
                        // sound of the share keeps its current handling.
                        if publication.source() == TrackSource::Camera
                            && publication.kind() == TrackKind::Video
                        {
                            let key = video_key(
                                &participant.identity().to_string(),
                                TrackSource::Camera,
                            );
                            let sid = publication.sid().to_string();
                            if service.video_sid_is_current(&key, &sid) {
                                service.remember_video_sid(&key, &sid);
                            }
                            if service.camera_muted(&key, &sid)
                                == crate::camera_reception::CameraUpdate::Hide
                            {
                                // The frame already in the mailbox and the one
                                // on its way to the UI/PiP are rejected by the
                                // pump token and `video_frame_allowed`; the
                                // picture and the window are removed at once.
                                // The muted camera leaves the catalogue
                                // (`video_streams` contract).
                                service.video_remove(&key);
                                videos.remove(&key);
                                service.frames.remove(&key);
                                service.emit(VoiceEvent::RemoveVideo(key.clone())).await;
                                service.reconcile_videos(&event_room, &mut videos).await;
                            }
                        }
                    }
                    RoomEvent::TrackUnmuted {
                        participant,
                        publication,
                    } => {
                        if publication.source() == TrackSource::Camera
                            && publication.kind() == TrackKind::Video
                        {
                            let key = video_key(
                                &participant.identity().to_string(),
                                TrackSource::Camera,
                            );
                            let sid = publication.sid().to_string();
                            if service.video_sid_is_current(&key, &sid) {
                                service.remember_video_sid(&key, &sid);
                            }
                            if service.camera_unmuted(&key, &sid)
                                == crate::camera_reception::CameraUpdate::Show
                            {
                                // No picture is painted again here: the tile
                                // comes back at the first current frame
                                // received. The catalogue and the admission
                                // decide whether a pump starts again (unchanged
                                // budget).
                                service.video_add(&key, true);
                                if let TrackPublication::Remote(remote) = &publication {
                                    Self::apply_camera_receive_quality(remote);
                                }
                                log::info!(
                                    "[Sion][caméra] {key} réactivée, attente d'une frame courante"
                                );
                                service.reconcile_videos(&event_room, &mut videos).await;
                            }
                        }
                    }
                    RoomEvent::LocalTrackRepublished {
                        previous_sid,
                        publication,
                        ..
                    } => {
                        // LiveKit published the local track again after a full
                        // reconnection: the SID remembered for the stop becomes
                        // outdated. Camera only — microphone, share, witness
                        // and reconnection keep their behaviour.
                        if publication.source() == TrackSource::Camera {
                            let mut guard = service.session.lock().await;
                            if let Some(camera) = guard
                                .as_mut()
                                .and_then(|session_state| session_state.camera.as_mut())
                                && camera.sid.as_ref() == Some(&previous_sid) {
                                    camera.sid = Some(publication.sid());
                                    log::info!(
                                        "[Sion][caméra] piste republiée {} -> {}",
                                        previous_sid,
                                        publication.sid()
                                    );
                                }
                        }
                    }
                    RoomEvent::Reconnecting => {
                        service.noter_evenement_connexion();
                        service.annuler_toutes_attentes_temoin(
                            "notre session LiveKit se reconnecte (coupure locale)",
                        );
                        log::info!("[Sion][vocal] LiveKit : reconnexion en cours (aucun témoin ne sera publié)");
                        service.change(|state| state.reconnecting = true).await
                    }
                    RoomEvent::Reconnected => {
                        service.noter_evenement_connexion();
                        service.annuler_toutes_attentes_temoin(
                            "notre session LiveKit vient de se reconnecter (coupure locale)",
                        );
                        // A resumed session does not replay the
                        // `ParticipantConnected` of the peers already present:
                        // synchronise again from the SFU, the source of truth,
                        // and cancel the witness waits of those who are there.
                        let presents: Vec<String> = event_room
                            .remote_participants()
                            .keys()
                            .map(|identite| identite.as_str().to_owned())
                            .collect();
                        participants.clear();
                        for identite in &presents {
                            participants.insert(identite.clone());
                            service.annuler_attente_temoin(identite);
                            service.oublier_deconnexion_pair(identite);
                        }
                        // The catalogue is rebuilt from the SFU, the source of
                        // truth, independently of the first pictures: active
                        // cameras and published shares. The pumps of the old
                        // RTC engine are stopped; each one will be created
                        // again with a new token, which rejects any frame of
                        // the old generation.
                        let mut catalog = Vec::new();
                        for participant in event_room.remote_participants().values() {
                            let identity = participant.identity().to_string();
                            for publication in participant.track_publications().values() {
                                if publication.kind() != TrackKind::Video {
                                    continue;
                                }
                                let key = video_key(&identity, publication.source());
                                service.remember_video_sid(&key, &publication.sid().to_string());
                                let camera = publication.source() == TrackSource::Camera;
                                let active = if camera {
                                    let active = !publication.is_muted();
                                    service.camera_track(
                                        &key,
                                        &publication.sid().to_string(),
                                        active,
                                    );
                                    if active {
                                        Self::apply_camera_receive_quality(publication);
                                    }
                                    active
                                } else {
                                    true
                                };
                                if active {
                                    catalog.push((key, camera));
                                }
                            }
                        }
                        let catalog_keys: HashSet<String> =
                            catalog.iter().map(|(key, _)| key.clone()).collect();
                        let previous_keys = videos.keys();
                        for key in &previous_keys {
                            videos.remove(key);
                            // Also invalidates the token: a pump of the old RTC
                            // engine in the middle of a conversion cannot
                            // insert a picture after the reconnection.
                            service.frames.remove(key);
                        }
                        for key in previous_keys {
                            if catalog_keys.contains(&key) {
                                continue;
                            }
                            if key.starts_with("camera:") {
                                service.forget_camera_track(&key);
                            }
                            service.video_remove(&key);
                            service.frames.remove(&key);
                            service.emit(VoiceEvent::RemoveVideo(key)).await;
                        }
                        service.video_replace_catalog(catalog);
                        service.reconcile_videos(&event_room, &mut videos).await;
                        let nombre = presents.len();
                        service
                            .change(|state| {
                                state.participants = participants.iter().cloned().collect();
                                state.reconnecting = false;
                            })
                            .await;
                        log::info!(
                            "[Sion][vocal] LiveKit : session reprise, {nombre} pair(s) resynchronisé(s) depuis le SFU"
                        );
                        service.core.republier_voix().await;
                    }
                    RoomEvent::ConnectionStateChanged(state) => {
                        service.noter_evenement_connexion();
                        log::info!("[Sion][vocal] LiveKit : état de connexion {state:?} (aucun témoin ne sera publié)");
                        if state == ConnectionState::Reconnecting {
                            service.annuler_toutes_attentes_temoin(
                                "état de connexion LiveKit : reconnexion (coupure locale)",
                            );
                            service.change(|etat| etat.reconnecting = true).await;
                        }
                    }
                    RoomEvent::ConnectionQualityChanged {
                        quality,
                        participant,
                    } => {
                        if quality == ConnectionQuality::Lost
                            && participant.identity().as_str() == local_identity
                        {
                            service.noter_evenement_connexion();
                            service.annuler_toutes_attentes_temoin(
                                "qualité de connexion locale perdue (coupure locale)",
                            );
                            log::info!(
                                "[Sion][vocal] LiveKit : qualité de connexion locale perdue (aucun témoin ne sera publié)"
                            );
                        }
                    }
                    RoomEvent::Disconnected { reason } => {
                        if generation != service.generation.load(Ordering::Acquire) {
                            break;
                        }
                        let salon = service
                            .state
                            .lock_or_recover()
                            .room
                            .clone();
                        let (muet, sourd) = {
                            let controls = service
                                .controls
                                .lock_or_recover();
                            (controls.muted, controls.deafened)
                        };
                        service.cues.cancel_automatic();
                        service.reset_anti_rebond();
                        service.play_cue(
                            if reason == livekit::DisconnectReason::ParticipantRemoved {
                                crate::cues::Cue::Kick
                            } else {
                                crate::cues::Cue::Timeout
                            },
                        );
                        // Publishes an empty Matrix leave event at once so that
                        // the other clients see the disconnection right away,
                        // without waiting for the TTL to expire (up to 1 h of
                        // ghost otherwise).
                        if tokio::time::timeout(Duration::from_secs(5), service.core.quitter_voix())
                            .await
                            .is_err()
                        {
                            log::warn!(
                                "[Sion][vocal] coupure : Matrix injoignable, départ non confirmé après 5 s"
                            );
                        }
                        service.capture_generation.store(0, Ordering::Release);
                        service.refresh_capture_gate();
                        // A cut of the session invalidates the camera attempt;
                        // the published state must not survive the departure.
                        // The local stream is cut without waiting for the
                        // command queue.
                        let previous = service.camera_status();
                        service.next_camera_attempt();
                        if previous.attempt != 0 {
                            service.signal_camera_stop(previous.attempt);
                            service.forget_camera_preview(previous.attempt);
                        }
                        service
                            .camera
                            .lock_or_recover()
                            .stop();
                        service
                            .camera_tracks
                            .lock_or_recover()
                            .forget_all();
                        service
                            .change(|state| {
                                state.room = None;
                                state.connected = false;
                                state.local_identity = None;
                                state.reconnecting = false;
                                state.sharing = false;
                                // No share left: the "No sound" badge must not
                                // wait for the queued `Leave`.
                                state.share_audio_missing = false;
                                state.camera = false;
                                state.camera_state = Default::default();
                                // No session left: no sound badge must survive
                                // the disconnection.
                                reset_sound_badges(state);
                            })
                            .await;
                        service
                            .emit(VoiceEvent::Error(crate::i18n::args(
                                "gpui.callInterrupted",
                                &[("reason", format!("{reason:?}"))],
                            )))
                            .await;
                        if session_a_reprendre(reason) {
                            if let Some(salon) = salon {
                                service.demarrer_reprise(&salon, muet, sourd);
                            }
                        } else {
                            service.arreter_reprise("déconnexion non reprise");
                        }
                        service.enqueue(generation, VoiceCommand::ConnectionLost);
                        break;
                    }
                    RoomEvent::DataReceived {
                        payload,
                        topic,
                        participant,
                        ..
                    } => {
                        let data = serde_json::from_slice::<Value>(&payload).unwrap_or_default();
                        // `sion-afk`: deafened state announced by a peer (30 s
                        // heartbeat). It cuts THEIR sound on their side, not
                        // their video; here it feeds the AFK badge and the
                        // speech indicator, never a video unsubscription.
                        if topic.as_deref() == Some("sion-afk") {
                            if let Some(participant) = participant.as_ref() {
                                let identity = participant.identity().to_string();
                                let deafened = data["deafened"].as_bool().unwrap_or(false);
                                let present = service
                                    .state
                                    .lock_or_recover()
                                    .afk
                                    .iter()
                                    .any(|id| id == &identity);
                                if present != deafened {
                                    log::info!(
                                        "[Sion][vocal] AFK rx {} deafened={}",
                                        identity,
                                        deafened
                                    );
                                    service
                                        .change(|state| {
                                            appliquer_afk(&mut state.afk, &identity, deafened);
                                        })
                                        .await;
                                }
                            }
                            continue;
                        }
                        if topic.as_deref() == Some("sion-transcribe-arm") {
                            if let Some(participant) = participant {
                                let identity = participant.identity().to_string();
                                let local = service
                                    .state
                                    .lock_or_recover()
                                    .local_identity
                                    .clone();
                                // The user is never a peer; another device of
                                // the same account is one. An unchanged packet
                                // triggers no computation.
                                let changed = service
                                    .change(|state| {
                                        note_remote_arm(
                                            local.as_deref(),
                                            &identity,
                                            data["armed"] == true,
                                            &mut state.armed_peers,
                                        )
                                    })
                                    .await;
                                if changed {
                                    // An announcement never starts the engine: it
                                    // can only publish a proposal when no session
                                    // exists. The start waits for the durable
                                    // Matrix echo of the `start`. Always state
                                    // then sessions, never the opposite:
                                    // `recover` and `update` follow the same
                                    // order.
                                    let (armed, in_room, has_peers) = {
                                        let state = service
                                            .state
                                            .lock_or_recover();
                                        (
                                            state.transcription_armed,
                                            state.room.is_some(),
                                            !state.armed_peers.is_empty(),
                                        )
                                    };
                                    let no_session = service
                                        .transcript_sessions
                                        .lock_or_recover()
                                        .current()
                                        .is_none();
                                    let propose =
                                        armed && in_room && has_peers && no_session;
                                    if propose {
                                        // Do not block the LiveKit pump on a
                                        // Matrix sending.
                                        let task_service = service.clone();
                                        service.runtime.spawn(async move {
                                            if let Err(error) =
                                                task_service.update_transcription().await
                                            {
                                                task_service
                                                    .emit(VoiceEvent::Error(
                                                        error.to_string(),
                                                    ))
                                                    .await;
                                            }
                                        });
                                    }
                                }
                            }
                            continue;
                        }
                        // `sion-cursor`: normalised position of the pointer of
                        // a viewer. It only serves the overlay of the sharer,
                        // which the capture embeds in the video: the viewers
                        // paint nothing over it. Handled before the `mxc://`
                        // filter, which only concerns the sounds and the memes.
                        if topic.as_deref() == Some("sion-cursor") {
                            let identity = participant
                                .as_ref()
                                .map(|participant| participant.identity().to_string())
                                .unwrap_or_default();
                            if data["expire"] == true {
                                service.push_cursor_to_overlay(
                                    "sion-cursor",
                                    &data,
                                    &identity,
                                    None,
                                    None,
                                );
                                continue;
                            }
                            if let (Some(x), Some(y)) = (data["x"].as_f64(), data["y"].as_f64()) {
                                let name = data["n"]
                                    .as_str()
                                    .map(str::to_owned)
                                    .filter(|name| !name.trim().is_empty())
                                    .or_else(|| {
                                        participant.as_ref().and_then(|participant| {
                                            let name = participant.name();
                                            (!name.trim().is_empty()).then_some(name)
                                        })
                                    })
                                    .unwrap_or_else(|| identity.clone());
                                service.push_cursor_to_overlay(
                                    "sion-cursor",
                                    &data,
                                    &identity,
                                    Some(&name),
                                    Some((x as f32, y as f32)),
                                );
                            }
                            continue;
                        }
                        // `sion-cursor-click`: click of a viewer on a share.
                        if topic.as_deref() == Some("sion-cursor-click") {
                            if data["click"] == true
                                && let (Some(x), Some(y)) = (data["x"].as_f64(), data["y"].as_f64()) {
                                    let identity = participant
                                        .as_ref()
                                        .map(|p| p.identity().to_string())
                                        .unwrap_or_default();
                                    let name = data["n"]
                                        .as_str()
                                        .map(str::to_owned)
                                        .filter(|n| !n.trim().is_empty())
                                        .or_else(|| {
                                            participant.as_ref().and_then(|p| {
                                                let n = p.name();
                                                (!n.trim().is_empty()).then_some(n)
                                            })
                                        })
                                        .unwrap_or_else(|| identity.clone());
                                    service.push_cursor_to_overlay(
                                        "sion-cursor-click",
                                        &data,
                                        &identity,
                                        Some(&name),
                                        Some((x as f32, y as f32)),
                                    );
                                }
                            continue;
                        }
                        // "Sound in progress" badge: set on arrival, before the
                        // deafened guard; the playback stays conditioned by the
                        // deafened state and by the Soundboard setting. A packet
                        // without an `mxc` or without an emoji paints nothing.
                        if topic.as_deref() == Some("sion-soundboard")
                            && let Some(participant) = participant.as_ref() {
                                let identity = participant.identity().to_string();
                                if let (Some(_), Some(emoji)) =
                                    (data["mxc"].as_str(), data["emoji"].as_str())
                                    && !identity.is_empty() {
                                        // An empty `mxc` is enough to parse the
                                        // packet: the badge is set, only the
                                        // playback checks the prefix.
                                        let duration = data["duration"].as_u64().unwrap_or(0);
                                        service
                                            .show_sound_badge(&identity, emoji, duration, generation)
                                            .await;
                                    }
                            }
                        if service
                            .state
                            .lock_or_recover()
                            .deafened
                        {
                            continue;
                        }
                        let source = data["mxc"].as_str().unwrap_or_default().to_owned();
                        if !source.starts_with("mxc://") {
                            continue;
                        }
                        let service = service.clone();
                        let sender_name = participant
                            .as_ref()
                            .map(|participant| {
                                let identity = participant.identity().to_string();
                                service.display_name(&identity, &participant.name())
                            })
                            .unwrap_or_else(|| "Participant".into());
                        let sender = participant
                            .map(|participant| participant.identity().to_string())
                            .unwrap_or_default();
                        let request = if topic.as_deref() == Some("sion-memeboard") {
                            if !service.allow_meme(&sender) {
                                continue;
                            }
                            let Some(request) = service.reserve_meme(generation) else {
                                continue;
                            };
                            Some(request)
                        } else {
                            None
                        };
                        let badge_identity = sender;
                        let badge_emoji = data["emoji"].as_str().unwrap_or("🔊").to_owned();
                        let sound_duration = data["duration"].as_u64().unwrap_or(0);
                        let meme_duration = data["duration"]
                            .as_u64()
                            .unwrap_or(MEME_BADGE_MAX_MS)
                            .min(MEME_BADGE_MAX_MS);
                        service.runtime.clone().spawn(async move {
                            match topic.as_deref() {
                                Some("sion-soundboard") => {
                                    let played = service
                                        .play_sound(
                                            &source,
                                            data["gain"].as_f64().unwrap_or(1.).clamp(0., 3.)
                                                as f32,
                                        )
                                        .await;
                                    match played {
                                        // The accepted playback pushes the
                                        // deadline back, a muted board or the
                                        // deafened state do not.
                                        Ok(Some(measured)) => {
                                            let duration = announced_sound_badge_ms(
                                                Some(measured),
                                                sound_duration,
                                            );
                                            service
                                                .show_sound_badge(
                                                    &badge_identity,
                                                    &badge_emoji,
                                                    duration,
                                                    generation,
                                                )
                                                .await;
                                        }
                                        Ok(None) => {}
                                        Err(error) => {
                                            log::warn!("Lecture reçue : {error}");
                                        }
                                    }
                                }
                                Some("sion-memeboard") => {
                                    let result = service
                                        .play_meme(
                                            request.expect("réservation du mème"),
                                            &source,
                                            data["gain"].as_f64().unwrap_or(1.).clamp(0., 3.)
                                                as f32,
                                            sender_name,
                                            generation,
                                        )
                                        .await;
                                    match result {
                                        // Remote meme: 🎬 badge only after the
                                        // guards and a valid trigger.
                                        Ok(()) => {
                                            service
                                                .show_sound_badge(
                                                    &badge_identity,
                                                    "🎬",
                                                    meme_duration,
                                                    generation,
                                                )
                                                .await;
                                        }
                                        Err(error) => {
                                            log::warn!("Lecture reçue : {error}");
                                        }
                                    }
                                }
                                _ => {}
                            }
                        });
                    }
                    _ => {}
                }
            }
            drop(videos);
            // Keep the room alive for all callbacks above, not for a detached UI.
            drop(event_room);
        });
        let weak = Arc::downgrade(self);
        let meter_task = self.runtime.spawn(async move {
            let mut detector = crate::speaking::RmsSpeakingDetector::new();
            let mut muted_alert = settings::MutedSpeakDetector::default();
            let mut sequence = sion_native_audio::capture_level().0;
            let mut garde = GardeCapture::new(Instant::now());
            let mut clock = tokio::time::interval(Duration::from_millis(50));
            clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                clock.tick().await;
                let Some(service) = weak.upgrade() else {
                    break;
                };
                if generation != service.generation.load(Ordering::Acquire) {
                    break;
                }
                let (next, rms) = sion_native_audio::capture_level();
                let fresh = next != sequence;
                let maintenant = Instant::now();
                if fresh {
                    garde.trame(maintenant);
                } else if service.controls.lock_or_recover().capture_muted() {
                    garde.micro_coupe(maintenant);
                } else if let Some(essai) =
                    garde.reconstruire(maintenant, sion_native_audio::device_interrupted())
                {
                    let service = service.clone();
                    service
                        .runtime
                        .clone()
                        .spawn(service.reconstruire_audio(essai, generation));
                }
                let alert = {
                    let controls = service.controls.lock_or_recover();
                    let preferences = service.preferences.lock_or_recover();
                    muted_alert.check(
                        fresh,
                        rms,
                        controls.muted
                            && !controls.deafened
                            && !preferences.push_to_talk
                            && preferences.muted_speak_alert,
                        preferences.mic_threshold,
                        std::time::Instant::now(),
                    )
                };
                if alert {
                    settings::play_muted_alert();
                    let _ = service
                        .events
                        .try_send(Event::Voice(VoiceEvent::MutedSpeak));
                }
                let level = if next != sequence && sion_native_audio::device_capture_allowed() {
                    rms
                } else {
                    0.
                };
                sequence = next;
                if let Some(speaking) = detector.push_rms(level) {
                    service
                        .change(|state| state.local_speaking = speaking)
                        .await;
                }
            }
        });
        let weak = Arc::downgrade(self);
        let capture_task = self.runtime.spawn(async move {
            // The capture opens at the end of the negotiation, after an
            // entrance, a change of quality or a reconnection: checked again
            // during the whole call.
            let mut tick = tokio::time::interval(CAPTURE_CHECK);
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tick.tick().await;
                let Some(service) = weak.upgrade() else {
                    break;
                };
                // Kept during the closing: the microphone is only unmuted under
                // this lock, or its capture would be closed right after.
                let session = service.session.lock().await;
                if generation != service.generation.load(Ordering::Acquire) {
                    break;
                }
                let Some(session) = session.as_ref() else {
                    continue;
                };
                let (audio, microphone) = (session.audio.clone(), session.microphone.clone());
                let closed =
                    tokio::task::spawn_blocking(move || close_muted_capture(&audio, &microphone))
                        .await;
                match closed {
                    Ok(Ok(true)) => log::info!("[Sion][vocal] micro coupé : capture fermée"),
                    Ok(Ok(false)) => {}
                    Ok(Err(error)) => log::warn!(
                        "[Sion][vocal] micro coupé : fermeture de la capture refusée ({error})"
                    ),
                    Err(error) => log::warn!(
                        "[Sion][vocal] micro coupé : fermeture de la capture interrompue ({error})"
                    ),
                }
            }
        });
        let service = self.clone();
        let afk_task = self.runtime.spawn(async move {
            // 30 s AFK heartbeat: a missed state (peer who arrived while the
            // user was deafened, lost packet) is repaired.
            let mut tick = tokio::time::interval(Duration::from_secs(30));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            tick.tick().await;
            loop {
                tick.tick().await;
                if generation != service.generation.load(Ordering::Acquire) {
                    break;
                }
                service.publish_afk(false).await;
            }
        });
        *self.session.lock().await = Some(Session {
            room,
            audio,
            audio_selection,
            audio_quality: preferences.audio_quality.clone(),
            microphone,
            tasks: SessionTasks(vec![
                key_task,
                repair_task,
                event_task,
                meter_task,
                capture_task,
                afk_task,
            ]),
            capture: None,
            camera: None,
        });
        *CAMERA_SERVICE
            .get_or_init(|| Mutex::new(Weak::new()))
            .lock_or_recover() = Arc::downgrade(self);
        // New room: the sessions and armings of the previous one must never
        // decide what this engine does.
        {
            self.transcript_sessions.lock_or_recover().clear();
            self.v2_sessions.lock_or_recover().clear();
            self.v2_created.lock_or_recover().take();
            self.v2_created_linked.store(false, Ordering::Release);
            self.v2_join_requested.lock_or_recover().clear();
            self.transcript_join_retrying.lock_or_recover().clear();
            self.transcript_proposed.store(false, Ordering::Release);
        }
        self.change(|state| {
            state.room = Some(room_id);
            state.connecting = false;
            // The exact identity of this device: only the line that carries it
            // is the user, the other devices of the account stay peers.
            state.local_identity = Some(identity.clone());
            state.armed_peers.clear();
            state.transcript_link = None;
            state.transcript_member = false;
            state.transcript_waiting = false;
            state.transcript_wait_retry = false;
            state.transcript_joined_at = None;
            // New session: the badges of a previous call must never come back,
            // even when the same room is joined.
            reset_sound_badges(state);
        })
        .await;
        self.capture_generation.store(generation, Ordering::Release);
        self.refresh_capture_gate();
        // Initial AFK, best effort: the joining resets the deafened state, the
        // peers already present must learn it.
        self.publish_afk(false).await;
        self.play_cue(crate::cues::Cue::Join);
        log::info!("[Sion GPUI] appel connecté : {identity}");
        Ok(())
    }

    /// Same thing for the sound of a share: `ScreenShareAudio` carries the
    /// system audio of the sharer, and its volume is independent of their
    /// voice.
    fn apply_share_gain(&self, key: &str, track: &RemoteAudioTrack) {
        let gain = self.preferences.lock_or_recover().share_volume_gain(key);
        if !track.rtc_track().set_volume(gain as f64) {
            log::warn!("Volume du partage refusé par WebRTC");
        }
    }

    fn apply_participant_gain(&self, identity: &str, track: &RemoteAudioTrack) {
        let preferences = self.preferences.lock_or_recover();
        let gain = preferences.participant_gain(identity);
        if !track.rtc_track().set_volume(gain as f64) {
            log::warn!("Volume individuel refusé par WebRTC");
        }
    }

    async fn apply_participant_volumes(&self) {
        if let Some(session) = self.session.lock().await.as_ref() {
            for participant in session.room.remote_participants().values() {
                for publication in participant.track_publications().values() {
                    match publication.source() {
                        TrackSource::Microphone => {
                            if let Some(RemoteTrack::Audio(track)) = publication.track() {
                                self.apply_participant_gain(
                                    &participant.identity().to_string(),
                                    &track,
                                );
                            }
                        }
                        TrackSource::ScreenshareAudio => {
                            if let Some(RemoteTrack::Audio(track)) = publication.track() {
                                self.apply_share_gain(
                                    &participant.identity().to_string(),
                                    &track,
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn recently_kicked(&self, id: &str) -> bool {
        self.recent_kicks
            .lock_or_recover()
            .iter()
            .any(|(user, time)| {
                time.elapsed() < Duration::from_secs(8)
                    && (user == id || id.starts_with(&format!("{user}:")))
            })
    }
    async fn moderation_event(
        &self,
        event: sion_matrix::EvenementSion,
        generation: u64,
    ) -> Result<()> {
        if event.type_ != "com.sion.voice_kick"
            || chrono::Utc::now()
                .timestamp_millis()
                .saturating_sub(event.ts)
                > 60_000
        {
            return Ok(());
        }
        let Some(target) = event.content["kicked_user"]
            .as_str()
            .filter(|id| !id.is_empty())
        else {
            return Ok(());
        };
        if self.state.lock_or_recover().room.as_ref() != Some(&event.salon) {
            return Ok(());
        }
        let details = self.core.details_salon(&event.salon).await?;
        if generation != self.generation.load(Ordering::Acquire)
            || self.state.lock_or_recover().room.as_ref() != Some(&event.salon)
        {
            return Ok(());
        }

        if !details
            .membres
            .iter()
            .any(|m| m.user_id == event.sender && m.power_level >= 50)
            || self.recently_kicked(target)
        {
            return Ok(());
        }
        {
            let mut recent = self.recent_kicks.lock_or_recover();
            recent.retain(|_, time| time.elapsed() < Duration::from_secs(8));
            recent.insert(target.to_owned(), std::time::Instant::now());
        }
        let local = self
            .core
            .client()
            .await
            .and_then(|c| c.user_id().map(ToString::to_string));
        if local.as_deref() == Some(target) {
            // Resolving Matrix data can overlap a user-initiated room change.
            // Only the session which received this event may be disconnected.
            if self
                .generation
                .compare_exchange(
                    generation,
                    generation + 1,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_err()
            {
                return Ok(());
            }
            self.capture_generation.store(0, Ordering::Release);
            self.refresh_capture_gate();
            self.cues.cancel_automatic();
            self.reset_anti_rebond();
            self.play_cue(crate::cues::Cue::Kick);
            crate::meme_overlay::arreter();
            // Author and reason of the banner: the name sent with the kick,
            // otherwise that of the room.
            let by = event.content["kicked_by_name"]
                .as_str()
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    details
                        .membres
                        .iter()
                        .find(|m| m.user_id == event.sender)
                        .map(|m| m.display_name.clone())
                        .filter(|name| !name.is_empty())
                })
                .unwrap_or_else(|| event.sender.clone());
            let reason = event.content["reason"]
                .as_str()
                .map(str::trim)
                .filter(|reason| !reason.is_empty())
                .map(str::to_owned);
            log::warn!("[Sion][vocal] éjecté du vocal par {by}");
            let _transition = self.transition.lock().await;
            if self.generation.load(Ordering::Acquire) == generation + 1 {
                self.leave_inner().await;
                self.emit(VoiceEvent::Kicked {
                    room: event.salon.clone(),
                    by,
                    reason,
                })
                .await;
            }
        } else {
            self.play_cue(crate::cues::Cue::MemberKicked);
        }
        Ok(())
    }

    fn import_key(&self, key: &sion_matrix::CleMedia, room: Option<&Room>) {
        self.keys.set_key(
            &key.identite.clone().into(),
            key.index as i32,
            key.cle.clone(),
        );
        let own =
            room.is_some_and(|room| room.local_participant().identity().as_str() == key.identite);
        if own {
            *self.own_key.lock_or_recover() = Some(key.clone());
            if let Some(room) = room {
                for ((identity, _), cryptor) in room.e2ee_manager().frame_cryptors() {
                    if identity.as_str() == key.identite {
                        cryptor.set_key_index(key.index as i32);
                    }
                }
            }
        }
    }

    /// Rebuilds the audio engine when the microphone delivers nothing any more
    /// in the middle of a call (see `GardeCapture`): new connection to the
    /// audio server, playback and capture resumed. A first failure is reported.
    async fn reconstruire_audio(self: Arc<Self>, essai: usize, generation: u64) {
        let audio = match self.session.lock().await.as_ref() {
            Some(session) => session.audio.clone(),
            None => return,
        };
        if generation != self.generation.load(Ordering::Acquire) {
            return;
        }
        log::warn!(
            "[Sion][vocal] micro muet depuis {} s : reconstruction du moteur audio (essai {essai})",
            SILENCE_CAPTURE.as_secs()
        );
        match tokio::task::spawn_blocking(move || audio.restart()).await {
            Ok(Ok(())) => {
                log::info!("[Sion][vocal] moteur audio reconstruit (essai {essai})")
            }
            Ok(Err(error)) => {
                log::warn!(
                    "[Sion][vocal] reconstruction du moteur audio échouée (essai {essai}) : {error}"
                );
                if essai == 1 && generation == self.generation.load(Ordering::Acquire) {
                    self.emit(VoiceEvent::Error(
                        t("gpui.voiceAudioServerUnavailable").to_owned(),
                    ))
                    .await;
                }
            }
            Err(error) => log::warn!(
                "[Sion][vocal] reconstruction du moteur audio interrompue (essai {essai}) : {error}"
            ),
        }
    }

    fn reprise_courante(&self) -> Option<RepriseVocale> {
        self.reprise
            .lock_or_recover()
            .as_ref()
            .map(|reprise| RepriseVocale {
                room: reprise.room.clone(),
                attempt: reprise.attempt,
            })
    }

    /// Publishes `reprise` in the snapshot without going through `change`: can
    /// be called from `dispatch`, outside an asynchronous task.
    fn publier_reprise(&self) {
        let reprise = self.reprise_courante();
        let mut state = self.state.lock_or_recover();
        if state.reprise == reprise {
            return;
        }
        state.reprise = reprise;
        let _ = self
            .events
            .try_send(Event::Voice(VoiceEvent::State(Box::new(state.clone()))));
    }

    /// Starts the resumption after an accidentally lost session or a failed
    /// Join. `muet` and `sourd` are the state from before the loss, restored at
    /// each attempt.
    fn demarrer_reprise(self: &Arc<Self>, room: &str, muet: bool, sourd: bool) {
        let token = self.reprise_token.fetch_add(1, Ordering::AcqRel) + 1;
        *self.reprise.lock_or_recover() = Some(RepriseEnCours {
            room: room.to_owned(),
            attempt: 0,
            debut: Instant::now(),
            muet,
            sourd,
        });
        self.publier_reprise();
        *self.reprise_resultat.lock_or_recover() = None;
        log::info!("[Sion][voix] reconnexion : session perdue, reprise de {room}");
        let weak = Arc::downgrade(self);
        self.runtime.spawn(async move {
            Self::boucle_reprise(weak, token).await;
        });
    }

    /// Given up (button), hang-up, other room, sign-out.
    fn arreter_reprise(&self, raison: &str) {
        let actif = self.reprise.lock_or_recover().take().is_some();
        if !actif {
            return;
        }
        self.reprise_token.fetch_add(1, Ordering::AcqRel);
        self.publier_reprise();
        log::info!("[Sion][voix] reconnexion : arrêt ({raison})");
    }

    fn noter_resultat_reprise(&self, ok: bool) {
        *self.reprise_resultat.lock_or_recover() = Some(ok);
        self.reprise_issue.notify_waiters();
    }

    async fn boucle_reprise(weak: Weak<Self>, token: u64) {
        loop {
            let Some(service) = weak.upgrade() else { return };
            if token != service.reprise_token.load(Ordering::Acquire) {
                return;
            }
            let Some(plan) = service.reprise.lock_or_recover().clone() else {
                return;
            };
            if !reprise_encore_utile(plan.debut.elapsed()) {
                service.arreter_reprise("délai de 30 minutes écoulé");
                return;
            }
            let pause = pause_reprise(plan.attempt);
            log::info!(
                "[Sion][voix] reconnexion : nouvel essai dans {}s",
                pause.as_secs()
            );
            drop(service);
            tokio::time::sleep(pause).await;
            let Some(service) = weak.upgrade() else { return };
            if token != service.reprise_token.load(Ordering::Acquire) {
                return;
            }
            if service.join_in_flight.load(Ordering::Acquire) {
                log::info!(
                    "[Sion][voix] reconnexion : join déjà en cours, essai replanifié"
                );
                continue;
            }
            let attempt = {
                let mut slot = service.reprise.lock_or_recover();
                let Some(reprise) = slot.as_mut() else { return };
                reprise.attempt = reprise.attempt.saturating_add(1);
                reprise.attempt
            };
            service.publier_reprise();
            log::info!("[Sion][voix] reconnexion : essai {attempt}");
            let notified = service.reprise_issue.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            service.dispatch(VoiceCommand::RepriseAttempt(plan.room.clone()));
            if tokio::time::timeout(Duration::from_secs(120), &mut notified)
                .await
                .is_err()
            {
                log::warn!(
                    "[Sion][voix] reconnexion : essai {attempt} sans issue après 120 s"
                );
            }
            if token != service.reprise_token.load(Ordering::Acquire) {
                return;
            }
            let ok = service.reprise_resultat.lock_or_recover().take();
            match ok {
                Some(true) => {
                    log::info!(
                        "[Sion][voix] reconnexion : salon rejoint à l'essai {attempt}"
                    );
                    return;
                }
                Some(false) => {}
                None => {}
            }
        }
    }

    /// A successful manual Join stops the resumption; a non-final failure
    /// starts it on this room (the auto-join of the startup included).
    async fn fin_join(self: &Arc<Self>, room: &str, generation: u64, result: &Result<()>) {
        if result.is_ok() {
            self.arreter_reprise("salon rejoint");
            return;
        }
        if generation != self.generation.load(Ordering::Acquire) {
            return;
        }
        if self.state.lock_or_recover().room.as_deref() == Some(room) {
            return;
        }
        let message = result
            .as_ref()
            .err()
            .map(|error| format!("{error:#}"))
            .unwrap_or_default();
        let definitif = result.as_ref().err().is_some_and(echec_connexion_definitif);
        if definitif {
            log::info!("[Sion][voix] reconnexion : échec définitif, pas de reprise ({message})");
            return;
        }
        let (muet, sourd) = {
            let controls = self.controls.lock_or_recover();
            (controls.muted, controls.deafened)
        };
        log::info!("[Sion][voix] reconnexion : join de {room} échoué, reprise programmée");
        self.demarrer_reprise(room, muet, sourd);
    }

    pub async fn leave(&self) {
        self.arreter_reprise("départ volontaire");
        self.join_in_flight.store(false, Ordering::Release);
        self.cues.cancel_automatic();
        self.reset_anti_rebond();
        crate::meme_overlay::arreter();
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.cancel_join.notify_waiters();
        self.controls.lock_or_recover().release();
        self.refresh_capture_gate();
        let _transition = self.transition.lock().await;
        self.leave_inner().await;
    }
    async fn leave_inner(&self) {
        crate::meme_overlay::arreter();
        // Invalidates a share start still in the system picker.
        self.share_attempt.fetch_add(1, Ordering::AcqRel);
        self.hidden_videos.lock_or_recover().clear();
        // End of session: no pointer target must survive the call, and the
        // packets still queued are thrown away.
        self.cursor_generation.fetch_add(1, Ordering::AcqRel);
        self.cursor_targets.lock_or_recover().clear();
        self.pip_cursor_targets.lock_or_recover().clear();
        // End of the call: no catalogue, focus or video admission queue
        // survives the session.
        self.video.lock_or_recover().clear();
        self.suspended_unsubscribes.lock_or_recover().clear();
        self.video_sids.lock_or_recover().clear();
        self.video_suspended.lock_or_recover().clear();
        self.capture_generation.store(0, Ordering::Release);
        self.refresh_capture_gate();
        {
            let mut state = self.state.lock_or_recover();
            state.transcription_armed = false;
            state.armed_peers.clear();
            state.transcript_link = None;
            state.transcript_member = false;
            state.transcript_waiting = false;
            state.transcript_wait_retry = false;
            state.transcript_joined_at = None;
        }
        if let Some(transcription) = self.transcription.lock().await.take() {
            let _ = tokio::task::spawn_blocking(move || transcription.0.stop()).await;
        }
        // End of the call: any camera attempt is invalidated before the capture
        // is freed; a late return can neither publish nor open the state again.
        let previous = self.camera_status();
        self.next_camera_attempt();
        if previous.attempt != 0 {
            self.signal_camera_stop(previous.attempt);
            self.forget_camera_preview(previous.attempt);
        }
        {
            let mut machine = self.camera.lock_or_recover();
            machine.stop();
        }
        let session = self.session.lock().await.take();
        if let Some(mut session) = session {
            // Cut the microphone capture before any closing: the Pulse ADM must
            // no longer feed the outgoing stream during the teardown.
            session.microphone.mute();
            match session.audio.stop_recording() {
                Ok(()) => log::info!("[Sion][vocal] sortie : micro coupé"),
                Err(error) => log::warn!(
                    "[Sion][vocal] sortie : arrêt de la capture refusé ({error})"
                ),
            }
            if let Some(mut capture) = session.capture.take() {
                capture.stop.store(true, Ordering::Release);
                if capture.audio_sid.take().is_some() {
                    let _ =
                        tokio::task::spawn_blocking(crate::system_audio::system_audio_stop).await;
                }
            }
            // Join the capture threads outside the session lock: the stop of
            // the camera blocks neither the other commands nor the UI.
            if let Some(camera) = session.camera.take() {
                let _ = tokio::task::spawn_blocking(move || drop(camera)).await;
            }
            session.tasks.abort();
            // The task owns the whole session: even when the UI only waits for
            // 5 s, it is never cancelled in the middle of `close()`. The
            // previous closing, when it is still running, is awaited first: two
            // ADMs must never coexist.
            let precedente = self.pending_close.lock().await.take();
            let mut fermeture = self.runtime.spawn(async move {
                if let Some(precedente) = precedente {
                    let _ = precedente.await;
                }
                session.fermer().await;
            });
            // A finished JoinHandle must never be awaited again (tokio panics
            // with "polled after completion"): only keep it when the closing is
            // still running.
            if tokio::time::timeout(Duration::from_secs(5), &mut fermeture)
                .await
                .is_err()
            {
                log::info!(
                    "[Sion][vocal] sortie : fermeture de salle poursuivie en arrière-plan"
                );
                *self.pending_close.lock().await = Some(fermeture);
            }
        }
        // Without DNS, Matrix may never answer: set a limit so that the UI goes
        // to the next state without waiting for the network.
        match tokio::time::timeout(Duration::from_secs(5), self.core.quitter_voix()).await {
            Ok(()) => log::info!("[Sion][vocal] sortie : participation Matrix retirée"),
            Err(_) => log::warn!(
                "[Sion][vocal] sortie : Matrix injoignable, départ non confirmé après 5 s"
            ),
        }
        // End of the call: no adopted session nor ended id survives the room,
        // and a proposal in flight must not arm the next one.
        {
            self.transcript_sessions.lock_or_recover().clear();
            self.v2_sessions.lock_or_recover().clear();
            self.v2_created.lock_or_recover().take();
            self.v2_created_linked.store(false, Ordering::Release);
            self.v2_join_requested.lock_or_recover().clear();
            self.transcript_join_retrying.lock_or_recover().clear();
            self.transcript_proposed.store(false, Ordering::Release);
        }
        self.frames.clear();
        // End of the call: no share, so neither an overlay nor a cursor target;
        // the local LiveKit identity is no longer valid.
        self.sync_cursor_overlay();
        self.own_identity.lock_or_recover().take();
        self.change(|state| {
            let (muted, deafened) = (state.muted, state.deafened);
            // A resumption in progress survives the reset of the session.
            let reprise = state.reprise.clone();
            *state = VoiceSnapshot {
                muted,
                deafened,
                reprise,
                ..Default::default()
            };
        })
        .await;
        // The state no longer shares: close the overlay when it was still open.
        self.sync_cursor_overlay();
    }

    /// Applies the subscription plan of the admission to the LiveKit tracks and
    /// to the pumps. Only called when the catalogue or the view changes, never
    /// at each frame. A suspended key keeps its catalogue entry; its pixels,
    /// its pump and its waiting frame are removed, and the UI receives
    /// `VideoSuspended` (not `RemoveVideo`).
    ///
    /// Order of the plan: unsubscriptions first (frees the bandwidth), then
    /// subscriptions in the order of admission (focus, visible ones, rest).
    async fn reconcile_videos(&self, room: &Room, videos: &mut VideoTasks) {
        let (plan, streams, focused) = {
            let admission = self.video.lock_or_recover();
            (
                admission.plan(&videos.keys()),
                admission.snapshot(),
                admission.focus_key().map(str::to_owned),
            )
        };
        let catalog: HashMap<String, bool> = streams
            .iter()
            .map(|stream| (stream.key.clone(), stream.receiving))
            .collect();
        // Authoritative synchronisation of the subscriptions, even for a stream
        // that LiveKit subscribed automatically first: a stream listed but not
        // admitted is really unsubscribed even when it never had a pump. A key
        // missing from the catalogue (muted camera) keeps its subscription. The
        // suspension marks cover the late event. A single subscription request
        // per key and per reconciliation: the authoritative loop below covers
        // the visible publications, the plan must not send a second
        // `set_subscribed(true)` while the SDK does not reflect the first one
        // yet.
        let mut subscribe_requested: HashSet<String> = HashSet::new();
        for participant in room.remote_participants().values() {
            let identity = participant.identity().to_string();
            for publication in participant.track_publications().values() {
                if publication.kind() != TrackKind::Video {
                    continue;
                }
                let key = video_key(&identity, publication.source());
                // A replaced publication may stay listed for a moment: only the
                // current SID of the key can be subscribed/unsubscribed.
                if !self.video_sid_is_current(&key, &publication.sid().to_string()) {
                    continue;
                }
                match catalog.get(&key) {
                    Some(true) => {
                        subscribe_requested.insert(key.clone());
                        if !publication.is_subscribed() {
                            publication.set_subscribed(true);
                            match publication.source() {
                                TrackSource::Camera => {
                                    Self::apply_camera_receive_quality(publication)
                                }
                                TrackSource::Screenshare => Self::apply_screen_receive_quality(
                                    publication,
                                    focused.as_deref() == Some(key.as_str()),
                                ),
                                _ => {}
                            }
                        }
                    }
                    Some(false) => {
                        if publication.is_subscribed() {
                            // Marks BEFORE the request: the TrackUnsubscribed
                            // may be dispatched before the loop takes over
                            // again.
                            self.mark_suspended_unsubscribe(&key);
                            publication.set_subscribed(false);
                        }
                    }
                    None => {}
                }
            }
        }
        // The catalogue is published before the suspension events: when the UI
        // receives `VideoSuspended`, `video_streams` already says `receiving:
        // false` and keeps the entry.
        let suspended_now: HashSet<String> = streams
            .iter()
            .filter(|stream| !stream.receiving)
            .map(|stream| stream.key.clone())
            .collect();
        self.change(|state| state.video_streams = streams).await;
        let to_announce: Vec<String> = {
            let mut announced = self.video_suspended.lock_or_recover();
            let mut to_announce = Vec::new();
            for key in &suspended_now {
                if announced.insert(key.clone()) {
                    to_announce.push(key.clone());
                }
            }
            announced.retain(|key| suspended_now.contains(key));
            to_announce
        };
        for key in to_announce {
            self.emit(VoiceEvent::VideoSuspended(key)).await;
        }
        for command in plan {
            match command {
                SubscriptionCommand::Unsubscribe { key } => {
                    videos.remove(&key);
                    self.frames.remove(&key);
                    if !self.video_listed(&key) {
                        self.emit(VoiceEvent::RemoveVideo(key)).await;
                    }
                }
                SubscriptionCommand::Subscribe { key, focus } => {
                    self.take_suspended_unsubscribe(&key);
                    let mut found = false;
                    for participant in room.remote_participants().values() {
                        let identity = participant.identity().to_string();
                        for publication in participant.track_publications().values() {
                            if publication.kind() != TrackKind::Video {
                                continue;
                            }
                            if video_key(&identity, publication.source()) != key {
                                continue;
                            }
                            if !self.video_sid_is_current(&key, &publication.sid().to_string()) {
                                continue;
                            }
                            let remote = publication;
                            found = true;
                            if !subscribe_requested.contains(&key) {
                                remote.set_subscribed(true);
                            }
                            match remote.source() {
                                TrackSource::Camera => Self::apply_camera_receive_quality(remote),
                                TrackSource::Screenshare => {
                                    Self::apply_screen_receive_quality(remote, focus)
                                }
                                _ => {}
                            }
                            if let Some(RemoteTrack::Video(track)) = remote.track()
                                && !videos.contains(&key) {
                                    let flag = Arc::new(AtomicBool::new(focus));
                                    let handle = self.video_pump(
                                        key.clone(),
                                        track.rtc_track(),
                                        flag.clone(),
                                    );
                                    videos.insert(key.clone(), handle, flag);
                                    // Share only: each new pump arms the
                                    // watchdog (again) on its current SID.
                                    if !key.starts_with("camera:") {
                                        self.video_watchdog
                                            .lock_or_recover()
                                            .watch(
                                                &key,
                                                &remote.sid().to_string(),
                                                Instant::now(),
                                            );
                                    }
                                }
                        }
                    }
                    if !found {
                        log::info!(
                            "[Sion][voix] flux {key} admis sans publication courante : la pompe attend TrackSubscribed"
                        );
                    }
                }
            }
        }
        // The focus may change without changing the admitted set: the pump
        // reads this flag at each frame to choose its 1080p/1440p limit, and
        // the layer requested from the SFU follows the change of focus without
        // restarting the pump.
        for key in videos.keys() {
            let now_focus = focused.as_deref() == Some(key.as_str());
            if videos.set_focus(&key, now_focus) {
                self.apply_receive_quality(room, &key, now_focus);
            }
        }
    }

    /// Current video publication of a watched key: same key and same SID as the
    /// catalogue. `None` when the track disappeared or was replaced.
    fn video_publication_for(&self, room: &Room, key: &str) -> Option<RemoteTrackPublication> {
        for participant in room.remote_participants().values() {
            let identity = participant.identity().to_string();
            for publication in participant.track_publications().values() {
                if publication.kind() != TrackKind::Video
                    || video_key(&identity, publication.source()) != key
                {
                    continue;
                }
                if self.video_sid_is_current(key, &publication.sid().to_string()) {
                    return Some(publication.clone());
                }
            }
        }
        None
    }

    /// Video `InboundRtp` of the statistics of a track, if any: the one whose
    /// `kind` is `video`, otherwise the first incoming one.
    fn inbound_video_stats(stats: &[RtcStats]) -> Option<&InboundRtpStats> {
        let mut premier = None;
        for stats in stats {
            if let RtcStats::InboundRtp(inbound) = stats {
                if inbound.stream.kind == "video" {
                    return Some(inbound);
                }
                premier.get_or_insert(inbound);
            }
        }
        premier
    }

    /// Text of a statistics field; `?` when it is missing rather than an
    /// invented value.
    fn stat_text(
        inbound: Option<&InboundRtpStats>,
        champ: impl FnOnce(&InboundRtpStats) -> String,
    ) -> String {
        inbound.map_or_else(|| "?".to_owned(), champ)
    }

    /// Poll of the watchdog of the shares: updates the eligibility of each
    /// watched key, then runs its decisions. The lock of the watchdog is never
    /// held during an `.await`.
    async fn check_video_stalls(&self, room: &Room, videos: &mut VideoTasks) {
        let now = Instant::now();
        // "Hidden" intention on the GPUI side: `is_enabled()` is false without
        // a track after this client's unsubscription, as long as the pump is
        // not back.
        let masquees = self.hidden_videos.lock_or_recover().clone();
        let actions = {
            let mut watchdog = self.video_watchdog.lock_or_recover();
            for key in watchdog.keys() {
                let publication = self.video_publication_for(room, &key);
                // No pump left outside a recovery, or no current publication
                // left: this key has nothing left to watch.
                if (!videos.contains(&key) && !watchdog.is_recovering(&key))
                    || publication.is_none()
                {
                    watchdog.forget(&key);
                    continue;
                }
                let eligible = publication.as_ref().is_some_and(|publication| {
                    !masquees.contains(&key) && !publication.is_muted()
                });
                watchdog.set_eligible(&key, eligible, now);
            }
            watchdog.poll(now)
        };
        for action in actions {
            match action {
                StallAction::Unsubscribe {
                    key,
                    attempt,
                    silent_for,
                } => {
                    let publication = self.video_publication_for(room, &key);
                    let stats = match publication
                        .as_ref()
                        .and_then(|publication| publication.track())
                    {
                        Some(RemoteTrack::Video(track)) => {
                            match tokio::time::timeout(Duration::from_secs(1), track.get_stats())
                                .await
                            {
                                Ok(Ok(stats)) => Some(stats),
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    let inbound = stats.as_deref().and_then(Self::inbound_video_stats);
                    let decoded =
                        Self::stat_text(inbound, |s| s.inbound.frames_decoded.to_string());
                    let clefs =
                        Self::stat_text(inbound, |s| s.inbound.key_frames_decoded.to_string());
                    let perdus = Self::stat_text(inbound, |s| s.received.packets_lost.to_string());
                    let nack = Self::stat_text(inbound, |s| s.inbound.nack_count.to_string());
                    let pli = Self::stat_text(inbound, |s| s.inbound.pli_count.to_string());
                    let gels = Self::stat_text(inbound, |s| s.inbound.freeze_count.to_string());
                    let octets = Self::stat_text(inbound, |s| s.inbound.bytes_received.to_string());
                    log::warn!(
                        "[Sion][partage] réception figée de {key} : aucune image depuis {:.0} s (reprise {attempt}) ; décodées={decoded} clés={clefs} perdus={perdus} nack={nack} pli={pli} gels={gels} octets={octets}",
                        silent_for.as_secs_f32()
                    );
                    // The tile keeps its last picture: neither `frames.remove`,
                    // nor `video_remove`, nor a UI event.
                    self.mark_suspended_unsubscribe(&key);
                    if let Some(publication) = &publication {
                        publication.set_subscribed(false);
                    }
                    videos.remove(&key);
                }
                StallAction::Resubscribe { key, attempt } => {
                    log::info!("[Sion][partage] réabonnement de {key} (reprise {attempt})");
                    // The authoritative loop subscribes the key again when it
                    // is still admitted; `TrackSubscribed` creates the pump
                    // again and arms the watchdog through the `Subscribe`
                    // branch of `reconcile_videos`.
                    self.reconcile_videos(room, videos).await;
                }
                StallAction::Rate {
                    key,
                    frames,
                    per_second,
                } => {
                    log::info!(
                        "[Sion][partage] réception {key} : {per_second:.1} im/s ({frames} images en 30 s)"
                    );
                    // WebRTC detail outside the event loop: the collection must
                    // not delay the other events.
                    if let Some(RemoteTrack::Video(track)) = self
                        .video_publication_for(room, &key)
                        .and_then(|publication| publication.track())
                    {
                        self.runtime.spawn(async move {
                            if let Ok(Ok(stats)) =
                                tokio::time::timeout(Duration::from_secs(2), track.get_stats()).await
                            {
                                crate::video_stats::journaliser_reception(
                                    &key,
                                    &stats,
                                    Instant::now(),
                                );
                            }
                        });
                    }
                }
            }
        }
    }

    /// Report of the sent videos (screen share, camera), one line per track
    /// every 30 s: `video_stats` says what limits the sender.
    fn log_video_send_stats(&self, room: &Room) {
        for publication in room.local_participant().track_publications().into_values() {
            let source = match publication.source() {
                TrackSource::Screenshare => "écran",
                TrackSource::Camera => "caméra",
                _ => continue,
            };
            let Some(LocalTrack::Video(track)) = publication.track() else {
                continue;
            };
            let cle = String::from(publication.sid());
            self.runtime.spawn(async move {
                if let Ok(Ok(stats)) =
                    tokio::time::timeout(Duration::from_secs(2), track.get_stats()).await
                {
                    crate::video_stats::journaliser_envoi(&cle, source, &stats, Instant::now());
                }
            });
        }
    }

    /// Applies the reception layer of a key already admitted again (change of
    /// focus, promotion). No effect on the audio.
    fn apply_receive_quality(&self, room: &Room, key: &str, focus: bool) {
        for participant in room.remote_participants().values() {
            let identity = participant.identity().to_string();
            for publication in participant.track_publications().values() {
                if publication.kind() != TrackKind::Video
                    || video_key(&identity, publication.source()) != key
                {
                    continue;
                }
                let remote = publication;
                match remote.source() {
                    TrackSource::Camera => Self::apply_camera_receive_quality(remote),
                    TrackSource::Screenshare => {
                        Self::apply_screen_receive_quality(remote, focus)
                    }
                    _ => {}
                }
            }
        }
    }

    fn video_pump(
        &self,
        key: String,
        track: livekit::webrtc::video_track::RtcVideoTrack,
        focus: Arc<AtomicBool>,
    ) -> tokio::task::JoinHandle<()> {
        let mailbox = self.frames.clone();
        let net = self.net.clone();
        let watchdog = self.video_watchdog.clone();
        // Pump generation: a picture of an old subscription (same SID, same
        // key) is rejected even when it was already being converted.
        let token = mailbox.begin_stream(&key);
        let camera = key.starts_with("camera:");
        self.runtime.spawn(async move {
            use livekit::webrtc::video_frame::{
                VideoBuffer, VideoFormatType, native::VideoFrameBufferExt,
            };
            let mut stream = livekit::webrtc::video_stream::native::NativeVideoStream::new(track);
            while let Some(frame) = stream.next().await {
                if !mailbox.is_current(&key, token) {
                    break;
                }
                // Share only: each received picture pushes the delay of the
                // watchdog back. The first one after a recovery reports it.
                if !camera
                    && let Some(reprises) = watchdog
                        .lock_or_recover()
                        .frame(&key, Instant::now())
                    {
                        log::info!(
                            "[Sion][partage] réception de {key} rétablie après {reprises} reprise(s)"
                        );
                    }
                let mut buffer = frame.buffer.to_i420();
                let (mut width, mut height) = (buffer.width(), buffer.height());
                if width == 0 || height == 0 || width > 16384 || height > 16384 {
                    continue;
                }
                // A 300 px tile does not need 4K; a focused share does. The
                // limit follows the focus (or the existing full screen) without
                // restarting the pump; it stays bounded to 2560×1440, never
                // "unlimited native".
                let natif = focus.load(Ordering::Acquire)
                    || net
                        .lock_or_recover()
                        .contains(&key);
                let (plafond_l, plafond_h) = if camera {
                    (
                        crate::video_budget::CAMERA_FRAME.0 as f32,
                        crate::video_budget::CAMERA_FRAME.1 as f32,
                    )
                } else if natif {
                    (
                        crate::video_budget::SCREEN_FOCUS.0 as f32,
                        crate::video_budget::SCREEN_FOCUS.1 as f32,
                    )
                } else {
                    (
                        crate::video_budget::SCREEN_VIGNETTE.0 as f32,
                        crate::video_budget::SCREEN_VIGNETTE.1 as f32,
                    )
                };
                let scale = (plafond_l / width as f32)
                    .min(plafond_h / height as f32)
                    .min(1.);
                if scale < 1. {
                    width = ((width as f32 * scale) as u32 / 2 * 2).max(2);
                    height = ((height as f32 * scale) as u32 / 2 * 2).max(2);
                    buffer = buffer.scale(width as i32, height as i32);
                }
                let mut bytes = vec![0; width as usize * height as usize * 4];
                buffer.to_argb(
                    VideoFormatType::ARGB,
                    &mut bytes,
                    width * 4,
                    width as i32,
                    height as i32,
                );
                if let Some(image) = image::RgbaImage::from_raw(width, height, bytes) {
                    // The byte budget may refuse a frame: the previous one is
                    // kept rather than evicting another stream.
                    let _ = mailbox.push_current(
                        &key,
                        token,
                        Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
                    );
                }
            }
        })
    }

    /// A click on "share the screen": stop a share, cancel a start in progress,
    /// or start the capture. The Wayland screen picker may block for 60 s: it
    /// runs outside the session lock, and the lock is only taken again to
    /// publish. Mute/Deafen/Leave never wait for it.
    async fn toggle_share(self: &Arc<Self>) -> Result<()> {
        let start = {
            let mut guard = self.session.lock().await;
            let session = guard
                .as_mut()
                .context(t("gpui.ui.join_a_voice_channel_before_sharing_your_screen"))?;
            let starting = self.state.lock_or_recover().share_starting;
            match share_intent(starting, session.capture.is_some()) {
                ShareIntent::Start => true,
                ShareIntent::Cancel => {
                    // Invalidates the start in progress: the capture task will
                    // see the changed token and will throw its capturer away
                    // without publishing.
                    self.share_attempt.fetch_add(1, Ordering::AcqRel);
                    self.change(close_share).await;
                    log::info!("[Sion][partage] démarrage annulé avant publication");
                    self.sync_cursor_overlay();
                    false
                }
                ShareIntent::Stop => {
                    let mut capture = session.capture.take().expect("capture présente");
                    capture.stop.store(true, Ordering::Release);
                    if let Some(sid) = &capture.sid {
                        session
                            .room
                            .local_participant()
                            .unpublish_track(sid)
                            .await?;
                    }
                    if let Some(sid) = capture.audio_sid.take() {
                        let _ = session.room.local_participant().unpublish_track(&sid).await;
                        let _ =
                            tokio::task::spawn_blocking(crate::system_audio::system_audio_stop)
                                .await;
                    }
                    self.change(close_share).await;
                    // No share left: the overlay of the cursors has no reason
                    // to exist (no permanent window).
                    self.sync_cursor_overlay();
                    false
                }
            }
        };
        if start {
            let token = self.share_attempt.fetch_add(1, Ordering::AcqRel) + 1;
            self.change(|state| state.share_starting = true).await;
            self.begin_share_start(token);
        }
        Ok(())
    }

    /// Prepares the capture outside the session lock (creation of the capturer,
    /// enumeration of the sources, Wayland picker), then publishes the track.
    fn begin_share_start(self: &Arc<Self>, token: u64) {
        let service = Arc::clone(self);
        self.runtime.spawn(async move {
            if let Err(error) = service.start_share_capture(token).await {
                log::warn!("[Sion][partage] démarrage impossible : {error}");
                service.abandon_share_start(token).await;
                service
                    .emit(VoiceEvent::Error(crate::i18n::args(
                        "gpui.ui.share_failed",
                        &[("error", error)],
                    )))
                    .await;
            }
        });
    }

    /// Start task: no session lock held during the portal. The `share_attempt`
    /// token invalidates the work in progress when the user clicks again or
    /// leaves the call in the meantime.
    async fn start_share_capture(self: &Arc<Self>, token: u64) -> Result<(), String> {
        let capture = {
            let preferences = self.preferences.lock_or_recover();
            partage_capture_prefs(&preferences)
        };
        let PartageCapturePrefs {
            quality_mode,
            resolution,
            framerate,
            codec: codec_pref,
            with_audio,
            include_cursor,
            source_index,
        } = capture.clone();
        let config = screenshare_config_for(&quality_mode, resolution, framerate)?;
        let codec = resolve_share_codec(&codec_pref, false);
        if codec_pref == "av1" {
            log::info!(
                "[Sion][partage] AV1 demandé sans capacités confirmées chez les pairs, repli {codec}"
            );
        }
        log::info!(
            "[Sion][partage] démarrage : mode={quality_mode} plafond={}x{} cadence={} débit={} codec={codec}",
            config.max_width,
            config.max_height,
            config.framerate,
            config.max_bitrate
        );
        let hardware = self.hardware_share_encoder(codec, config).await?;
        // The ScreenCast portal sets the second half of its D-Bus subscriptions
        // on the global GLib context: without a loop, GPUI never gets the
        // answer of the picker. The loop must run before `DesktopCapturer::new`
        // (possible creation of the session bus).
        #[cfg(target_os = "linux")]
        crate::portal_glib::ensure();
        let setup = tokio::task::spawn_blocking(move || {
            prepare_share_capture(config, include_cursor, source_index)
        })
                .await
                .map_err(|error| format!("tâche de capture: {error}"))??;
        if self.share_attempt.load(Ordering::Acquire) != token {
            log::info!("[Sion][partage] démarrage annulé pendant la sélection d'écran");
            return Ok(());
        }
        let mut guard = self.session.lock().await;
        if self.share_attempt.load(Ordering::Acquire) != token {
            log::info!("[Sion][partage] démarrage annulé avant publication");
            return Ok(());
        }
        let session = guard.as_mut().ok_or_else(|| {
            t("gpui.ui.join_a_voice_channel_before_sharing_your_screen").to_string()
        })?;
        // The Wayland picker only opens at the first picture: nothing is
        // published, neither video nor audio, as long as the user did not
        // choose their screen. The publication is deferred until
        // `ShareFirstFrame`, so no peer sees a ghost share.
        let stop = Arc::new(AtomicBool::new(false));
        let id = uuid::Uuid::new_v4();
        let limits = ShareLimits::new(config);
        let video_handle = setup.video.clone();
        session.capture = Some(Capture {
            stop: Arc::clone(&stop),
            sid: None,
            audio_sid: None,
            pending: Some(PendingPublish {
                config,
                codec,
                hardware,
                with_audio,
            }),
            id,
            video: video_handle,
            limits: Arc::clone(&limits),
            applied: capture,
        });
        let service = Arc::downgrade(self);
        let capture_spawn = std::thread::Builder::new()
            .name("sion-gpui-capture".into())
            .spawn(move || {
                run_local_share_capture(
                    setup.capturer,
                    setup.egl,
                    setup.source,
                    setup.video,
                    stop,
                    limits,
                    service,
                    id,
                );
            });
        if let Err(error) = capture_spawn {
            // Never leave a waiting capture without a capture thread.
            if let Some(mut capture) = session.capture.take() {
                capture.stop.store(true, Ordering::Release);
                if let Some(sid) = capture.sid.as_ref() {
                    let _ = session.room.local_participant().unpublish_track(sid).await;
                }
                if capture.audio_sid.take().is_some() {
                    let _ =
                        tokio::task::spawn_blocking(crate::system_audio::system_audio_stop).await;
                }
            }
            self.change(close_share).await;
            self.sync_cursor_overlay();
            return Err(format!("fil de capture: {error}"));
        }
        // No track published: the state stays "starting" (sharing = false) so
        // that a second click stops the waiting capture. The toggle under the
        // lock keeps a late "sharing = true" from overwriting this stop.
        self.change(|state| {
            state.share_starting = true;
            state.sharing = false;
        })
        .await;
        log::info!(
            "[Sion][partage] capture lancée, en attente du choix de l'écran (première image)"
        );
        Ok(())
    }

    /// First picture received: the screen picker answered (the Wayland portal
    /// only shows it at this point). Publishes the video track with the chosen
    /// settings, then the sound of the share, and moves the state to "sharing".
    /// An outdated command (capture stopped, replaced or already published) is
    /// ignored.
    async fn publish_share_after_first_frame(self: &Arc<Self>, id: uuid::Uuid) -> Result<()> {
        let mut guard = self.session.lock().await;
        let Some(session) = guard.as_mut() else {
            return Ok(());
        };
        // The capture leaves the field while it is published: `&session.room`
        // and `&mut capture` can then be borrowed together (like
        // `apply_share`).
        let Some(mut capture) = session.capture.take() else {
            return Ok(());
        };
        if capture.id != id {
            session.capture = Some(capture);
            return Ok(());
        }
        let Some(pending) = capture.pending.take() else {
            session.capture = Some(capture);
            return Ok(());
        };
        use livekit::webrtc::video_source::RtcVideoSource;
        let track = LocalVideoTrack::create_video_track(
            "screen-share",
            RtcVideoSource::Native(capture.video.clone()),
        );
        let publication = session
            .room
            .local_participant()
            .publish_track(
                LocalTrack::Video(track),
                screenshare_publish_options_for(
                    pending.config.max_bitrate,
                    pending.config.framerate,
                    pending.codec,
                    pending.hardware,
                ),
            )
            .await;
        let publication = match publication {
            Ok(publication) => publication,
            Err(error) => {
                capture.stop.store(true, Ordering::Release);
                drop(guard);
                self.change(close_share).await;
                self.sync_cursor_overlay();
                anyhow::bail!(crate::i18n::args(
                    "gpui.ui.share_failed",
                    &[("error", format!("publication de la piste : {error}"))],
                ));
            }
        };
        capture.sid = Some(publication.sid());
        let mut audio_missing = false;
        if pending.with_audio {
            match self
                .start_share_audio(&session.room, Arc::clone(&capture.stop))
                .await
            {
                Ok(sid) => capture.audio_sid = Some(sid),
                Err(error) => {
                    audio_missing = true;
                    self.emit(VoiceEvent::Error(crate::i18n::args(
                        "gpui.shareAudioUnavailable",
                        &[("error", error.to_string())],
                    )))
                    .await;
                }
            }
        }
        session.capture = Some(capture);
        self.change(|state| {
            state.share_starting = false;
            state.sharing = true;
            state.share_audio_missing = audio_missing;
        })
        .await;
        // Overlay of the cursors of the viewers: created with the share.
        self.sync_cursor_overlay();
        log::info!("[Sion][partage] écran choisi : première image reçue, piste publiée");
        Ok(())
    }

    /// "Apply" of the options window, during a share. The sound and the overlay
    /// of the cursors require no new capture; a different quality, codec,
    /// resolution or frame rate publishes the video track again on the SAME
    /// source (cloned `NativeVideoSource`), so without opening the screen
    /// picker.
    async fn apply_share(self: &Arc<Self>) -> Result<()> {
        let next = {
            let preferences = self.preferences.lock_or_recover();
            partage_capture_prefs(&preferences)
        };
        let mut guard = self.session.lock().await;
        let Some(session) = guard.as_mut() else {
            return Ok(());
        };
        let Some(mut capture) = session.capture.take() else {
            return Ok(());
        };
        let decision = share_apply_decision(&capture.applied, &next);
        log::info!(
            "[Sion][partage] application en cours de partage : {decision:?} (mode={} résolution={} cadence={} codec={} son={})",
            next.quality_mode,
            next.resolution,
            next.framerate,
            next.codec,
            next.with_audio
        );
        if capture.pending.is_some() && decision != ShareApply::Restart {
            // Nothing is published yet: the settings chosen before the first
            // picture apply to the publication, without opening a picker nor
            // publishing a track again.
            if let Ok(config) =
                screenshare_config_for(&next.quality_mode, next.resolution, next.framerate)
            {
                capture.limits.update(config);
                if let Some(pending) = capture.pending.as_mut() {
                    pending.config = config;
                    pending.codec = resolve_share_codec(&next.codec, false);
                    pending.with_audio = next.with_audio;
                }
            }
            capture.applied = next;
            log::info!(
                "[Sion][partage] options appliquées avant le choix de l'écran : prises en compte à la publication"
            );
            session.capture = Some(capture);
            return Ok(());
        }
        let mut audio_missing = next.with_audio && capture.audio_sid.is_none();
        let mut failure: Option<String> = None;
        let mut restart = false;
        match decision {
            ShareApply::Nothing => {}
            ShareApply::Live => {
                audio_missing = self
                    .set_share_audio_live(&session.room, &mut capture, next.with_audio)
                    .await;
                capture.applied = next.clone();
            }
            ShareApply::Restart => {
                // The screen changed: the source is not replaced on the same
                // capture, it is stopped cleanly and a new capture opens.
                capture.stop.store(true, Ordering::Release);
                if let Some(sid) = capture.sid.take() {
                    let _ = session.room.local_participant().unpublish_track(&sid).await;
                }
                if capture.audio_sid.take().is_some() {
                    let _ =
                        tokio::task::spawn_blocking(crate::system_audio::system_audio_stop).await;
                }
                audio_missing = false;
                restart = true;
            }
            ShareApply::Republish => {
                match self
                    .republish_share_video(&session.room, &capture, &next)
                    .await
                {
                    Ok(sid) => {
                        if let Ok(config) = screenshare_config_for(
                            &next.quality_mode,
                            next.resolution,
                            next.framerate,
                        ) {
                            capture.limits.update(config);
                        }
                        let previous = capture.sid.replace(sid);
                        if let Some(previous) = previous
                            && let Err(error) = session
                                .room
                                .local_participant()
                                .unpublish_track(&previous)
                                .await
                            {
                                log::warn!(
                                    "[Sion][partage] ancienne piste non dépubliée : {error}"
                                );
                            }
                        if capture.applied.with_audio != next.with_audio {
                            audio_missing = self
                                .set_share_audio_live(
                                    &session.room,
                                    &mut capture,
                                    next.with_audio,
                                )
                                .await;
                        }
                        capture.applied = next.clone();
                    }
                    Err(error) => {
                        // The track in progress stays published: a refused
                        // codec must not cut the user's share.
                        log::warn!("[Sion][partage] republication impossible : {error}");
                        failure = Some(error);
                    }
                }
            }
        }
        if restart {
            // Capture already stopped and unpublished: the restart opens a new
            // one on the chosen screen.
            session.capture = None;
        } else {
            session.capture = Some(capture);
        }
        drop(guard);
        self.change(|state| state.share_audio_missing = audio_missing)
            .await;
        self.sync_cursor_overlay();
        if restart {
            let token = self.share_attempt.fetch_add(1, Ordering::AcqRel) + 1;
            self.change(|state| {
                state.share_starting = true;
                state.sharing = false;
            })
            .await;
            self.begin_share_start(token);
            return Ok(());
        }
        if let Some(error) = failure {
            anyhow::bail!(error);
        }
        Ok(())
    }

    /// Whether a share may use the hardware encoder, telling the user when it
    /// has to fall back to software. VAAPI/H264 can crash the Mesa driver
    /// (docs/incident-vaapi-partage-2026-11-14.md): the probe runs in a child
    /// process, so that a crash does not end the call.
    async fn hardware_share_encoder(
        &self,
        codec: &str,
        config: crate::screenshare_options::ScreenShareConfig,
    ) -> std::result::Result<bool, String> {
        if codec != "h264" {
            return Ok(true);
        }
        let decision = tokio::task::spawn_blocking(move || {
            crate::vaapi_probe::decide_hardware_share(config.max_width, config.max_height)
        })
        .await
        .map_err(|error| format!("tâche de sonde VAAPI: {error}"))?;
        if decision.notify {
            self.emit(VoiceEvent::Error(
                t("gpui.ui.share_hardware_encoder_refused").to_string(),
            ))
            .await;
        }
        Ok(decision.hardware)
    }

    /// Publishes the video track again on the existing capture. The new track
    /// is published before the old one is unpublished: a failure leaves the
    /// share in place.
    async fn republish_share_video(
        &self,
        room: &Room,
        capture: &Capture,
        next: &PartageCapturePrefs,
    ) -> std::result::Result<TrackSid, String> {
        use livekit::webrtc::video_source::RtcVideoSource;
        let config = screenshare_config_for(&next.quality_mode, next.resolution, next.framerate)?;
        let codec = resolve_share_codec(&next.codec, false);
        let hardware = self.hardware_share_encoder(codec, config).await?;
        let track = LocalVideoTrack::create_video_track(
            "screen-share",
            RtcVideoSource::Native(capture.video.clone()),
        );
        let publication = room
            .local_participant()
            .publish_track(
                LocalTrack::Video(track),
                screenshare_publish_options_for(
                    config.max_bitrate,
                    config.framerate,
                    codec,
                    hardware,
                ),
            )
            .await
            .map_err(|error| format!("publication de la piste : {error}"))?;
        log::info!(
            "[Sion][partage] piste republiée sans nouveau sélecteur : {}x{} cadence={} débit={} codec={codec} matériel={hardware}",
            config.max_width,
            config.max_height,
            config.framerate,
            config.max_bitrate
        );
        Ok(publication.sid())
    }

    /// Sound of the share toggled live: starts or stops the audio track without
    /// touching the video capture. Returns true when the sound was requested
    /// but could not be published ("No sound" badge).
    async fn set_share_audio_live(
        &self,
        room: &Room,
        capture: &mut Capture,
        enabled: bool,
    ) -> bool {
        let missing = match (enabled, capture.audio_sid.is_some()) {
            (true, false) => {
                match self
                    .start_share_audio(room, Arc::clone(&capture.stop))
                    .await
                {
                    Ok(sid) => {
                        capture.audio_sid = Some(sid);
                        false
                    }
                    Err(error) => {
                        self.emit(VoiceEvent::Error(crate::i18n::args(
                            "gpui.shareAudioUnavailable",
                            &[("error", error.to_string())],
                        )))
                        .await;
                        true
                    }
                }
            }
            (false, true) => {
                if let Some(sid) = capture.audio_sid.take() {
                    let _ = room.local_participant().unpublish_track(&sid).await;
                    let _ =
                        tokio::task::spawn_blocking(crate::system_audio::system_audio_stop).await;
                }
                false
            }
            _ => false,
        };
        if !missing {
            // The sound of the share is published (or no longer requested): the
            // "No sound" badge goes at once, without waiting for the end of
            // `apply_share`.
            self.change(|state| state.share_audio_missing = false)
                .await;
        }
        missing
    }

    async fn abandon_share_start(&self, token: u64) {
        if self.share_attempt.load(Ordering::Acquire) != token {
            return;
        }
        self.change(close_share).await;
    }

    async fn start_share_audio(&self, room: &Room, stop: Arc<AtomicBool>) -> Result<TrackSid> {
        use livekit::webrtc::audio_source::{
            AudioSourceOptions, RtcAudioSource, native::NativeAudioSource,
        };
        tokio::task::spawn_blocking(|| crate::system_audio::system_audio_start(None))
            .await?
            .map_err(anyhow::Error::msg)?;
        let result = async {
            let receiver = crate::system_audio::system_audio_subscribe()
                .context(t("gpui.ui.system_audio_capture_is_not_supported"))?;
            let source = NativeAudioSource::new(
                AudioSourceOptions {
                    echo_cancellation: false,
                    noise_suppression: false,
                    auto_gain_control: false,
                },
                48000,
                1,
                100,
            );
            let track = LocalAudioTrack::create_audio_track(
                "screen-share-audio",
                RtcAudioSource::Native(source.clone()),
            );
            let publication = room
                .local_participant()
                .publish_track(
                    LocalTrack::Audio(track),
                    TrackPublishOptions {
                        source: TrackSource::ScreenshareAudio,
                        dtx: false,
                        red: false,
                        ..Default::default()
                    },
                )
                .await?;
            let runtime = self.runtime.handle().clone();
            std::thread::Builder::new()
                .name("sion-gpui-share-audio".into())
                .spawn(move || {
                    while !stop.load(Ordering::Acquire) {
                        let bytes = match receiver.recv_timeout(Duration::from_millis(50)) {
                            Ok(bytes) => bytes,
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(_) => break,
                        };
                        if bytes.len() < 3840 {
                            continue;
                        }
                        let data = bytes[..3840]
                            .chunks_exact(4)
                            .map(|chunk| {
                                (f32::from_le_bytes(chunk.try_into().unwrap()).clamp(-1., 1.)
                                    * 32767.) as i16
                            })
                            .collect::<Vec<_>>();
                        let frame = livekit::webrtc::audio_frame::AudioFrame {
                            data: std::borrow::Cow::Owned(data),
                            sample_rate: 48000,
                            num_channels: 1,
                            samples_per_channel: 960,
                        };
                        if runtime.block_on(source.capture_frame(&frame)).is_err() {
                            break;
                        }
                    }
                })?;
            Ok::<_, anyhow::Error>(publication.sid())
        }
        .await;
        if result.is_err() {
            let _ = tokio::task::spawn_blocking(crate::system_audio::system_audio_stop).await;
        }
        result
    }

    fn camera_status(&self) -> crate::camera_state::CameraStatus {
        self.camera.lock_or_recover().status().clone()
    }

    /// A camera frame can only be painted when its track is the current one and
    /// not muted. The screen shares do not go through this guard.
    pub fn camera_frame_allowed(&self, key: &str) -> bool {
        self.camera_tracks.lock_or_recover().is_active(key)
    }

    /// Graphical fixture: installs the state of a remote camera without a
    /// LiveKit call. Only exists in the development binary.
    #[cfg(debug_assertions)]
    pub fn preview_camera_track(&self, key: &str, sid: &str, active: bool) {
        self.camera_tracks
            .lock_or_recover()
            .preview_set(key, sid, active);
    }

    /// Harness: replaces the admission with a controlled budget and a given
    /// catalogue, then starts again from an empty transport. The room is set so
    /// that `set_video_view` (production path of the UI) is accepted.
    #[cfg(debug_assertions)]
    pub fn preview_video_reset(&self, room: &str, budget: u64, streams: Vec<(String, bool)>) {
        self.state
            .lock_or_recover()
            .room = Some(room.to_owned());
        let mut video = self.video.lock_or_recover();
        *video = VideoAdmission::with_budget(budget);
        video.replace_catalog(streams);
        *self.preview_transport.lock_or_recover() = Vec::new();
        *self.preview_last_plan.lock_or_recover() = Vec::new();
    }

    /// Harness: computes the real plan from the fake transport and applies it
    /// to this transport. No SFU call: only the sequence of commands and the
    /// admission snapshot are exercised.
    #[cfg(debug_assertions)]
    pub fn preview_video_step(&self) -> (Vec<StreamInfo>, Vec<SubscriptionCommand>) {
        let video = self.video.lock_or_recover();
        let mut transport = self.preview_transport.lock_or_recover();
        let plan = video.plan(&transport);
        for command in &plan {
            match command {
                SubscriptionCommand::Unsubscribe { key } => {
                    transport.retain(|active| active != key);
                }
                SubscriptionCommand::Subscribe { key, .. } => {
                    if !transport.iter().any(|active| active == key) {
                        transport.push(key.clone());
                    }
                }
            }
        }
        if !plan.is_empty() {
            *self.preview_last_plan.lock_or_recover() = plan.clone();
        }
        (video.snapshot(), plan)
    }

    /// Harness: effective budget of the admission.
    #[cfg(debug_assertions)]
    pub fn preview_video_budget(&self) -> u64 {
        self.video.lock_or_recover().budget()
    }

    /// Harness: transport and last plan, for the JSON report.
    #[cfg(debug_assertions)]
    pub fn preview_video_state(&self) -> (Vec<String>, Vec<SubscriptionCommand>) {
        (
            self.preview_transport.lock_or_recover().clone(),
            self.preview_last_plan.lock_or_recover().clone(),
        )
    }

    fn camera_track(&self, key: &str, sid: &str, active: bool) -> crate::camera_reception::CameraUpdate {
        self.camera_tracks
            .lock_or_recover()
            .subscribed(key, sid, active)
    }

    fn camera_muted(&self, key: &str, sid: &str) -> crate::camera_reception::CameraUpdate {
        self.camera_tracks.lock_or_recover().muted(key, sid)
    }

    fn camera_unmuted(&self, key: &str, sid: &str) -> crate::camera_reception::CameraUpdate {
        self.camera_tracks.lock_or_recover().unmuted(key, sid)
    }

    fn camera_unsubscribed(&self, key: &str, sid: &str) -> crate::camera_reception::CameraUpdate {
        self.camera_tracks.lock_or_recover().unsubscribed(key, sid)
    }

    fn forget_camera_track(&self, key: &str) {
        self.camera_tracks.lock_or_recover().forget(key);
    }

    /// Reception quality: a remote simulcast camera stays in the medium 640×360
    /// layer, even in a large mode. No quality call on a non-simulcast track
    /// (the SDK would select a missing layer).
    fn apply_camera_receive_quality(publication: &RemoteTrackPublication) {
        if publication.simulcasted() {
            publication.set_video_quality(VideoQuality::Medium);
            publication.update_video_dimensions(TrackDimension(640, 360));
        }
    }

    /// High layer for a share. The budget bounds the requested definition:
    /// 1920×1080 for a thumbnail, 2560×1440 for the focused stream (full
    /// screen/PiP), without an unlimited admission.
    fn apply_screen_receive_quality(publication: &RemoteTrackPublication, focus: bool) {
        if publication.simulcasted() {
            publication.set_video_quality(VideoQuality::High);
            let (width, height) = if focus {
                crate::video_budget::SCREEN_FOCUS
            } else {
                crate::video_budget::SCREEN_VIGNETTE
            };
            publication.update_video_dimensions(TrackDimension(width, height));
        }
    }

    /// Opens the local public track **only** when the track is published: the
    /// post-effect pictures of the private preview are converted and pushed to
    /// `FrameMailbox` under `PREVIEW_KEY`. The consumer subscribes to the
    /// coalesced wake-up, reads a first time, then waits for each new copy; it
    /// checks again after the conversion (attempt, session, effects, slot) so
    /// that a late frame never opens the public track again.
    fn spawn_camera_loopback(self: &Arc<Self>, attempt: u64, session: u64) {
        let service = self.clone();
        self.runtime.spawn(async move {
            let mut updates = service.camera_preview_updates();
            let mut last_read = 0u64;
            let mut last_pushed = 0u64;
            loop {
                if !service.camera_attempt_is(attempt, session)
                    || !service.camera_status().published()
                {
                    break;
                }
                let Some((frame_attempt, frame)) = service.camera_preview_frame() else {
                    if updates.changed().await.is_err() {
                        break;
                    }
                    continue;
                };
                if frame_attempt != attempt {
                    break;
                }
                if frame.seq <= last_read {
                    if updates.changed().await.is_err() {
                        break;
                    }
                    continue;
                }
                last_read = frame.seq;
                let seq = frame.seq;
                let revision = frame.revision;
                let image =
                    tokio::task::spawn_blocking(move || crate::camera::preview_render_image(frame))
                        .await
                        .ok()
                        .flatten();
                if let Some(image) = image {
                    if !service.camera_attempt_is(attempt, session)
                        || !service.camera_status().published()
                    {
                        break;
                    }
                    // A reconfiguration of the effects or a more recent copy
                    // during the conversion does not make this picture
                    // obsolete: only another attempt/revision or an emptied
                    // slot disqualifies it. The slot may have moved on (source
                    // faster than the conversion) without starving the local
                    // tile.
                    if service.camera_preview_is(attempt, seq, revision, last_pushed) {
                        service.frames.push(crate::camera::PREVIEW_KEY.into(), image);
                        last_pushed = seq;
                    }
                }
                if updates.changed().await.is_err() {
                    break;
                }
            }
            log::info!(
                "[Sion][caméra] voie publique locale fermée (tentative {attempt})"
            );
        });
    }

    /// New attempt token; invalidates all the returns in flight.
    fn next_camera_attempt(&self) -> u64 {
        self.camera_attempt.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// Is the attempt still the one that can act? Checks the token, the session
    /// generation and the machine: a late result never publishes nor opens a
    /// state again.
    fn camera_attempt_is(&self, attempt: u64, session: u64) -> bool {
        self.camera_attempt.load(Ordering::Acquire) == attempt
            && self.generation.load(Ordering::Acquire) == session
            && self.camera.lock_or_recover().is_current(attempt, session)
    }

    async fn emit_camera(&self, status: crate::camera_state::CameraStatus) {
        let published = status.published();
        self.change(|state| {
            state.camera = published;
            state.camera_state = status;
        })
        .await;
    }

    /// Removes the capture and the track, without touching the machine: the
    /// caller decides whether this is a stop (Idle) or a failure (Error kept).
    /// `expected` is the token of the attempt to free: a late teardown never
    /// removes a more recent capture. Camera and Room are read under the
    /// **same** session lock, then the camera is freed outside the lock (the
    /// capture threads are joined) and the track removed as well as possible.
    async fn teardown_camera(&self, expected: Option<u64>) {
        let (camera, room) = {
            let mut guard = self.session.lock().await;
            match guard.as_mut() {
                Some(session) => {
                    let matches = session.camera.as_ref().is_some_and(|camera| {
                        expected.is_none_or(|attempt| camera.attempt == attempt)
                    });
                    let camera = if matches { session.camera.take() } else { None };
                    (camera, Some(session.room.clone()))
                }
                None => (None, None),
            }
        };
        if let Some(attempt) = expected {
            self.forget_camera_preview(attempt);
            self.signal_camera_stop(attempt);
        }
        let Some(camera) = camera else {
            self.emit(VoiceEvent::RemoveVideo(
                crate::camera::PREVIEW_KEY.into(),
            ))
            .await;
            return;
        };
        let sid = camera.sid.clone();
        let _ = tokio::task::spawn_blocking(move || drop(camera)).await;
        if let (Some(room), Some(sid)) = (room, sid) {
            let _ = tokio::time::timeout(
                Duration::from_secs(3),
                room.local_participant().unpublish_track(&sid),
            )
            .await;
        }
        // No preview picture must stay behind the closing, even when the
        // network removal failed.
        self.emit(VoiceEvent::RemoveVideo(
            crate::camera::PREVIEW_KEY.into(),
        ))
        .await;
    }

    /// Starts the attempt reserved by `camera_preview_intent`. Every check is
    /// made again after each wait: a stop or a replacement that happened during
    /// the opening of the device frees the capture instead of installing it.
    async fn camera_preview_start(
        self: &Arc<Self>,
        device: Option<String>,
        attempt: u64,
        session_generation: u64,
    ) -> Result<()> {
        if !self.camera_attempt_is(attempt, session_generation) {
            return Ok(());
        }
        {
            let guard = self.session.lock().await;
            guard.as_ref().context(t(
                "gpui.ui.join_a_voice_channel_before_enabling_the_camera",
            ))?;
        }
        // The attempt was already reserved and the old capture invalidated by
        // `camera_preview_intent` (immediate stop + teardown with a token).
        let preferences = self.preferences.lock_or_recover().clone();
        let requested = device.or_else(|| {
            (!preferences.camera_device.is_empty()).then(|| preferences.camera_device.clone())
        });
        // The effects come from the in-memory authority, never from another
        // reading of the camera preferences: an older persisted choice can no
        // longer overwrite a setting accepted after the start. The first need
        // seeds it from the preferences; the versioned applications and this
        // seeding share the same lock.
        let authority = self.camera_effects.clone();
        let control = crate::camera_effects::control();
        let prepared_effects = tokio::task::spawn_blocking(move || {
            authority
                .ensure(control.as_ref())
                .map(|effective| effective.settings)
        })
        .await;
        match prepared_effects {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                // Missing local background, etc.: the error is kept, no raw
                // capture is started as a fallback.
                if self.camera_attempt_is(attempt, session_generation) {
                    self.camera_fail(attempt, session_generation, error).await;
                }
                return Ok(());
            }
            Err(error) => {
                if self.camera_attempt_is(attempt, session_generation) {
                    self.camera_fail(attempt, session_generation, format!("Effets webcam : {error}"))
                        .await;
                }
                return Ok(());
            }
        }
        let source = NativeVideoSource::new(
            livekit::webrtc::video_source::VideoResolution {
                width: 1280,
                height: 720,
            },
            false,
        );
        let track =
            LocalVideoTrack::create_video_track("camera", livekit::webrtc::video_source::RtcVideoSource::Native(source.clone()));
        // The processing thread reports each valid copy without an asynchronous
        // lock: the UI is woken at the real rate of the source.
        let preview_wake = self.camera_preview_wake.clone();
        let notify: crate::camera::PreviewNotify = Arc::new(move || {
            preview_wake.send_modify(|version| *version = version.wrapping_add(1));
        });
        let prepared = tokio::task::spawn_blocking(move || -> Result<_> {
            let devices = crate::camera::devices().map_err(anyhow::Error::msg)?;
            let device = requested
                .and_then(|id| {
                    devices
                        .iter()
                        .find(|device| device.id == id)
                        .cloned()
                })
                .or_else(|| devices.into_iter().next())
                .context(t("camera.noDevice"))?;
            let capture = crate::camera::CameraCapture::start(device, source, notify)
                .map_err(anyhow::Error::msg)?;
            Ok((capture, track))
        })
        .await;
        let (capture, track) = match prepared {
            Ok(Ok(prepared)) => prepared,
            Ok(Err(error)) => {
                if self.camera_attempt_is(attempt, session_generation) {
                    let message = format!("{error:#}");
                    self.camera_fail(attempt, session_generation, message).await;
                }
                return Ok(());
            }
            Err(error) => {
                if self.camera_attempt_is(attempt, session_generation) {
                    self.camera_fail(attempt, session_generation, format!("{error:#}"))
                        .await;
                }
                return Ok(());
            }
        };
        if !self.camera_attempt_is(attempt, session_generation) {
            // Cancelled or replaced during the start: free the capture.
            let _ = tokio::task::spawn_blocking(move || drop(capture)).await;
            return Ok(());
        }
        let preview = capture.preview.clone();
        let stopping = capture.stopping_handle();
        let camera = Camera {
            attempt,
            session: session_generation,
            capture,
            sid: None,
            track,
        };
        let mut rejected = None;
        {
            let mut guard = self.session.lock().await;
            match guard.as_mut() {
                Some(session)
                    if self.generation.load(Ordering::Acquire) == session_generation =>
                {
                    if let Some(previous) = session.camera.replace(camera) {
                        rejected = Some(previous);
                    }
                }
                _ => rejected = Some(camera),
            }
        }
        if let Some(previous) = rejected {
            // A replaced capture may have been published in the meantime: its
            // track is removed as well as possible, then the capture is freed.
            let sid = previous.sid.clone();
            previous.capture.request_stop();
            let _ = tokio::task::spawn_blocking(move || drop(previous)).await;
            if let Some(sid) = sid {
                let room = {
                    let guard = self.session.lock().await;
                    guard.as_ref().map(|session| session.room.clone())
                };
                if let Some(room) = room {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(3),
                        room.local_participant().unpublish_track(&sid),
                    )
                    .await;
                }
            }
            return Ok(());
        }
        // Both entries are only set after the successful installation.
        *self.camera_preview.lock_or_recover() = Some((attempt, preview));
        *self.camera_stop.lock_or_recover() = Some((attempt, stopping));
        // The first copy may have been produced before the slot was installed:
        // an announcement makes it visible without waiting for the next one.
        self.notify_camera_preview();
        self.spawn_camera_monitor(attempt, session_generation);
        log::info!(
            "[Sion][caméra] aperçu privé ouvert (tentative {attempt}), rien de publié"
        );
        Ok(())
    }

    /// Probe of the current capture: publishes the "ready" state at the first
    /// usable picture, fails explicitly after 12 s without a picture or as soon
    /// as a capture/effect error appears.
    fn spawn_camera_monitor(self: &Arc<Self>, attempt: u64, session: u64) {
        let service = self.clone();
        self.runtime.spawn(async move {
            let mut not_ready_since = std::time::Instant::now();
            let mut was_ready = false;
            loop {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if !service.camera_attempt_is(attempt, session) {
                    return;
                }
                let probe = {
                    let guard = service.session.lock().await;
                    guard
                        .as_ref()
                        .and_then(|session| session.camera.as_ref())
                        .filter(|camera| camera.attempt == attempt)
                        .map(|camera| {
                            (
                                camera.capture.ready.load(Ordering::Acquire),
                                camera.capture.frames.load(Ordering::Relaxed),
                                camera
                                    .capture
                                    .error
                                    .lock_or_recover()
                                    .clone(),
                            )
                        })
                };
                let Some((ready, frames, error)) = probe else {
                    return;
                };
                if let Some(error) = error {
                    service.camera_fail(attempt, session, error).await;
                    return;
                }
                if ready {
                    was_ready = true;
                    not_ready_since = std::time::Instant::now();
                    let changed = {
                        let mut machine = service
                            .camera
                            .lock_or_recover();
                        machine.frame_ready(attempt, session)
                    };
                    if changed {
                        let status = service.camera_status();
                        service.emit_camera(status).await;
                        log::info!("[Sion][caméra] première image utilisable (tentative {attempt})");
                    }
                } else {
                    if was_ready {
                        // The effects are being prepared again (reconfiguration
                        // during a call): new bounded delay.
                        was_ready = false;
                        not_ready_since = std::time::Instant::now();
                    }
                    if not_ready_since.elapsed() >= crate::camera_state::FIRST_FRAME_TIMEOUT {
                        let message = match crate::camera_state::first_frame_wait(frames) {
                            crate::camera_state::FrameWait::NoFrame => t(
                                "gpui.ui.the_camera_did_not_provide_an_image_check_that_it_is_not_used_by_another_application",
                            ),
                            crate::camera_state::FrameWait::EffectsPending => {
                                t("camera.effects.preparing")
                            }
                        };
                        service
                            .camera_fail(attempt, session, message.to_owned())
                            .await;
                        return;
                    }
                }
            }
        });
    }

    /// Explicitly publishes the attempt that the UI saw. The `(attempt,
    /// session)` pair is checked at the entry then **read again after the
    /// network flight**: a stop, a replacement or a departure during the wait
    /// makes the track that has just succeeded be removed. The session lock
    /// never covers `publish_track`, and its wait is bounded.
    async fn camera_publish(self: &Arc<Self>, attempt: u64, session: u64) -> Result<()> {
        if self.camera_attempt.load(Ordering::Acquire) != attempt
            || self.generation.load(Ordering::Acquire) != session
        {
            // Outdated intention: no capture of this generation.
            return Ok(());
        }
        let prepared = {
            let guard = self.session.lock().await;
            let Some(session_state) = guard.as_ref() else {
                return Ok(());
            };
            let Some(camera) = session_state
                .camera
                .as_ref()
                .filter(|camera| camera.attempt == attempt && camera.session == session)
            else {
                return Ok(());
            };
            if let Some(error) = camera.capture.error.lock_or_recover().clone() {
                Some(Err(error))
            } else if !camera.capture.ready.load(Ordering::Acquire) {
                Some(Err(t("camera.waiting").to_owned()))
            } else {
                // The effect status is read again when publishing: a concurrent
                // reconfiguration that goes back to the preparation refuses.
                let (ready, error) = {
                    let control = crate::camera_effects::control();
                    let status = control.status.lock_or_recover();
                    (status.ready, status.error.clone())
                };
                match crate::camera_state::frame_decision(
                    crate::camera_effects::control().settings().enabled(),
                    ready,
                    error.as_deref(),
                ) {
                    crate::camera_state::FrameDecision::Send => {
                        Some(Ok((session_state.room.clone(), camera.track.clone())))
                    }
                    crate::camera_state::FrameDecision::EffectsFailed(error) => Some(Err(error)),
                    crate::camera_state::FrameDecision::EffectsPending => {
                        Some(Err(t("camera.effects.preparing").to_owned()))
                    }
                }
            }
        };
        let (room, track) = match prepared {
            Some(Ok(prepared)) => prepared,
            Some(Err(error)) => {
                // Refusal read before the network sending: the error belongs to
                // the attempt that the UI waits for ("Enable" made it wait). A
                // global `VoiceEvent::Error` would not free this wait; the
                // return is therefore normalised to Ready + error, which can be
                // retried, without touching the capture nor stopping the
                // preview.
                let changed = {
                    let mut machine = self.camera.lock_or_recover();
                    machine.publish_refused(attempt, session, error)
                };
                if changed {
                    self.emit_camera(self.camera_status()).await;
                }
                return Ok(());
            }
            None => return Ok(()),
        };
        match self.camera.lock_or_recover()
            .request_publish(attempt, session)
        {
            crate::camera_state::PublishRequest::Begin => {}
            crate::camera_state::PublishRequest::Already => return Ok(()),
            crate::camera_state::PublishRequest::Refused(_) => {
                anyhow::bail!(t("camera.waiting"));
            }
        }
        self.emit_camera(self.camera_status()).await;
        let publication = tokio::time::timeout(
            Duration::from_secs(10),
            room.local_participant().publish_track(
                LocalTrack::Video(track),
                camera_publish_options(),
            ),
        )
        .await;
        let publication = match publication {
            Ok(Ok(publication)) => Ok(publication),
            Ok(Err(error)) => Err(crate::i18n::args("gpui.errors.cameraFailed", &[("error", error.to_string())])),
            Err(_) => Err(crate::i18n::t("gpui.errors.cameraTimeout").to_owned()),
        };
        match publication {
            Ok(publication) => {
                let mut guard = self.session.lock().await;
                let generation = self.generation.load(Ordering::Acquire);
                let present = guard
                    .as_mut()
                    .and_then(|session_state| session_state.camera.as_mut())
                    .is_some_and(|camera| camera.attempt == attempt && camera.session == session);
                let outcome = {
                    let mut machine = self.camera.lock_or_recover();
                    machine.settle_publish(attempt, session, generation, present)
                };
                let outcome = if outcome == crate::camera_state::PublishOutcome::Install {
                    match guard
                        .as_mut()
                        .and_then(|session_state| session_state.camera.as_mut())
                        .filter(|camera| camera.attempt == attempt && camera.session == session)
                    {
                        Some(camera) => {
                            camera.sid = Some(publication.sid());
                            crate::camera_state::PublishOutcome::Install
                        }
                        None => crate::camera_state::PublishOutcome::Unpublish,
                    }
                } else {
                    outcome
                };
                drop(guard);
                if outcome == crate::camera_state::PublishOutcome::Install {
                    log::info!(
                        "[Sion][caméra] publication codec=vp8 débit=1500000 fps=30 simulcast=true"
                    );
                    self.emit_camera(self.camera_status()).await;
                    // The track is published: the local tile can read the
                    // post-effect pictures through the public track. The task
                    // stops by itself as soon as the attempt no longer
                    // publishes; a clean stop also sends RemoveVideo.
                    self.spawn_camera_loopback(attempt, session);
                } else {
                    // Publication requested then given up (stop, replacement,
                    // departure): remove the track that has just succeeded, even
                    // when the local capture was already freed.
                    let _ = tokio::time::timeout(
                        Duration::from_secs(3),
                        room.local_participant().unpublish_track(&publication.sid()),
                    )
                    .await;
                    log::info!("[Sion][caméra] publication tardive retirée");
                }
            }
            Err(error) => {
                let changed = {
                    let mut machine = self.camera.lock_or_recover();
                    machine.publish_failed(attempt, session, error)
                };
                if changed {
                    self.emit_camera(self.camera_status()).await;
                }
            }
        }
        Ok(())
    }

    /// Explicit failure of the current capture: the state keeps the error, the
    /// camera and the track are freed, and the attempt is invalidated.
    async fn camera_fail(&self, attempt: u64, session: u64, message: String) {
        let changed = {
            let mut machine = self.camera.lock_or_recover();
            machine.fail(attempt, session, message)
        };
        if !changed {
            return;
        }
        self.next_camera_attempt();
        self.teardown_camera(Some(attempt)).await;
        let status = self.camera_status();
        log::warn!(
            "[Sion][caméra] tentative {} échouée : {}",
            status.attempt,
            status.error.as_deref().unwrap_or("?")
        );
        self.emit_camera(status).await;
    }

    async fn camera_capture_failed(self: &Arc<Self>, token: u64) -> Result<()> {
        let found = {
            let guard = self.session.lock().await;
            guard
                .as_ref()
                .and_then(|session| session.camera.as_ref())
                .filter(|camera| camera.capture.matches_token(token))
                .map(|camera| {
                    (
                        camera.attempt,
                        camera.session,
                        camera.capture.error.lock_or_recover().clone(),
                    )
                })
        };
        if let Some((attempt, session, error)) = found {
            let message = error
                .filter(|error| !error.trim().is_empty())
                .unwrap_or_else(|| t("gpui.ui.the_camera_stopped_transmitting").to_owned());
            self.camera_fail(attempt, session, message).await;
        }
        Ok(())
    }

    /// Coalesced wake-up of the private preview: the GUI subscribes to it,
    /// reads a first time with [`Self::camera_preview_frame`], then waits for
    /// `changed()`. The counter does not carry the frame; the "last copy" slot
    /// stays the only source, so a burst never creates a queue.
    pub fn camera_preview_updates(&self) -> tokio::sync::watch::Receiver<u64> {
        self.camera_preview_wake.subscribe()
    }

    /// Last usable picture of the private preview (I420, effects applied) with
    /// the token of the attempt that produced it. The UI converts it to a
    /// `RenderImage` by itself: no camera key enters `videos`, so neither the
    /// shared panel nor the PiP shows it.
    pub fn camera_preview_frame(
        &self,
    ) -> Option<(u64, crate::camera::PreviewFrame)> {
        let status = self.camera_status();
        if !status.phase.active() {
            return None;
        }
        // A reconfiguration of the effects makes the old copy unusable at once:
        // the capture thread only empties its slot at the next round, and a
        // slow camera may take time. No consumer must convert nor show a
        // picture of an outdated revision.
        let control = crate::camera_effects::control();
        if control.applying() {
            return None;
        }
        let revision = control.revision();
        let slot = self.camera_preview.lock_or_recover();
        let (attempt, frame) = slot.as_ref()?;
        if *attempt != status.attempt
            || self.camera_attempt.load(Ordering::Acquire) != *attempt
        {
            return None;
        }
        frame
            .lock_or_recover()
            .as_ref()
            .filter(|frame| frame.revision == revision)
            .cloned()
            .map(|frame| (*attempt, frame))
    }

    /// Checks, without cloning the I420 planes, that a converted copy can still
    /// be adopted: current attempt and active phase (readiness), stable effects
    /// of the same revision, slot still installed for this attempt/revision,
    /// and sequence later than `last_seq`. The sequence of the slot may have
    /// moved on: equality with the last copy of the producer is not required,
    /// otherwise a conversion slower than the source (33 ms) would be rejected
    /// at each picture.
    pub(crate) fn camera_preview_is(
        &self,
        attempt: u64,
        seq: u64,
        revision: u64,
        last_seq: u64,
    ) -> bool {
        let status = self.camera_status();
        let control = crate::camera_effects::control();
        let slot = self.camera_preview.lock_or_recover();
        let slot = slot.as_ref().and_then(|(current, frame)| {
            if *current != attempt {
                return None;
            }
            let frame = frame.lock_or_recover();
            frame.as_ref().map(|frame| crate::camera::PreviewStamp {
                attempt: *current,
                seq: frame.seq,
                revision: frame.revision,
            })
        });
        crate::camera::preview_admit(
            crate::camera::PreviewStamp {
                attempt,
                seq,
                revision,
            },
            slot,
            last_seq,
            status.attempt == attempt
                && status.phase.active()
                && self.camera_attempt.load(Ordering::Acquire) == attempt,
            control.applying(),
            control.revision(),
        )
    }

    /// Origin of a pointer that is sent. The "my mouse is shared" setting only
    /// governs the share surfaces; the PiP keeps its own option.
    fn cursor_allowed(&self, source: CursorSource) -> bool {
        source == CursorSource::Pip || self.share_cursor.load(Ordering::Acquire)
    }

    /// Applies the "my mouse is shared" setting. When turned OFF, each target
    /// already seen receives a targeted `expire`, the only possible cleaning of
    /// a remote pointer. A PiP enabled separately is not expired here, and
    /// staying OFF sends nothing more.
    pub fn set_share_cursor(self: &Arc<Self>, enabled: bool) {
        let previous = self.share_cursor.swap(enabled, Ordering::AcqRel);
        if enabled || !previous {
            return;
        }
        // The packets already queued under this generation are thrown away at
        // the last point before the publication, even when the setting is
        // turned on again at once.
        self.cursor_generation.fetch_add(1, Ordering::AcqRel);
        let pip = self.pip_cursor_targets.lock_or_recover();
        let targets: Vec<String> = {
            let mut targets = self.cursor_targets.lock_or_recover();
            let list = targets
                .iter()
                .filter(|target| !pip.contains(*target))
                .cloned()
                .collect();
            targets.clear();
            list
        };
        drop(pip);
        if targets.is_empty() {
            return;
        }
        let service = self.clone();
        self.runtime.spawn(async move {
            for target in targets {
                service
                    .emit_cursor_expire(CursorSource::Share, &target)
                    .await;
            }
        });
    }

    /// Reports that the pointer leaves the share: without it the host keeps the
    /// arrow displayed until the five second expiry. The target stays marked
    /// "already seen" so that turning the setting OFF can expire it too.
    pub fn publish_cursor_hide(self: &Arc<Self>, target: String) {
        self.hide_cursor_from(CursorSource::Share, target);
    }

    /// Same thing for the system overlay, which has its own option.
    pub fn publish_pip_cursor_hide(self: &Arc<Self>, target: String) {
        self.hide_cursor_from(CursorSource::Pip, target);
    }

    fn hide_cursor_from(self: &Arc<Self>, source: CursorSource, target: String) {
        if !self.cursor_allowed(source) {
            return;
        }
        let known = match source {
            CursorSource::Share => self.cursor_targets.lock_or_recover().contains(&target),
            CursorSource::Pip => self.pip_cursor_targets.lock_or_recover().contains(&target),
        };
        if !known {
            return;
        }
        let service = self.clone();
        self.runtime.spawn(async move {
            service.emit_cursor_expire(source, &target).await;
        });
    }

    /// Publishes the position of the local pointer over a share (`sion-cursor`
    /// channel, normalised coordinates [0, 1]). Fire and forget: a missed
    /// position is replaced by the next one.
    pub fn publish_cursor(self: &Arc<Self>, target: String, name: String, x: f32, y: f32) {
        self.publish_cursor_from(CursorSource::Share, target, name, x, y);
    }

    /// Pointer of the system overlay: its own option already applies in the PiP
    /// view, the guard of the panel must not contradict it.
    pub fn publish_pip_cursor(self: &Arc<Self>, target: String, name: String, x: f32, y: f32) {
        self.publish_cursor_from(CursorSource::Pip, target, name, x, y);
    }

    fn publish_cursor_from(
        self: &Arc<Self>,
        source: CursorSource,
        target: String,
        name: String,
        x: f32,
        y: f32,
    ) {
        if !self.cursor_allowed(source) {
            return;
        }
        // Mark it when queued: an immediate departure from the tile must still
        // be able to expire this pointer.
        self.track_cursor(source, &target);
        let generation = self.cursor_generation.load(Ordering::Acquire);
        let service = self.clone();
        self.runtime.spawn(async move {
            // First filter: an OFF that already happened at the time of the
            // spawn even avoids building the packet. The real barrier is under
            // the session lock, in `publish_cursor_packet`.
            if !cursor_emission_allowed(
                source,
                service.share_cursor.load(Ordering::Acquire),
                generation,
                service.cursor_generation.load(Ordering::Acquire),
            ) {
                return;
            }
            let payload = json!({
                "x": x,
                "y": y,
                "t": target.clone(),
                "n": name.clone(),
                "ts": std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
            });
            match service
                .publish_cursor_packet("sion-cursor", payload, source, generation)
                .await
            {
                Ok(LockedEmission::Dropped) => {
                    // Queued behind a publication: the lock was obtained after
                    // the OFF, `publish_data` was not called. Nothing to
                    // expire, nothing left.
                    #[cfg(debug_assertions)]
                    service.record_preview_cursor(json!({
                        "kind": "dropped",
                        "source": source.label(),
                        "t": target,
                    }));
                }
                Ok(LockedEmission::Submitted) => {
                    #[cfg(debug_assertions)]
                    service.record_preview_cursor(json!({
                        "kind": "position",
                        "source": source.label(),
                        "t": target,
                        "x": x,
                        "y": y,
                        "outcome": "submitted",
                    }));
                    service.log_cursor_publication(&target, x, y, &name);
                    if source == CursorSource::Share
                        && service.cursor_generation.load(Ordering::Acquire) != generation
                    {
                        // The setting was turned off during the sending: this
                        // `expire` arrives after the position. A click already
                        // received cannot be taken back, but a position is
                        // cleaned this way.
                        service.emit_cursor_expire(CursorSource::Share, &target).await;
                    }
                }
                Ok(LockedEmission::NoSession) => {
                    // Harness without a call: the intention went through the
                    // guard, no real packet exists.
                    #[cfg(debug_assertions)]
                    service.record_preview_cursor(json!({
                        "kind": "position",
                        "source": source.label(),
                        "t": target,
                        "x": x,
                        "y": y,
                        "outcome": "no-session",
                    }));
                }
                Err(_) => {}
            }
        });
    }

    /// Publishes a mouse click over a share (`sion-cursor-click` channel):
    /// `click: true` field, no `b` (button), target in `t`. No `expire` can
    /// take back a click already received: the guard must therefore refuse it
    /// before the sending.
    pub fn publish_click(
        self: &Arc<Self>,
        target: String,
        _button: String,
        x: f32,
        y: f32,
    ) {
        if !self.cursor_allowed(CursorSource::Share) {
            return;
        }
        let generation = self.cursor_generation.load(Ordering::Acquire);
        let service = self.clone();
        self.runtime.spawn(async move {
            if !cursor_emission_allowed(
                CursorSource::Share,
                service.share_cursor.load(Ordering::Acquire),
                generation,
                service.cursor_generation.load(Ordering::Acquire),
            ) {
                return;
            }
            let payload = json!({
                "x": x,
                "y": y,
                "t": target.clone(),
                "click": true,
                "ts": std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
            });
            match service
                .publish_cursor_packet(
                    "sion-cursor-click",
                    payload,
                    CursorSource::Share,
                    generation,
                )
                .await
            {
                Ok(LockedEmission::Dropped) => {
                    #[cfg(debug_assertions)]
                    service.record_preview_cursor(json!({
                        "kind": "dropped",
                        "source": CursorSource::Share.label(),
                        "t": target,
                    }));
                }
                Ok(LockedEmission::Submitted) => {
                    #[cfg(debug_assertions)]
                    service.record_preview_cursor(json!({
                        "kind": "click",
                        "source": CursorSource::Share.label(),
                        "t": target,
                        "x": x,
                        "y": y,
                        "outcome": "submitted",
                    }));
                }
                Ok(LockedEmission::NoSession) => {
                    #[cfg(debug_assertions)]
                    service.record_preview_cursor(json!({
                        "kind": "click",
                        "source": CursorSource::Share.label(),
                        "t": target,
                        "x": x,
                        "y": y,
                        "outcome": "no-session",
                    }));
                }
                Err(_) => {}
            }
        });
    }

    fn track_cursor(&self, source: CursorSource, target: &str) {
        let targets = match source {
            CursorSource::Share => &self.cursor_targets,
            CursorSource::Pip => &self.pip_cursor_targets,
        };
        targets.lock_or_recover().insert(target.to_owned());
    }

    async fn emit_cursor_expire(&self, source: CursorSource, target: &str) {
        #[cfg(not(debug_assertions))]
        let _ = source;
        #[cfg(debug_assertions)]
        self.record_preview_cursor(json!({
            "kind": "expire",
            "source": source.label(),
            "t": target,
        }));
        let payload = json!({ "expire": true, "t": target });
        let _ = self.publish("sion-cursor", payload).await;
    }

    /// One trace per second at most, after the guard: enough to prove in the
    /// log that the packets really leave without flooding the output.
    fn log_cursor_publication(&self, target: &str, x: f32, y: f32, name: &str) {
        static DERNIERE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let maintenant = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if maintenant.saturating_sub(DERNIERE.load(std::sync::atomic::Ordering::Relaxed)) > 1000 {
            DERNIERE.store(maintenant, std::sync::atomic::Ordering::Relaxed);
            log::info!("[Sion GPUI] curseur publié vers {target} : {x:.3}/{y:.3} ({name})");
        }
    }

    #[cfg(debug_assertions)]
    pub fn preview_cursor_enable(&self) {
        self.preview_cursor_active.store(true, Ordering::Release);
    }

    #[cfg(debug_assertions)]
    pub fn preview_cursor_log(&self) -> Vec<Value> {
        self.preview_cursor_entries.lock_or_recover().clone()
    }

    #[cfg(debug_assertions)]
    fn record_preview_cursor(&self, entry: Value) {
        if !self.preview_cursor_active.load(Ordering::Acquire) {
            return;
        }
        let mut entries = self.preview_cursor_entries.lock_or_recover();
        if entries.len() >= 256 {
            entries.drain(..128);
        }
        entries.push(entry);
    }

    fn local_identity(&self) -> Option<String> {
        self.own_identity.lock_or_recover().clone()
    }

    /// Sets the badge of a participant and arms its expiry again. The
    /// generation is checked before any writing: a packet received during a
    /// change of room cannot bring a badge back elsewhere.
    async fn show_sound_badge(
        self: &Arc<Self>,
        identity: &str,
        emoji: &str,
        duration_ms: u64,
        generation: u64,
    ) {
        if identity.is_empty() || generation != self.generation.load(Ordering::Acquire) {
            return;
        }
        let moved = self
            .change(|state| {
                apply_sound_badge(&mut state.sound_badges, identity, emoji, duration_ms, Instant::now())
            })
            .await;
        if moved {
            self.spawn_badge_expiry(identity.to_owned(), generation);
        }
    }

    /// A bounded task per badge: it wakes up at the deadline, reads it again
    /// under the lock (another sound may have extended it) and exits as soon as
    /// the badge disappeared or the session changes.
    fn spawn_badge_expiry(self: &Arc<Self>, identity: String, generation: u64) {
        let service = self.clone();
        self.runtime.spawn(async move {
            loop {
                if generation != service.generation.load(Ordering::Acquire) {
                    return;
                }
                let remaining = {
                    let state = service.state.lock_or_recover();
                    state
                        .sound_badges
                        .iter()
                        .find(|badge| badge.identity == identity)
                        .map(|badge| badge.until.saturating_duration_since(Instant::now()))
                };
                let Some(remaining) = remaining else {
                    return;
                };
                if !remaining.is_zero() {
                    tokio::time::sleep(remaining).await;
                    continue;
                }
                let cleared = service
                    .change(|state| {
                        expire_sound_badge(&mut state.sound_badges, &identity, Instant::now())
                    })
                    .await;
                if cleared {
                    return;
                }
            }
        });
    }

    async fn publish(&self, topic: &str, payload: Value) -> Result<()> {
        if let Some(session) = self.session.lock().await.as_ref() {
            self.publish_session(session, topic, payload).await?;
        }
        Ok(())
    }

    /// Single publication/E2EE path: the key is set right before
    /// `publish_data`.
    async fn publish_session(&self, session: &Session, topic: &str, payload: Value) -> Result<()> {
        if let Some(key) = self.own_key.lock_or_recover().as_ref() {
            self.keys.set_key(
                &key.identite.clone().into(),
                key.index as i32,
                key.cle.clone(),
            );
        }
        session
            .room
            .local_participant()
            .publish_data(DataPacket {
                payload: serde_json::to_vec(&payload)?,
                topic: Some(topic.into()),
                reliable: true,
                ..Default::default()
            })
            .await?;
        Ok(())
    }

    /// Publication of a pointer or a click: the session lock is taken first,
    /// then the guard is checked again right before `publish_data`. A packet
    /// that was waiting for a publication in progress is therefore refused
    /// after an OFF, whereas a packet already submitted can no longer be.
    async fn publish_cursor_packet(
        &self,
        topic: &str,
        payload: Value,
        source: CursorSource,
        generation: u64,
    ) -> Result<LockedEmission> {
        let (guard, gate) = gate_under_session_lock(
            &self.session,
            || {
                cursor_emission_allowed(
                    source,
                    self.share_cursor.load(Ordering::Acquire),
                    generation,
                    self.cursor_generation.load(Ordering::Acquire),
                )
            },
        )
        .await;
        match gate {
            LockedGate::NoSession => Ok(LockedEmission::NoSession),
            LockedGate::Refused => Ok(LockedEmission::Dropped),
            LockedGate::Open => {
                let session = guard.as_ref().expect("garde ouverte sans session");
                self.publish_session(session, topic, payload).await?;
                Ok(LockedEmission::Submitted)
            }
        }
    }

    async fn media_path(
        &self,
        mxc: &str,
        extension: &str,
        max_bytes: Option<usize>,
    ) -> Result<PathBuf> {
        let url = self
            .core
            .url_media(mxc)
            .context(t("gpui.ui.media_unavailable"))?;
        let key = url
            .split_once("localhost/")
            .context(t("gpui.ui.invalid_matrix_address"))?
            .1;
        let bytes = self.core.media(key, false).await?;
        anyhow::ensure!(
            max_bytes.is_none_or(|max| bytes.len() <= max),
            t("gpui.ui.meme_too_large_maximum_6_mib")
        );
        let directory = self.directory.join("cache/voice");
        let path = directory.join(format!("{}.{}", uuid::Uuid::new_v4(), extension));
        crate::config::private_write(&path, &bytes)?;
        Ok(path)
    }

    /// Plays a sound of a board and returns its duration really read (ms):
    /// `play_clip` measures the PCM that it plays — the Matrix metadata and the
    /// duration of the container may be missing or wrong. `None`: nothing was
    /// played (deafened, muted board, clip budget used up).
    async fn play_sound(&self, mxc: &str, gain: f32) -> Result<Option<u64>> {
        let preferences = self.preferences.lock_or_recover().clone();
        let Some(gain) = preferences.board_gain(false, gain) else {
            return Ok(None);
        };
        if self.state.lock_or_recover().deafened {
            return Ok(None);
        }
        let path = self.media_path(mxc, "audio", None).await?;
        crate::media::play_clip(path, gain, self.events.clone()).await
    }

    fn meme_allowed(&self, generation: u64) -> bool {
        generation == self.generation.load(Ordering::Acquire)
            && !self.controls.lock_or_recover().deafened
            && self.preferences.lock_or_recover().memeboard_enabled
    }

    fn reserve_meme(&self, generation: u64) -> Option<crate::meme_overlay::Requete> {
        self.meme_allowed(generation)
            .then(crate::meme_overlay::Requete::prendre)
            .flatten()
    }

    async fn play_meme(
        self: &Arc<Self>,
        request: crate::meme_overlay::Requete,
        mxc: &str,
        gain: f32,
        sender: String,
        generation: u64,
    ) -> Result<()> {
        if request.jeton().annule() || !self.meme_allowed(generation) {
            return Ok(());
        }
        let path = self.media_path(mxc, "meme", Some(6 * 1024 * 1024)).await?;
        if request.jeton().annule() || !self.meme_allowed(generation) {
            let _ = tokio::fs::remove_file(path).await;
            return Ok(());
        }
        let gain = self.preferences.lock_or_recover()
            .board_gain(true, gain)
            .unwrap_or(0.)
            .clamp(0., 3.);
        let weak = Arc::downgrade(self);
        crate::memes::play(
            request,
            path,
            Some(sender),
            gain,
            move || {
                weak.upgrade()
                    .is_none_or(|service| !service.meme_allowed(generation))
            },
            self.events.clone(),
        )
    }

    fn allow_meme(&self, identity: &str) -> bool {
        let mut times = self.meme_times.lock_or_recover();
        let now = std::time::Instant::now();
        times.retain(|_, time| now.duration_since(*time) < Duration::from_secs(60));
        if times
            .get(identity)
            .is_some_and(|time| time.elapsed() < Duration::from_secs(5))
        {
            return false;
        }
        times.insert(identity.into(), now);
        true
    }

    /// Applies an intention to take part that comes from the UI. `room` and
    /// `armed` are those of the intention, checked again now: a menu left open
    /// during a change of room does not act on the new one. No activation is
    /// decided here at the render; this method is called on a click or when a
    /// session is adopted.
    async fn set_transcription(
        self: &Arc<Self>,
        room: String,
        armed: bool,
        preferences: Preferences,
        generation: u64,
    ) -> Result<()> {
        {
            let state = self.state.lock_or_recover();
            anyhow::ensure!(
                state.room.as_deref() == Some(room.as_str()),
                t("gpui.ui.join_a_voice_channel_to_participate_in_transcription")
            );
        }
        if self.generation.load(Ordering::Acquire) != generation {
            return Ok(());
        }
        *self.preferences.lock_or_recover() = preferences;
        self.change(|state| state.transcription_armed = armed).await;
        let peers = self.state.lock_or_recover().armed_peers.len();
        log::info!("[Sion][transcribe] intention locale : armé={armed}, pairs={peers}");
        // Best effort: a lost packet must not keep the local engine from
        // running.
        if self
            .publish("sion-transcribe-arm", json!({ "armed": armed }))
            .await
            .is_err()
        {
            log::warn!("[Sion][transcribe] annonce d'armement non publiée");
        }
        // The computation of the engine is detached from the command loop:
        // loading a model may take several seconds, and a stop, a change of
        // room or a mute must be able to apply at once. `update_transcription`
        // serialises the starts and `start_is_current` gives up the one that is
        // no longer justified.
        let service = self.clone();
        let recovery_room = room.clone();
        self.runtime.spawn(async move {
            if armed {
                // A session started by a peer before this client arrived does
                // not come back live: it is in the history.
                service
                    .recover_transcript_session(&recovery_room, generation)
                    .await;
            } else {
                service.transcript_proposed.store(false, Ordering::Release);
            }
            if let Err(error) = service.update_transcription().await {
                service
                    .emit(VoiceEvent::Error(format!("{error:#}")))
                    .await;
            }
        });
        Ok(())
    }

    /// Rebuilds the active session from the history of the room, once per
    /// arming. The events are absorbed in chronological order, with the same
    /// rules as live (oldest start, ended ids, 12 h freshness); an outdated or
    /// ended start can therefore not come back.
    async fn recover_transcript_session(self: &Arc<Self>, room: &str, generation: u64) {
        // A session already adopted live: do not replay the history and risk
        // replacing the current session with an older one.
        if self.transcript_sessions.lock_or_recover()
            .current()
            .is_some()
        {
            return;
        }
        // A v2 link already known live is authoritative: the history must not
        // replace it with an older link still present on the server.
        if self.v2_sessions.lock_or_recover().link().is_some() {
            return;
        }
        let history = match self
            .core
            .historique_filtre(
                room,
                &[
                    "com.sion.transcript.session".into(),
                    crate::transcription::V2_MARKER_EVENT_TYPE.into(),
                ],
            )
            .await
        {
            Ok(history) => history,
            // The history is a comfort: the live events and the arming packet
            // stay the normal sources.
            Err(_) => return,
        };
        let remote_armed = {
            let state = self.state.lock_or_recover();
            if self.generation.load(Ordering::Acquire) != generation
                || state.room.as_deref() != Some(room)
                || !state.transcription_armed
            {
                return;
            }
            // The armed peers announce themselves again on `ParticipantActive`:
            // the list is reliable to tell a session still covered from a
            // remnant.
            !state.armed_peers.is_empty()
        };
        let mut events: Vec<&sion_matrix::EvenementSion> = history.iter().collect();
        events.sort_by(|a, b| {
            let ts = |event: &sion_matrix::EvenementSion| {
                event.content["ts"].as_i64().unwrap_or(event.ts)
            };
            ts(a).cmp(&ts(b)).then_with(|| a.event_id.cmp(&b.event_id))
        });
        let now = chrono::Utc::now().timestamp_millis();
        {
            let mut v2 = self.v2_sessions.lock_or_recover();
            for event in &events {
                if event.type_ == crate::transcription::V2_MARKER_EVENT_TYPE
                    && let Some(marker) = crate::transcription::parse_v2_marker(event) {
                        v2.absorb(&marker, (event.ts, event.event_id.clone()));
                    }
            }
            // An old start never ended must not keep blocking.
            v2.prune_stale_starts(now);
        }
        // A `link` found only in the history is only taken over when it is
        // alive. Otherwise the session outlived the end of the call (everyone
        // left without ending it): its `stale` end is published in the voice
        // room and it is forgotten locally, without disarming the click in
        // progress, then the normal proposal starts a new session.
        let stale_link = self.v2_sessions.lock_or_recover()
            .link()
            .filter(|link| {
                crate::transcription::recovered_link_decision(link.order.0, now, remote_armed, false)
                    == crate::transcription::RecoveredLink::EndStale
            })
            .cloned();
        let mut stale_ended = false;
        if let Some(link) = stale_link
            && self.end_stale_link(room, &link, now).await {
                stale_ended = true;
                log::info!(
                    "[Sion][transcribe] ancien lien v2 terminé (stale) : session {}",
                    link.id
                );
            }
        // The legacy stays readable, but a v1 `start` is only absorbed without
        // a v2 link: otherwise it would move the engine to the voice room. A v2
        // session ended as `stale` keeps the same authority: its old v1 markers
        // must not come back in the voice room.
        let legacy_allowed = !stale_ended
            && crate::transcription::legacy_session_allowed(
                &self.v2_sessions.lock_or_recover(),
            );
        if legacy_allowed {
            let mut sessions = self.transcript_sessions.lock_or_recover();
            for event in events {
                if event.type_ == "com.sion.transcript.session"
                    && let Some(parsed) = transcript_session_event(event) {
                        sessions.absorb(&parsed, now);
                    }
            }
        }
        // State then sessions: same order as the announcement and `update`, so
        // that no path takes both locks in the opposite order.
        let armed = self.state.lock_or_recover().transcription_armed;
        let current = self.v2_sessions.lock_or_recover().link().is_some()
            || self.transcript_sessions.lock_or_recover()
                .current()
                .is_some();
        log::info!(
            "[Sion][transcribe] historique absorbé : session active={current}, armé={armed}"
        );
    }

    /// Failed start (model, engine): cut the local intention and announce it.
    /// The error is reported to the UI only once; a new computation does not
    /// start a loop.
    async fn disarm_transcription_failure(&self) {
        self.change(|state| state.transcription_armed = false)
            .await;
        if self
            .publish("sion-transcribe-arm", json!({ "armed": false }))
            .await
            .is_err()
        {
            log::warn!("[Sion][transcribe] désarmement non publié");
        }
        self.transcript_proposed.store(false, Ordering::Release);
    }

    /// Publishes at most one session proposal per arming. The engine does not
    /// start here: it waits for the Matrix echo (or the `start` of the peer),
    /// so an announcement or a click cannot start the ASR on a state that is
    /// not durable.
    async fn propose_transcript_session(self: &Arc<Self>, room: &str, generation: u64) -> Result<()> {
        if self.transcript_proposed.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let still_valid = {
            let state = self.state.lock_or_recover();
            self.generation.load(Ordering::Acquire) == generation
                && state.room.as_deref() == Some(room)
                && state.transcription_armed
        };
        if !still_valid {
            self.transcript_proposed.store(false, Ordering::Release);
            return Ok(());
        }
        let id = uuid::Uuid::new_v4().to_string();
        let timestamp = chrono::Utc::now().timestamp_millis();
        let published = self
            .core
            .envoyer_evenement(
                room,
                crate::transcription::V2_MARKER_EVENT_TYPE,
                crate::transcription::v2_start_payload(&id, timestamp),
            )
            .await;
        if published.is_err() {
            // A failed proposal can be retried at the next computation.
            self.transcript_proposed.store(false, Ordering::Release);
            log::warn!("[Sion][transcribe] proposition v2 non publiée");
            return Ok(());
        }
        // The v2 start alone does not start the engine: the election then the
        // `link` decide the session room.
        {
            let marker = crate::transcription::V2Marker {
                action: crate::transcription::V2Action::Start,
                id: id.clone(),
                room: None,
                parent: None,
                ts: timestamp,
                reason: None,
            };
            self.v2_sessions
                .lock_or_recover()
                .absorb(&marker, (timestamp, format!("~{id}")));
        }
        log::info!("[Sion][transcribe] proposition v2 publiée, élection en cours");
        let service = self.clone();
        let voice_room = room.to_owned();
        self.runtime.spawn(async move {
            service
                .run_v2_election(voice_room, id, generation, timestamp)
                .await;
        });
        Ok(())
    }

    /// Election window: ~1.5 s then the v2 markers of the voice room are read
    /// again. The oldest `start` (server order) creates the room and publishes
    /// the `link`; the others wait. Fallback after ~20 s without a link: the
    /// remaining proposal creates in turn, the first `link` settles it. A real
    /// `link` once took 11 s to arrive, hence the wide margin.
    async fn run_v2_election(
        self: Arc<Self>,
        voice_room: String,
        id: String,
        generation: u64,
        started_at: i64,
    ) {
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        if self.generation.load(Ordering::Acquire) != generation {
            return;
        }
        let decision = self.refresh_v2_decision(&voice_room, &id, started_at).await;
        match decision {
            crate::transcription::ElectionDecision::Create => {
                self.create_linked_session(voice_room, id, started_at, generation)
                    .await;
            }
            crate::transcription::ElectionDecision::Superseded => {
                self.publish_superseded(&voice_room, &id).await;
            }
            crate::transcription::ElectionDecision::Wait => {
                // Fallback: without a `link` after ~20 s in all, this proposal
                // creates in turn; the first published link will stay
                // authoritative.
                tokio::time::sleep(Duration::from_millis(18_500)).await;
                if self.generation.load(Ordering::Acquire) != generation {
                    return;
                }
                let still_unlinked = self.v2_sessions.lock_or_recover().link().is_none();
                if still_unlinked {
                    self.create_linked_session(voice_room, id, started_at, generation)
                        .await;
                }
            }
        }
    }

    /// Reads the v2 markers of the voice room again and decides for this
    /// client's proposal.
    async fn refresh_v2_decision(
        &self,
        voice_room: &str,
        id: &str,
        started_at: i64,
    ) -> crate::transcription::ElectionDecision {
        let markers = self
            .core
            .historique_filtre(
                voice_room,
                &[crate::transcription::V2_MARKER_EVENT_TYPE.to_owned()],
            )
            .await
            .unwrap_or_default();
        let mut events: Vec<&sion_matrix::EvenementSion> =
            markers.iter().collect();
        events.sort_by(|a, b| a.ts.cmp(&b.ts).then_with(|| a.event_id.cmp(&b.event_id)));
        let mut v2 = self.v2_sessions.lock_or_recover();
        // This client's echo may be missing in the short window: the local
        // order (sending timestamp) stays a candidate, never an adoption.
        let local = crate::transcription::V2Marker {
            action: crate::transcription::V2Action::Start,
            id: id.to_owned(),
            room: None,
            parent: None,
            ts: started_at,
            reason: None,
        };
        v2.absorb(&local, (started_at, format!("~{id}")));
        for event in events {
            if let Some(marker) = crate::transcription::parse_v2_marker(event) {
                v2.absorb(&marker, (event.ts, event.event_id.clone()));
            }
        }
        // A start never ended (crash, previous day) must neither win the
        // election nor cause a 20 s wait for nothing.
        v2.prune_stale_starts(chrono::Utc::now().timestamp_millis());
        crate::transcription::election_decision(&v2, id)
    }

    /// Publishes `end superseded` for this client's losing proposal and frees
    /// the place for a future one.
    async fn publish_superseded(&self, voice_room: &str, id: &str) {
        let now = chrono::Utc::now().timestamp_millis();
        let payload = crate::transcription::v2_end_payload(id, None, "superseded", now);
        if let Err(error) = self
            .core
            .envoyer_evenement(
                voice_room,
                crate::transcription::V2_MARKER_EVENT_TYPE,
                payload,
            )
            .await
        {
            log::warn!("[Sion][transcribe] end superseded non publié : {error}");
        }
        self.transcript_proposed.store(false, Ordering::Release);
        log::info!("[Sion][transcribe] proposition v2 perdante retirée ({id})");
    }

    /// Creates the session room then publishes the `link`. The engine only
    /// opens after the local adoption of the link, so never before an encrypted
    /// room.
    async fn create_linked_session(
        self: &Arc<Self>,
        voice_room: String,
        id: String,
        started_at: i64,
        generation: u64,
    ) {
        let (same_room, armed_now) = {
            let state = self.state.lock_or_recover();
            (
                state.room.as_deref() == Some(voice_room.as_str()) && state.transcription_armed,
                state.transcription_armed,
            )
        };
        let unlinked = self.v2_sessions.lock_or_recover().link().is_none();
        if self.generation.load(Ordering::Acquire) != generation
            || !same_room
            || !armed_now
            || !unlinked
        {
            return;
        }
        let room = match self
            .core
            .creer_salon_transcription(&voice_room, &id, started_at)
            .await
        {
            Ok(room) => room,
            Err(error) => {
                self.transcript_proposed.store(false, Ordering::Release);
                log::warn!("[Sion][transcribe] création du salon de session échouée : {error}");
                return;
            }
        };
        self.v2_created
            .lock_or_recover()
            .replace((id.clone(), room.clone()));
        let now = chrono::Utc::now().timestamp_millis();
        let payload = crate::transcription::v2_link_payload(&id, &room, &voice_room, now);
        if let Err(error) = self
            .core
            .envoyer_evenement(
                &voice_room,
                crate::transcription::V2_MARKER_EVENT_TYPE,
                payload,
            )
            .await
        {
            self.transcript_proposed.store(false, Ordering::Release);
            log::warn!("[Sion][transcribe] link v2 non publié : {error}");
            return;
        }
        let marker = crate::transcription::V2Marker {
            action: crate::transcription::V2Action::Link,
            id: id.clone(),
            room: Some(room.clone()),
            parent: Some(voice_room.clone()),
            ts: now,
            reason: None,
        };
        let change = self.v2_sessions.lock_or_recover()
            .absorb(&marker, (now, format!("$local-link-{id}")));
        if change == crate::transcription::V2Change::Linked {
            // Authoritative link set by this client: this room may receive
            // segments, it will no longer be abandoned like a losing one.
            self.v2_created_linked.store(true, Ordering::Release);
        }
        log::info!("[Sion][transcribe] lien v2 publié : session {id} -> {room}");
        // Computed outside this asynchronous stack: `update` -> `propose` ->
        // election -> `create` would otherwise form a cycle of opaque types.
        let service = self.clone();
        tokio::spawn(async move {
            let _ = service.update_transcription().await;
        });
    }

    fn update_transcription<'a>(
        self: &'a Arc<Self>,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        // An event loop can be aborted while ASR is starting. The owned task
        // finishes registration under the mutex so leave can always stop it.
        // Boxed future: `update` <-> election <-> creation would otherwise form
        // a cycle (opaque types of the `async fn`).
        let service = self.clone();
        let inner = self.clone();
        let generation = self.generation.load(Ordering::Acquire);
        Box::pin(async move {
            service
                .runtime
                .spawn(async move { inner.update_transcription_inner(generation).await })
                .await?
        })
    }

    async fn update_transcription_inner(self: &Arc<Self>, _generation: u64) -> Result<()> {
        {
            let mut running = self.transcription.lock().await;
            if self.generation.load(Ordering::Acquire) != _generation {
                return Ok(());
            }
            let state = self.state.lock_or_recover().clone();
            let armed = state.transcription_armed && state.room.is_some();
            let linked = if armed {
                self.v2_sessions.lock_or_recover().link().cloned()
            } else {
                None
            };
            // Link and membership displayed even when the microphone is not
            // armed: this is the "Join / Waiting" banner and the joining time.
            let lien_affiche = self.v2_sessions.lock_or_recover().link().cloned();
            let membre = match lien_affiche.as_ref() {
                Some(lien) => self.core.est_membre(&lien.room).await.unwrap_or(false),
                None => false,
            };
            self.change(|etat| {
                etat.transcript_link = lien_affiche.clone();
                etat.transcript_member = membre;
                if lien_affiche.is_none() {
                    etat.transcript_waiting = false;
                    etat.transcript_wait_retry = false;
                    etat.transcript_joined_at = None;
                }
            })
            .await;
            let legacy = if armed && linked.is_none() {
                self.transcript_sessions
                    .lock_or_recover()
                    .current()
                    .cloned()
            } else {
                None
            };
            // Frozen destination: never the voice room for a v2 session. A link
            // of which the user is not a member does not open the engine; the
            // auto-acceptance joins it then computes again.
            let origin = if let Some(link) = linked.as_ref() {
                if membre {
                    state.room.clone().map(|voice_room| crate::transcription::SegmentOrigin {
                        voice_room,
                        session_room: link.room.clone(),
                        session: link.id.clone(),
                    })
                } else {
                    // Armed but not a member yet: the Start click is a consent.
                    // A single request per session, then the UI shows "Waiting"
                    // without spamming this log.
                    if let Some(voice_room) = state.room.as_deref() {
                        self.maybe_request_transcript_join(voice_room, &link.id);
                    }
                    None
                }
            } else {
                legacy.as_ref().and_then(|session| {
                    state.room.clone().map(|voice_room| {
                        crate::transcription::SegmentOrigin {
                            voice_room: voice_room.clone(),
                            session_room: voice_room,
                            session: session.id.clone(),
                        }
                    })
                })
            };
            let linked_room = origin
                .as_ref()
                .filter(|_| linked.is_some())
                .map(|origin| origin.session_room.as_str());
            let should_run =
                crate::transcription::engine_should_run(armed, linked_room, legacy.as_ref());
            // An adopted link replaces the legacy: the engine must start again
            // with the new destination, never go on in the voice room.
            if running
                .as_ref()
                .is_some_and(|(_, current)| origin.as_ref() != Some(current))
                && let Some((previous, _)) = running.take() {
                    let _ = tokio::task::spawn_blocking(move || previous.stop()).await;
                    log::info!("[Sion][transcribe] moteur arrêté (destination changée)");
                }
            if should_run {
                if running.is_none() {
                    let Some(origin) = origin.clone() else {
                        return Ok(());
                    };
                    let preferences = self.preferences.lock_or_recover().clone();
                    // Same resolution as `inference_status`: the explicit
                    // choice only holds when its file still exists and the
                    // preset matches; otherwise an installed model of the
                    // preset is used. No hidden download.
                    let context = crate::model_storage::context(self.directory.clone(), |_, _| {});
                    let model = match crate::model_storage::asr_path(
                        &context,
                        &preferences,
                        &preferences.transcription_preset,
                    ) {
                        Some(model) => model,
                        None => {
                            // A start without a model disarms cleanly,
                            // otherwise each computation would report the same
                            // error again.
                            self.disarm_transcription_failure().await;
                            log::warn!(
                                "[Sion][transcribe] aucun modèle installé pour le preset"
                            );
                            return Err(anyhow::anyhow!(t(
                                "gpui.ui.choose_a_transcription_model_in_audio_settings"
                            )));
                        }
                    };
                    let started = crate::transcription::Session::start(
                        self.core.clone(),
                        self.runtime.clone(),
                        self.events.clone(),
                        self.directory.clone(),
                        origin.session.clone(),
                        origin.voice_room.clone(),
                        origin.session_room.clone(),
                        model,
                        preferences.transcription_language,
                    )
                    .await;
                    let started = match started {
                        Ok(started) => started,
                        Err(error) => {
                            // Failed start: disarm cleanly so that the UI does
                            // not show "in progress" and no computation starts
                            // it again in a loop.
                            self.disarm_transcription_failure().await;
                            log::warn!("[Sion][transcribe] démarrage du moteur échoué");
                            return Err(error);
                        }
                    };
                    // The model may load for several seconds: the room, the
                    // generation, the consent or the session may have changed.
                    // Never install an engine that is no longer justified, nor
                    // open its publication under another session.
                    let (armed_now, room_now) = {
                        let state = self.state.lock_or_recover();
                        (state.transcription_armed, state.room.clone())
                    };
                    let session_now =
                        if let Some(link) = self.v2_sessions.lock_or_recover().link().cloned() {
                            Some(link.id)
                        } else {
                            self.transcript_sessions.lock_or_recover().current_id()
                        };
                    if !crate::transcription::start_is_current(
                        armed_now,
                        &origin.voice_room,
                        room_now.as_deref(),
                        &origin.session,
                        session_now.as_deref(),
                        _generation,
                        self.generation.load(Ordering::Acquire),
                    ) {
                        let _ = tokio::task::spawn_blocking(move || started.stop()).await;
                        log::info!("[Sion][transcribe] démarrage abandonné (état changé)");
                        return Ok(());
                    }
                    // The tap was created closed: apply the current mute/PTT
                    // again before opening the publication, and only then
                    // install the engine. A segment read before this gate is
                    // thrown away.
                    self.refresh_capture_gate();
                    started.allow_publication();
                    *running = Some((started, origin.clone()));
                    let mic = {
                        let state = self.state.lock_or_recover();
                        !state.muted && !state.deafened
                    };
                    log::info!("[Sion][transcribe] moteur démarré (micro={mic})");
                    self.change(|state| state.transcribing = true).await;
                }
            } else {
                if let Some((session, _)) = running.take()
                    && tokio::task::spawn_blocking(move || session.stop())
                        .await
                        .is_ok()
                    {
                        log::info!("[Sion][transcribe] moteur arrêté");
                    }
                self.change(|state| state.transcribing = false).await;
                // A `start` of a peer already active: wait for its `link`
                // rather than add a second concurrent proposal.
                let foreign_start = {
                    let created = self.v2_created.lock_or_recover().clone();
                    let now = chrono::Utc::now().timestamp_millis();
                    let mut v2 = self.v2_sessions.lock_or_recover();
                    v2.prune_stale_starts(now);
                    v2.has_foreign_start(created.as_ref().map(|(id, _)| id.as_str()))
                };
                if crate::transcription::should_propose(
                    armed,
                    legacy.as_ref(),
                    linked.is_some(),
                    distinct_remote_users(state.local_identity.as_deref(), &state.armed_peers),
                    self.transcript_proposed.load(Ordering::Acquire),
                    foreign_start,
                )
                    && let Some(room) = state.room.as_deref() {
                        // A failed proposal can already be retried: do not turn
                        // an arming packet into a UI error.
                        self.propose_transcript_session(room, _generation).await?;
                    }
            }
        }
        Ok(())
    }
}

fn configure_processing(preferences: &Preferences) {
    sion_native_audio::configure(sion_native_audio::Settings {
        echo_cancellation: preferences.echo_cancellation,
        auto_gain_control: preferences.auto_gain_control,
        noise_suppression: preferences.noise_suppression,
        mix: preferences.noise_mix,
    });
    webrtc_sys::sion_audio::ffi::configure_capture_processing();
    // A readable line at each (re)configuration: it shows that RNNoise is
    // really used through `sion_native_audio::configure`.
    log::info!(
        "[Sion][audio] traitement : annulation d'écho={} gain auto={} RNNoise={} mix={:.2}",
        preferences.echo_cancellation,
        preferences.auto_gain_control,
        preferences.noise_suppression,
        preferences.noise_mix
    );
}

/// Ignore placeholder ADM entries, find the saved device by its id then by
/// its name (`audio_device`), and keep the OS default when it is missing.
/// The flag tells that the device was found by its name under a new id.
fn choose_audio_device<T>(
    devices: impl Iterator<Item = T>,
    preferred: &str,
    preferred_name: &str,
    describe: impl Fn(&T) -> (&str, &str),
) -> Option<(T, bool)> {
    let mut devices: Vec<T> = devices
        .take(64)
        .filter(|device| {
            let (id, name) = describe(device);
            !id.trim().is_empty() || !name.trim().is_empty()
        })
        .collect();
    let found = crate::audio_device::find(&devices, preferred, preferred_name, &describe);
    match found {
        Some(crate::audio_device::Found::Name(index)) => log::info!(
            "[Sion][vocal] périphérique « {} » retrouvé par son nom (identifiant changé)",
            describe(&devices[index]).1
        ),
        None if !preferred.is_empty() && !devices.is_empty() => log::warn!(
            "[Sion][vocal] périphérique « {preferred_name} » introuvable, périphérique par défaut"
        ),
        _ => {}
    }
    let index = found.map_or(0, crate::audio_device::Found::index);
    let renamed = matches!(found, Some(crate::audio_device::Found::Name(_)));
    (index < devices.len()).then(|| (devices.swap_remove(index), renamed))
}

/// Applies the chosen microphone and output, except those already applied
/// according to `previous`. Returns the selection to remember: the requested
/// identifiers, replaced with the new identifier of a device found by its name
/// (the interface then saves it, without another ADM change).
fn configure_devices(
    audio: &PlatformAudio,
    preferences: &Preferences,
    previous: Option<&[String; 2]>,
) -> Result<[String; 2]> {
    let mut selection = [
        preferences.input_device.clone(),
        preferences.output_device.clone(),
    ];
    if previous.is_none_or(|old| old[0] != preferences.input_device) {
        let (input, renamed) = choose_audio_device(
            audio.recording_devices(),
            &preferences.input_device,
            &preferences.input_device_name,
            |d| (d.id.as_str(), &d.name),
        )
        .context(t(
            "gpui.ui.no_microphone_available_waiting_for_audio_devices",
        ))?;
        audio
            .switch_recording_device(&input.id)
            .map_err(|e| anyhow::anyhow!(e.to_string()))
            .with_context(|| {
                crate::i18n::args("gpui.deviceMicrophone", &[("name", input.name.clone())])
            })?;
        if renamed {
            selection[0] = input.id.as_str().to_owned();
        }
    }
    if previous.is_none_or(|old| old[1] != preferences.output_device) {
        let (output, renamed) = choose_audio_device(
            audio.playout_devices(),
            &preferences.output_device,
            &preferences.output_device_name,
            |d| (d.id.as_str(), &d.name),
        )
        .context(t(
            "gpui.ui.no_audio_output_available_waiting_for_audio_devices",
        ))?;
        audio
            .switch_playout_device(&output.id)
            .map_err(|e| anyhow::anyhow!(e.to_string()))
            .with_context(|| {
                crate::i18n::args("gpui.deviceOutput", &[("name", output.name.clone())])
            })?;
        if renamed {
            selection[1] = output.id.as_str().to_owned();
        }
    }
    Ok(selection)
}

/// Microphones and outputs as the settings list them (`VoiceEvent::Devices`).
fn audio_device_list(audio: &PlatformAudio) -> Value {
    let inputs: Vec<_> = audio
        .recording_devices()
        .take(64)
        .filter(|device| !device.name.is_empty())
        .map(|device| json!({ "id": device.id.as_str(), "name": device.name }))
        .collect();
    let outputs: Vec<_> = audio
        .playout_devices()
        .take(64)
        .filter(|device| !device.name.is_empty())
        .map(|device| json!({ "id": device.id.as_str(), "name": device.name }))
        .collect();
    json!({ "input": inputs, "output": outputs })
}

/// Prepares the ADM and the devices for a joining, without starting the
/// capture.
///
/// WebRTC only initialises the voice engine at the first PeerConnection
/// (`ConnectionContext::AddRefMediaEngine`): `adm_helpers::Init` then calls
/// `SetRecordingDevice(0)`, which the PulseAudio ADM refuses (-1) as long as
/// `_recIsInitialized` is true. Starting the microphone before `Room::connect`
/// would therefore produce "Unable to set recording device" and set the
/// selection back to the default device. The devices are chosen here (the ADM
/// enumeration works without a capture), then `activate_audio` takes over after
/// the creation of the PeerConnection.
fn prepare_audio(preferences: &Preferences) -> Result<PlatformAudio> {
    let audio = ouvrir_audio()?;
    // A leftover capture (meter of the settings, previous attempt) would make
    // the voice engine fail to take the ADM over.
    if audio.is_recording_initialized() {
        audio
            .stop_recording()
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    }
    // Enumeration can be empty or expose provisional GUIDs until ADM wakes.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match configure_devices(&audio, preferences, None) {
            Ok(_) => return Ok(audio),
            Err(error) if std::time::Instant::now() >= deadline => {
                return Err(error.context(t(
                    "gpui.ui.voice_connection_audio_devices_unavailable_after_initialization",
                )));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// Applies the chosen devices again once the first PeerConnection is created
/// (the voice engine has just set the default devices again through
/// `adm_helpers::Init`), then starts the capture before the publication of the
/// microphone. Also returns the applied selection (`configure_devices`).
fn activate_audio(
    audio: PlatformAudio,
    preferences: &Preferences,
) -> Result<(PlatformAudio, [String; 2])> {
    let selection = configure_devices(&audio, preferences, None)?;
    audio
        .start_recording()
        .map_err(|e| anyhow::anyhow!(e.to_string()))
        .context(t("gpui.ui.starting_the_microphone"))?;
    Ok((audio, selection))
}

fn initialize_audio(preferences: &Preferences) -> Result<PlatformAudio> {
    let audio = ouvrir_audio()?;
    // Enumeration can be empty or expose provisional GUIDs until ADM wakes.
    // A failed first start is recoverable; it must not abort joining the room.
    let _ = audio.start_recording();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let result = configure_devices(&audio, preferences, None).and_then(|_| {
            audio
                .start_recording()
                .map_err(|e| anyhow::anyhow!(e.to_string()))
                .context(t("gpui.ui.starting_the_microphone"))
        });
        match result {
            Ok(()) => return Ok(audio),
            Err(error) if std::time::Instant::now() >= deadline => {
                return Err(error.context(t(
                    "gpui.ui.voice_connection_audio_devices_unavailable_after_initialization",
                )));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// Probe of the ScreenCast portal without a Matrix session nor a publication:
/// creates a screen `DesktopCapturer`, starts the capture and reports, for
/// `timeout`, the `[webrtc]` milestones reached, the pictures received and the
/// temporary/permanent errors. Serves to prove whether the portal request
/// leaves, whether the picker answers, and what the private GLib loop changes
/// (`SION_CAPTURE_NO_GLIB_LOOP=1` to disable it on the libwebrtc side).
///
/// `SION_PORTAL_PROBE_THREADS=1` reproduces the split of the application:
/// capturer created on a Tokio blocking thread, then `start_capture` and
/// `capture_frame` on a dedicated capture thread. `SION_PORTAL_NO_GLIB_LOOP=1`
/// cuts the loop of the global context (the fix) and `SION_PORTAL_PROBE_LOG=1`
/// installs the GPUI log to see the `[webrtc]` lines.
///
/// The KDE picker may open on the screen of the user: the `DesktopCapturer` is
/// destroyed before returning, which closes the portal session and the dialog.
#[cfg(all(debug_assertions, target_os = "linux"))]
pub fn check_portal_screencast(timeout: Duration) -> Result<Value> {
    use livekit::webrtc::desktop_capturer::{
        DesktopCaptureSourceType, DesktopCapturerOptions,
    };
    use std::sync::Mutex;

    #[derive(Default)]
    struct Etat {
        images: u64,
        temporaires: u64,
        permanentes: u64,
        premiere_image: bool,
        premiere_taille: Option<(i32, i32)>,
    }

    // The capturer is born, starts and produces its pictures on a single
    // thread: this is the constraint of libwebrtc, and the calling thread must
    // stay the same.
    fn sonde_capture(
        mut capturer: DesktopCapturer,
        source: CaptureSource,
        debut: std::time::Instant,
        timeout: Duration,
    ) -> Value {
        let etat = Arc::new(Mutex::new(Etat::default()));
        let etat_callback = Arc::clone(&etat);
        capturer.start_capture(Some(source), move |result| {
            let Ok(mut etat) = etat_callback.lock() else {
                return;
            };
            match result {
                Ok(frame) => {
                    etat.images += 1;
                    etat.premiere_image = true;
                    etat
                        .premiere_taille
                        .get_or_insert((frame.width(), frame.height()));
                }
                Err(CaptureError::Temporary) => etat.temporaires += 1,
                Err(CaptureError::Permanent) => etat.permanentes += 1,
            }
        });
        let mut demandes = 0u64;
        let deadline = debut + timeout;
        loop {
            capturer.capture_frame();
            demandes += 1;
            {
                let Ok(etat) = etat.lock() else { break };
                if etat.premiere_image || etat.permanentes > 0 {
                    break;
                }
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let etat = match etat.lock() {
            Ok(etat) => json!({
                "images": etat.images,
                "temporaires": etat.temporaires,
                "permanentes": etat.permanentes,
                "premiere_image": etat.premiere_image,
                "premiere_taille": etat.premiere_taille,
            }),
            Err(_) => json!({"erreur": "état de sonde empoisonné"}),
        };
        let jalons = crate::webrtc_log::observed_portal_milestones();
        let demande_sources = jalons
            .iter()
            .any(|message| message.contains("Requesting sources from the screen cast session"));
        let reponse_sources = jalons
            .iter()
            .any(|message| message.contains("Received sources signal from session"));
        let start_demande = jalons
            .iter()
            .any(|message| message.contains("Starting the portal session"));
        // Destroying the capturer closes the portal session: a KDE dialog still
        // open must disappear without an intervention.
        drop(capturer);
        json!({
            "demandes_capture": demandes,
            "etat": etat,
            "jalons": jalons,
            "demande_sources": demande_sources,
            "reponse_sources": reponse_sources,
            "demande_start": start_demande,
        })
    }

    let debut = std::time::Instant::now();
    // The loop of the global context is the tested fix: it can be cut
    // (`SION_PORTAL_NO_GLIB_LOOP=1`) to show where the sequence stops without
    // it.
    let boucle_globale = std::env::var_os("SION_PORTAL_NO_GLIB_LOOP").is_none();
    if boucle_globale {
        crate::portal_glib::ensure();
    }
    let threaded = std::env::var_os("SION_PORTAL_PROBE_THREADS").is_some();
    let creer = || -> Result<(DesktopCapturer, Vec<CaptureSource>), String> {
        let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
        options.set_include_cursor(true);
        let capturer = DesktopCapturer::new(options)
            .ok_or_else(|| "capturer écran indisponible".to_string())?;
        let sources = capturer.get_source_list();
        Ok((capturer, sources))
    };
    let (capturer, sources) = if threaded {
        // Same split as the application: `prepare_share_capture` runs on a
        // Tokio blocking thread, the capture thread is a std thread.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|error| anyhow::anyhow!("runtime Tokio de sonde: {error}"))?;
        runtime
            .block_on(async { tokio::task::spawn_blocking(creer).await })
            .map_err(|error| anyhow::anyhow!("fil de création: {error}"))?
            .map_err(anyhow::Error::msg)?
    } else {
        creer().map_err(anyhow::Error::msg)?
    };
    let detail_sources: Vec<Value> = sources
        .iter()
        .map(|source| {
            json!({
                "id": source.id(),
                "title": source.title(),
                "display_id": source.display_id(),
            })
        })
        .collect();
    let source = sources
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("aucune source écran énumérée"))?;
    let mut rapport = if threaded {
        std::thread::spawn(move || sonde_capture(capturer, source, debut, timeout))
            .join()
            .map_err(|_| anyhow::anyhow!("fil de capture paniqué"))?
    } else {
        sonde_capture(capturer, source, debut, timeout)
    };
    if let Some(object) = rapport.as_object_mut() {
        object.insert(
            "boucle_glib_desactivee".into(),
            json!(std::env::var_os("SION_CAPTURE_NO_GLIB_LOOP").is_some()),
        );
        object.insert("boucle_glib_globale".into(), json!(boucle_globale));
        object.insert("fils_application".into(), json!(threaded));
        object.insert("sources".into(), json!(detail_sources));
        object.insert("duree_ms".into(), json!(debut.elapsed().as_millis() as u64));
    }
    Ok(rapport)
}

/// Local diagnostic only: no Matrix session, audio file or outgoing track.
#[cfg(debug_assertions)]
pub fn diagnose_audio(preferences: &Preferences) -> Result<Value> {
    sion_native_audio::set_device_capture_allowed(false);
    configure_processing(preferences);
    let audio = initialize_audio(preferences)?;
    let input_count = audio.recording_devices().take(64).count();
    let output_count = audio.playout_devices().take(64).count();
    audio
        .stop_recording()
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    Ok(
        json!({"microphone_started_and_stopped":true,"inputs":input_count,"outputs":output_count,"capture_allowed":sion_native_audio::device_capture_allowed()}),
    )
}

struct ShareSetup {
    capturer: DesktopCapturer,
    source: CaptureSource,
    video: NativeVideoSource,
    /// After the capturer (destruction order of the fields): gives back the
    /// graphics memory that libwebrtc leaves at the end of a Wayland share.
    egl: crate::capture_egl::Garde,
}

/// Prepares the capture outside the lock: `DesktopCapturer::new` and
/// `get_source_list` may block on the Wayland portal (screen choice up to 60
/// s).
fn prepare_share_capture(
    config: ScreenShareConfig,
    include_cursor: bool,
    source_index: u32,
) -> Result<ShareSetup, String> {
    use livekit::webrtc::{
        desktop_capturer::{DesktopCaptureSourceType, DesktopCapturerOptions},
        video_source::VideoResolution,
    };
    let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
    options.set_include_cursor(include_cursor);
    // Before the capturer: its release waits for the end of that of a previous
    // share, and it outlives the capturer.
    let egl = crate::capture_egl::Garde::new();
    let capturer = DesktopCapturer::new(options)
        .ok_or_else(|| t("gpui.ui.screen_capture_unavailable").to_string())?;
    log::info!("[Sion][partage] capturer créé, énumération des sources");
    let sources = capturer.get_source_list();
    log::info!("[Sion][partage] {} source(s) énumérée(s)", sources.len());
    for listed in &sources {
        log::info!(
            "[Sion][partage] source écran candidate {} (\"{}\", display_id={})",
            listed.id(),
            listed.title(),
            listed.display_id()
        );
    }
    // The choice of the screen only exists on Windows; elsewhere the portal
    // (Linux) or the system picker (macOS) decides, and the remembered index is
    // ignored.
    let chosen = choose_share_source(sources.len(), source_index, std::env::consts::OS);
    let source = sources
        .into_iter()
        .nth(chosen)
        .ok_or_else(|| t("gpui.ui.no_capture_source_available").to_string())?;
    log::info!(
        "[Sion][partage] source retenue {} (\"{}\") — index {chosen}",
        source.id(),
        source.title()
    );
    // On Windows, the overlay of the cursors of the viewers goes on this
    // monitor (`moniteur_par_index`); without it, it covers the whole virtual
    // desktop and, with two screens, the pointers miss their place. Announced
    // before the opening of the overlay, which follows the first picture.
    crate::cursor_overlay::cursor_overlay_set_shared_screen(Some(source.id()));
    let video = NativeVideoSource::new(
        VideoResolution {
            width: config.max_width,
            height: config.max_height,
        },
        true,
    );
    Ok(ShareSetup {
        capturer,
        source,
        video,
        egl,
    })
}

/// Capture loop on a fixed clock: the next deadline is `previous + period`,
/// never `now + period`, so there is no drift. When late, the missed deadlines
/// are skipped (no burst).
#[allow(clippy::too_many_arguments)]
fn run_local_share_capture(
    mut capturer: DesktopCapturer,
    egl: crate::capture_egl::Garde,
    source: CaptureSource,
    video: NativeVideoSource,
    stop: Arc<AtomicBool>,
    limits: Arc<ShareLimits>,
    service: Weak<VoiceService>,
    id: uuid::Uuid,
) {
    use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
    let demarrage = std::time::Instant::now();
    // Dedicated thread: its priority touches nothing else; the GPU class of the
    // process comes back at the end of the share, when the guard is dropped.
    let _priorite = crate::share_priority::pendant_le_partage();
    // Time to convert and send a picture, in the callback: the rest of
    // `capture_frame` is the wait for the capture itself (copy from the
    // graphics card on Windows).
    let conversion_ns = Arc::new(AtomicU64::new(0));
    let conversion_callback = Arc::clone(&conversion_ns);
    // The picker has up to 120 s to answer. The share track is only published
    // at the first picture (see `publish_share_after_first_frame`): a silent
    // portal therefore never shows a ghost share to the peers. Beyond the
    // delay, or on a permanent error, the capture stops and the UI receives a
    // localised message. Without this delay, a silent portal would produce
    // temporary errors endlessly and the capture would keep waiting without
    // ever sending anything.
    const DELAI_PREMIERE_IMAGE: Duration = Duration::from_secs(120);
    let poussees = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let poussees_callback = Arc::clone(&poussees);
    let stop_callback = Arc::clone(&stop);
    let limits_callback = Arc::clone(&limits);
    let mut premiere_image = false;
    let mut geometrie_annoncee: Option<(i32, i32, i32, i32)> = None;
    let mut erreurs_temporaires = 0u64;
    capturer.start_capture(Some(source), move |result| {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let sans_reponse = matches!(result, Err(CaptureError::Temporary))
                && !premiere_image
                && demarrage.elapsed() >= DELAI_PREMIERE_IMAGE;
            let frame = match result {
                Ok(frame) => frame,
                Err(CaptureError::Temporary) if !sans_reponse => {
                    erreurs_temporaires += 1;
                    if erreurs_temporaires == 1 || erreurs_temporaires.is_multiple_of(150) {
                        log::info!(
                            "[Sion][partage] capture écran en attente de première image ({} erreurs temporaires)",
                            erreurs_temporaires
                        );
                    }
                    return;
                }
                Err(_) => {
                    stop_callback.store(true, Ordering::Release);
                    if let Some(service) = service.upgrade() {
                        if sans_reponse {
                            log::warn!(
                                "[Sion][partage] aucune image en {} s : le sélecteur d'écran n'a jamais répondu — arrêt",
                                DELAI_PREMIERE_IMAGE.as_secs()
                            );
                            service.dispatch(VoiceCommand::ShareTimedOut(id));
                        } else {
                            log::warn!("[Sion][partage] capture écran en erreur permanente — arrêt");
                            service.dispatch(VoiceCommand::ShareFailed(id));
                        }
                    }
                    return;
                }
            };
            let premiere = !premiere_image;
            premiere_image = true;
            if premiere {
                // Deferred publication: the picker has just answered, the video
                // track can be published on this first picture.
                if let Some(service) = service.upgrade() {
                    service.dispatch(VoiceCommand::ShareFirstFrame(id));
                }
            }
            // Geometry of the screen really shared: on Wayland, the portal
            // chooses the screen, and the overlay of the cursors must go on the
            // same one.
            {
                let geometrie = (frame.left(), frame.top(), frame.width(), frame.height());
                if geometrie_annoncee != Some(geometrie) {
                    geometrie_annoncee = Some(geometrie);
                    crate::cursor_overlay::cursor_overlay_set_shared_geometry(Some(
                        crate::cursor_overlay::GeometrieEcran {
                            x: geometrie.0,
                            y: geometrie.1,
                            largeur: geometrie.2,
                            hauteur: geometrie.3,
                        },
                    ));
                }
            }
            let (width, height) = (frame.width().max(0) as u32, frame.height().max(0) as u32);
            if width < 2 || height < 2 || width > 16384 || height > 16384 {
                return;
            }
            let debut_conversion = std::time::Instant::now();
            let stride = frame.stride() as usize;
            if stride < width as usize * 4 || frame.data().len() < stride * height as usize {
                return;
            }
            let mut buffer = I420Buffer::new(width, height);
            let (sy, su, sv) = buffer.strides();
            let (y, u, v) = buffer.data_mut();
            livekit::webrtc::native::yuv_helper::argb_to_i420(
                frame.data(),
                stride as u32,
                y,
                sy,
                u,
                su,
                v,
                sv,
                width as i32,
                height as i32,
            );
            let (fitted_width, fitted_height) =
                fit_screenshare_dimensions(width, height, limits_callback.config());
            if fitted_width != width || fitted_height != height {
                buffer = buffer.scale(fitted_width as i32, fitted_height as i32);
            }
            video.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
            conversion_callback.fetch_add(
                debut_conversion.elapsed().as_nanos() as u64,
                Ordering::Relaxed,
            );
            poussees_callback.fetch_add(1, Ordering::Relaxed);
        }));
        if result.is_err() {
            stop_callback.store(true, Ordering::Release);
        }
    });
    // Immediate first picture: the initial deadline is one period back.
    let mut periode = Duration::from_millis(1000 / u64::from(limits.framerate.load(Ordering::Acquire).max(1)));
    let mut echeance = std::time::Instant::now()
        .checked_sub(periode)
        .unwrap_or_else(std::time::Instant::now);
    let mut fenetre = std::time::Instant::now();
    let mut demandees = 0u64;
    let mut poussees_fenetre = 0u64;
    let mut capture_fenetre = Duration::ZERO;
    let mut conversion_fenetre = 0u64;
    while !stop.load(Ordering::Acquire) {
        // "Apply" may change the frame rate during a share: the period is read
        // again at each round, without interrupting the capture.
        let cadence = limits.framerate.load(Ordering::Acquire).max(1);
        periode = Duration::from_millis(1000 / u64::from(cadence));
        echeance = prochaine_echeance(echeance, periode, std::time::Instant::now());
        let attente = echeance.saturating_duration_since(std::time::Instant::now());
        if !attente.is_zero() {
            std::thread::sleep(attente);
        }
        if stop.load(Ordering::Acquire) {
            break;
        }
        let debut_capture = std::time::Instant::now();
        capturer.capture_frame();
        capture_fenetre += debut_capture.elapsed();
        demandees += 1;
        let ecoule = fenetre.elapsed();
        if ecoule >= Duration::from_secs(10) {
            let total = poussees.load(Ordering::Relaxed);
            let conversion = conversion_ns.load(Ordering::Relaxed);
            let secondes = ecoule.as_secs_f64().max(0.001);
            let images = total - poussees_fenetre;
            log::info!(
                "[Sion][partage] cadence demandée={:.1}/s obtenue={:.1}/s ({} images poussées) ; capture {:.1} ms/image dont conversion {:.1} ms",
                demandees as f64 / secondes,
                images as f64 / secondes,
                total,
                capture_fenetre.as_secs_f64() * 1000. / demandees.max(1) as f64,
                (conversion - conversion_fenetre) as f64 / 1e6 / images.max(1) as f64,
            );
            fenetre = std::time::Instant::now();
            demandees = 0;
            poussees_fenetre = total;
            capture_fenetre = Duration::ZERO;
            conversion_fenetre = conversion;
        }
    }
    log::info!("[Sion][partage] capture terminée");
    // The capturer first (libwebrtc stops PipeWire and destroys its GL
    // context), then the EGL display that it leaves initialised.
    drop(capturer);
    drop(egl);
}

/// Index of the screen source to capture. The screen can only be chosen on
/// Windows (identifier `screen:N:0`); on Linux the ScreenCast portal chooses by
/// itself and so does the system picker on macOS: the remembered index makes no
/// sense there, the first listed source stays the right answer.
fn choose_share_source(sources: usize, saved: u32, platform: &str) -> usize {
    if platform != "windows" || sources == 0 {
        return 0;
    }
    let saved = saved as usize;
    if saved < sources { saved } else { 0 }
}

/// Next deadline of a fixed-period clock. When the loop is late, the deadlines
/// already passed are skipped at once: a single picture is requested, never a
/// burst to catch up.
fn prochaine_echeance(
    precedente: std::time::Instant,
    periode: Duration,
    maintenant: std::time::Instant,
) -> std::time::Instant {
    if periode.is_zero() {
        return maintenant;
    }
    let mut echeance = precedente + periode;
    if echeance <= maintenant {
        let retard = maintenant.duration_since(echeance).as_nanos();
        let sauts = u32::try_from(retard / periode.as_nanos())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        echeance += periode.saturating_mul(sauts);
    }
    echeance
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShareIntent {
    Start,
    Stop,
    Cancel,
}

/// Priority of a click on "share": a published share stops, otherwise a start
/// in progress is cancelled, otherwise a share starts. A start that has just
/// published (capture present, state still "starting") is therefore stopped by
/// a second click, never left orphan.
fn share_intent(starting: bool, has_capture: bool) -> ShareIntent {
    if has_capture {
        ShareIntent::Stop
    } else if starting {
        ShareIntent::Cancel
    } else {
        ShareIntent::Start
    }
}

/// Settings read when publishing the share track. The cursor is always part of
/// the stream: `layout.share_cursor` only drives the sending of the user's OWN
/// position when they watch a share, never the capture.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PartageCapturePrefs {
    quality_mode: String,
    resolution: u32,
    framerate: u32,
    codec: String,
    with_audio: bool,
    include_cursor: bool,
    /// Chosen screen (Windows only). Changing the screen requires a new
    /// capture: it is the only setting that restarts the share.
    source_index: u32,
}

fn partage_capture_prefs(preferences: &Preferences) -> PartageCapturePrefs {
    PartageCapturePrefs {
        quality_mode: preferences.share_quality_mode.clone(),
        resolution: preferences.share_resolution,
        framerate: preferences.share_framerate,
        codec: preferences.share_codec.clone(),
        with_audio: preferences.share_system_audio,
        include_cursor: true,
        source_index: preferences.share_source_index,
    }
}

/// Live limits of a capture in progress. The capture thread reads these values
/// again at each picture and at each round of the loop: "Apply" changes the
/// definition and the frame rate without opening a picker and without replaying
/// the Wayland portal.
#[derive(Debug)]
struct ShareLimits {
    max_width: AtomicU32,
    max_height: AtomicU32,
    framerate: AtomicU32,
    max_bitrate: AtomicU64,
}

impl ShareLimits {
    fn new(config: ScreenShareConfig) -> Arc<Self> {
        let limits = Self {
            max_width: AtomicU32::new(config.max_width),
            max_height: AtomicU32::new(config.max_height),
            framerate: AtomicU32::new(config.framerate),
            max_bitrate: AtomicU64::new(config.max_bitrate),
        };
        Arc::new(limits)
    }

    fn update(&self, config: ScreenShareConfig) {
        self.max_width.store(config.max_width, Ordering::Release);
        self.max_height.store(config.max_height, Ordering::Release);
        self.framerate.store(config.framerate, Ordering::Release);
        self.max_bitrate.store(config.max_bitrate, Ordering::Release);
    }

    fn config(&self) -> ScreenShareConfig {
        ScreenShareConfig {
            max_width: self.max_width.load(Ordering::Acquire),
            max_height: self.max_height.load(Ordering::Acquire),
            framerate: self.framerate.load(Ordering::Acquire),
            max_bitrate: self.max_bitrate.load(Ordering::Acquire),
        }
    }
}

/// What "Apply" must do again to the capture in progress: nothing, only the
/// live settings (sound of the share), or the video track (quality, codec,
/// resolution, frame rate). Pure function, tested without LiveKit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShareApply {
    Nothing,
    Live,
    Republish,
    /// New screen: the source changes, a new capture is needed.
    Restart,
}

/// Decides the effect of "Apply". A resolution or a frame rate that resolve to
/// the same profile as before (auto → 1440p/30, or two modes that give the same
/// limit) do not publish again: only the track really configured counts.
fn share_apply_decision(applied: &PartageCapturePrefs, next: &PartageCapturePrefs) -> ShareApply {
    if applied.source_index != next.source_index {
        return ShareApply::Restart;
    }
    let publie = screenshare_config_for(&applied.quality_mode, applied.resolution, applied.framerate);
    let demande = screenshare_config_for(&next.quality_mode, next.resolution, next.framerate);
    let publication = publie != demande
        || resolve_share_codec(&applied.codec, false) != resolve_share_codec(&next.codec, false);
    if publication {
        ShareApply::Republish
    } else if applied.with_audio != next.with_audio {
        ShareApply::Live
    } else {
        ShareApply::Nothing
    }
}

/// End of a share, whatever its path (requested stop, start given up, failure
/// of the capture thread): no share in progress, so no "No sound" badge. A
/// single place decides, so that no exit forgets the badge.
fn close_share(state: &mut VoiceSnapshot) {
    state.sharing = false;
    state.share_starting = false;
    state.share_audio_missing = false;
}

/// The overlay of the cursors of the viewers is only visible when the setting
/// is enabled AND a share is running: never a permanent window.
fn overlay_visible(enabled: bool, sharing: bool) -> bool {
    enabled && sharing
}

/// Applies a `sion-afk` packet to the list of the AFK identities. Returns true
/// when the list changed (the caller then only sends a modified state).
fn appliquer_afk(afk: &mut Vec<String>, identity: &str, deafened: bool) -> bool {
    let present = afk.iter().any(|id| id == identity);
    match (deafened, present) {
        (true, false) => {
            afk.push(identity.to_owned());
            true
        }
        (false, true) => {
            afk.retain(|id| id != identity);
            true
        }
        _ => false,
    }
}

/// The AFK state cuts the SOUND: the audio tracks are no longer received (voice
/// and sound of the share), the video goes on. Never the opposite.
fn abonner_audio_apres_afk(deafened: bool) -> bool {
    !deafened
}

/// Turns the preferences into capture limits. `auto`: 1440p/30 limit, the
/// native definition being kept below it by `fit_screenshare_dimensions`.
fn screenshare_config_for(
    mode: &str,
    resolution: u32,
    framerate: u32,
) -> Result<ScreenShareConfig, String> {
    if mode != "custom" {
        return screenshare_config("1440p", 30);
    }
    let resolution = match resolution {
        720 => "720p",
        1440 => "1440p",
        _ => "1080p",
    };
    // The menu only offers 5/15/30/60: a profile edited by hand is brought back
    // to the closest value instead of making the share fail.
    let framerate = match framerate {
        5 | 15 | 30 | 60 => framerate,
        fps if fps < 10 => 5,
        fps if fps < 22 => 15,
        fps if fps < 45 => 30,
        _ => 60,
    };
    screenshare_config(resolution, framerate)
}

fn video_key(identity: &str, source: TrackSource) -> String {
    if source == TrackSource::Camera {
        format!("camera:{identity}")
    } else {
        identity.into()
    }
}

/// LiveKit identity (`@user:server` or `@user:server:DEVICE`) reduced to the
/// Matrix user id. Any other string is returned as it is.
pub(crate) fn matrix_user_id_of(identity: &str) -> &str {
    let Some(rest) = identity.strip_prefix('@') else {
        return identity;
    };
    let Some((local, tail)) = rest.split_once(':') else {
        return identity;
    };
    if local.is_empty() {
        return identity;
    }
    match tail.split_once(':') {
        Some((server, _)) if !server.is_empty() => {
            &identity[..1 + local.len() + 1 + server.len()]
        }
        _ => identity,
    }
}

/// True when the name is itself a Matrix identifier: such a name comes from a
/// fallback and must never hide a real one.
fn looks_like_matrix_id(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('@') else {
        return false;
    };
    let Some((local, tail)) = rest.split_once(':') else {
        return false;
    };
    if local.is_empty() || tail.is_empty() {
        return false;
    }
    match tail.split_once(':') {
        Some((server, device)) => !server.is_empty() && !device.is_empty(),
        None => true,
    }
}

/// Resolution of the name, in this order: name in the room, LiveKit name, then
/// local part of the Matrix user id.
fn resolve_display_name(
    names: &HashMap<String, String>,
    identity: &str,
    livekit_name: &str,
) -> String {
    let user_id = matrix_user_id_of(identity);
    if let Some(name) = names.get(user_id) {
        let name = name.trim();
        if !name.is_empty() && !looks_like_matrix_id(name) {
            return name.to_owned();
        }
    }
    let livekit_name = livekit_name.trim();
    if !livekit_name.is_empty() && !looks_like_matrix_id(livekit_name) {
        return livekit_name.to_owned();
    }
    let localpart = user_id
        .split(':')
        .next()
        .unwrap_or_default()
        .trim_start_matches('@');
    if localpart.is_empty() {
        identity.to_owned()
    } else {
        localpart.to_owned()
    }
}

/// Opens the audio engine of the platform. When it does not open, the audio
/// service of the system refuses the connection (saturated PipeWire: "Failed to
/// initialize platform audio" every 5 s). The message says what to do without
/// giving a command, and the refusal is final: the resumption does not retry in
/// a loop.
fn ouvrir_audio() -> Result<PlatformAudio> {
    PlatformAudio::new().map_err(|error| {
        log::warn!("[Sion][vocal] moteur audio indisponible : {error}");
        anyhow::Error::new(EchecConnexion {
            message: t("gpui.voiceAudioServerUnavailable").to_owned(),
            definitif: true,
        })
    })
}

/// Refusal that a resumption will not lift: refused token, missing audio
/// service…
fn echec_connexion_definitif(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<EchecConnexion>()
        .is_some_and(|echec| echec.definitif)
        || echec_definitif(&format!("{error:#}"))
}

/// Pause between two checks of the capture of a muted microphone.
const CAPTURE_CHECK: Duration = Duration::from_secs(5);

/// Closes the capture that WebRTC left open on a muted microphone; `true` when
/// it did. WebRTC closes it when the track is muted and opens it again when it
/// is unmuted, but it also opens it when a track is published, even a muted
/// one: a call entered muted would read the microphone, filter it and encode
/// silence until the first unmute. Only the capture stream of Sion is closed,
/// the microphone of the system is not touched.
fn close_muted_capture(
    audio: &PlatformAudio,
    microphone: &LocalAudioTrack,
) -> livekit::AudioResult<bool> {
    if !microphone.is_muted() || !audio.is_recording_initialized() {
        return Ok(false);
    }
    audio.stop_recording().map(|()| true)
}

/// Silence of the microphone beyond which the audio engine is considered cut.
const SILENCE_CAPTURE: Duration = Duration::from_secs(8);
/// Pauses between two rebuildings of the audio engine, in seconds. After the
/// last one, wait for the microphone to deliver frames again.
const PAUSES_RECONSTRUCTION_S: [u64; 5] = [10, 30, 60, 120, 300];

/// Guard of the microphone during a call. The audio server may cut the
/// connection of the audio engine (saturated PipeWire): no frame any more,
/// neither microphone nor sound of the call, until the call is left. After
/// frames were received, a silence of `SILENCE_CAPTURE` asks for a rebuilding,
/// then for others further and further apart. When the microphone is muted,
/// WebRTC measures nothing any more: that silence is normal (`micro_coupe`).
struct GardeCapture {
    derniere_trame: Instant,
    trames_vues: bool,
    essais: usize,
    prochain_essai: Option<Instant>,
}

impl GardeCapture {
    fn new(maintenant: Instant) -> Self {
        Self {
            derniere_trame: maintenant,
            trames_vues: false,
            essais: 0,
            prochain_essai: None,
        }
    }

    fn trame(&mut self, maintenant: Instant) {
        self.derniere_trame = maintenant;
        self.trames_vues = true;
        self.essais = 0;
        self.prochain_essai = None;
    }

    /// The count of the silence starts again from zero when the microphone
    /// opens again.
    fn micro_coupe(&mut self, maintenant: Instant) {
        self.derniere_trame = maintenant;
        self.essais = 0;
        self.prochain_essai = None;
    }

    /// Number of the rebuilding to start now, if one is needed.
    fn reconstruire(&mut self, maintenant: Instant, interrompu: bool) -> Option<usize> {
        if !self.trames_vues
            || interrompu
            || self.essais >= PAUSES_RECONSTRUCTION_S.len()
            || maintenant.saturating_duration_since(self.derniere_trame) < SILENCE_CAPTURE
            || self.prochain_essai.is_some_and(|essai| maintenant < essai)
        {
            return None;
        }
        let pause = PAUSES_RECONSTRUCTION_S[self.essais];
        self.essais += 1;
        self.prochain_essai = Some(maintenant + Duration::from_secs(pause));
        Some(self.essais)
    }
}

#[cfg(test)]
mod garde_capture_tests {
    use super::{GardeCapture, PAUSES_RECONSTRUCTION_S, SILENCE_CAPTURE};
    use std::time::{Duration, Instant};

    #[test]
    fn un_micro_qui_n_a_jamais_livre_de_trames_ne_declenche_rien() {
        let debut = Instant::now();
        let mut garde = GardeCapture::new(debut);
        assert_eq!(garde.reconstruire(debut + Duration::from_secs(600), false), None);
    }

    #[test]
    fn un_micro_coupe_expres_ne_declenche_rien() {
        let debut = Instant::now();
        let mut garde = GardeCapture::new(debut);
        garde.trame(debut);
        let reouvert = debut + Duration::from_secs(600);
        garde.micro_coupe(reouvert);
        assert_eq!(garde.reconstruire(reouvert, false), None);
        // Open again and still without a frame: the failure is real.
        assert_eq!(garde.reconstruire(reouvert + SILENCE_CAPTURE, false), Some(1));
        // Muted before any frame, a missing microphone triggers nothing either.
        let mut absent = GardeCapture::new(debut);
        absent.micro_coupe(debut);
        assert_eq!(absent.reconstruire(reouvert, false), None);
    }

    #[test]
    fn un_silence_apres_des_trames_reconstruit_de_plus_en_plus_espace() {
        let debut = Instant::now();
        let mut garde = GardeCapture::new(debut);
        garde.trame(debut);
        let silence = debut + SILENCE_CAPTURE;
        assert_eq!(garde.reconstruire(silence - Duration::from_millis(50), false), None);
        // A device reported as interrupted has its own path.
        assert_eq!(garde.reconstruire(silence, true), None);
        assert_eq!(garde.reconstruire(silence, false), Some(1));
        assert_eq!(garde.reconstruire(silence, false), None);
        let mut instant = silence;
        for (index, pause) in PAUSES_RECONSTRUCTION_S.iter().enumerate().skip(1) {
            let precedente = PAUSES_RECONSTRUCTION_S[index - 1];
            instant += Duration::from_secs(precedente);
            assert_eq!(
                garde.reconstruire(instant - Duration::from_millis(1), false),
                None,
                "pause {pause}"
            );
            assert_eq!(garde.reconstruire(instant, false), Some(index + 1));
        }
        // Limit reached: nothing more as long as the microphone stays silent.
        assert_eq!(garde.reconstruire(instant + Duration::from_secs(3600), false), None);
        // Frames that come back reset the guard.
        let reprise = instant + Duration::from_secs(3600);
        garde.trame(reprise);
        assert_eq!(garde.reconstruire(reprise + SILENCE_CAPTURE, false), Some(1));
    }
}

/// Pauses between two resumption attempts, in seconds; the last one repeats.
const PAUSES_REPRISE_S: [u64; 5] = [3, 5, 10, 20, 30];
/// Beyond it, no more retries.
const DUREE_MAX_REPRISE: Duration = Duration::from_secs(30 * 60);

fn pause_reprise(essai: u32) -> Duration {
    let index = (essai as usize).min(PAUSES_REPRISE_S.len() - 1);
    Duration::from_secs(PAUSES_REPRISE_S[index])
}

fn reprise_encore_utile(ecoule: Duration) -> bool {
    ecoule <= DUREE_MAX_REPRISE
}

/// An accidental cut is resumed; a deliberate departure, a moderation, a
/// duplicated identity or a deleted room never are.
fn session_a_reprendre(raison: livekit::DisconnectReason) -> bool {
    use livekit::DisconnectReason as R;
    !matches!(
        raison,
        R::ClientInitiated
            | R::DuplicateIdentity
            | R::ParticipantRemoved
            | R::RoomDeleted
            | R::RoomClosed
            | R::UserRejected
    )
}

/// Final refusal (permission): no point in hammering the server.
fn echec_definitif(message: &str) -> bool {
    let message = message.to_lowercase();
    [
        "403",
        "forbidden",
        "unauthorized",
        "permission",
        "not allowed",
        "interdit",
    ]
    .iter()
    .any(|motif| message.contains(motif))
}

/// Connection failure already localised for the UI, with the technical detail
/// kept for the log and a final refusal marker for the resumption.
#[derive(Debug)]
struct EchecConnexion {
    message: String,
    definitif: bool,
}

impl std::fmt::Display for EchecConnexion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EchecConnexion {}

#[cfg(test)]
mod tests {
    use super::{
        BADGE_MAX_MS, CursorSource, LockedGate, MEME_BADGE_MAX_MS, Preferences, ShareApply,
        ShareIntent, ShareLimits, SoundBadge, VideoTasks, VoiceSnapshot,
        abonner_audio_apres_afk, announced_sound_badge_ms, appliquer_afk, apply_sound_badge,
        badge_emoji_at, choose_share_source, close_share, cursor_emission_allowed,
        echec_definitif, expire_sound_badge, gate_under_session_lock, looks_like_matrix_id,
        matrix_user_id_of, distinct_remote_users, note_remote_arm, overlay_visible,
        partage_capture_prefs, pause_reprise, prochaine_echeance, reprise_encore_utile,
        reset_sound_badges, resolve_display_name, sane_badge_ms, screenshare_config_for,
        session_a_reprendre, share_apply_decision, share_intent, video_key,
    };
    use super::transcript_session_event;
    use std::collections::HashMap;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    use std::time::{Duration, Instant};

    #[test]
    fn les_pauses_de_reprise_s_espacent_puis_se_repetent() {
        let pauses: Vec<u64> = (0..6).map(|essai| pause_reprise(essai).as_secs()).collect();
        assert_eq!(pauses, vec![3, 5, 10, 20, 30, 30]);
    }

    #[test]
    fn la_reprise_abandonne_apres_trente_minutes() {
        assert!(reprise_encore_utile(Duration::ZERO));
        assert!(reprise_encore_utile(Duration::from_secs(30 * 60)));
        assert!(!reprise_encore_utile(Duration::from_secs(30 * 60 + 1)));
    }

    #[test]
    fn une_session_subie_est_reprise_une_session_voulue_non() {
        use livekit::DisconnectReason as R;
        for subie in [
            R::UnknownReason,
            R::ServerShutdown,
            R::SignalClose,
            R::ConnectionTimeout,
            R::MediaFailure,
        ] {
            assert!(session_a_reprendre(subie), "{subie:?}");
        }
        for voulue in [
            R::ClientInitiated,
            R::DuplicateIdentity,
            R::ParticipantRemoved,
            R::RoomDeleted,
            R::RoomClosed,
            R::UserRejected,
        ] {
            assert!(!session_a_reprendre(voulue), "{voulue:?}");
        }
    }

    #[test]
    fn un_refus_de_permission_ne_relance_pas_la_reprise() {
        assert!(echec_definitif("serveur Matrix : 403 Forbidden"));
        assert!(echec_definitif("Unauthorized: not allowed"));
        assert!(echec_definitif("accès interdit"));
        assert!(!echec_definitif("délai de 90 s dépassé"));
        assert!(!echec_definitif("connexion LiveKit refusée par le réseau"));
    }

    #[test]
    fn le_pointeur_partage_ne_part_pas_quand_le_reglage_est_off_ou_la_file_perimee() {
        // ON: the position and the click can leave.
        assert!(cursor_emission_allowed(CursorSource::Share, true, 7, 7));
        // OFF: nothing leaves, even for a packet already queued.
        assert!(!cursor_emission_allowed(CursorSource::Share, false, 7, 7));
        // OFF then quickly ON: the generation changed, the packet from before
        // the OFF does not come back in the new period.
        assert!(!cursor_emission_allowed(CursorSource::Share, true, 7, 8));
        // The PiP has its own option: the guard of the panel does not cut it.
        assert!(cursor_emission_allowed(CursorSource::Pip, false, 7, 8));
    }

    #[tokio::test]
    async fn un_paquet_en_attente_du_verrou_est_refuse_si_off_survient() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};

        let lock = tokio::sync::Mutex::new(Some(()));
        let guard = lock.lock().await;
        let allowed = AtomicBool::new(true);
        let emitted = AtomicUsize::new(0);
        let waiter = gate_under_session_lock(
            &lock,
            || allowed.load(Ordering::Acquire),
        );
        let mut waiter = std::pin::pin!(waiter);
        let mut cx = Context::from_waker(Waker::noop());
        // The packet is now queued behind the lock.
        assert!(matches!(waiter.as_mut().poll(&mut cx), Poll::Pending));
        allowed.store(false, Ordering::Release);
        drop(guard);
        let (session, gate) = waiter.await;
        if gate == LockedGate::Open {
            emitted.fetch_add(1, Ordering::AcqRel);
        }
        drop(session);
        assert_eq!(gate, LockedGate::Refused);
        assert_eq!(emitted.load(Ordering::Acquire), 0, "aucun publish_data");
    }

    #[tokio::test]
    async fn off_sans_session_ne_devient_pas_une_emission_tentee() {
        let lock = tokio::sync::Mutex::<Option<()>>::new(None);
        let (_session, gate) = gate_under_session_lock(&lock, || false).await;
        assert_eq!(gate, LockedGate::Refused);
    }

    #[tokio::test]
    async fn un_paquet_dont_la_garde_est_ouverte_emet_une_seule_fois_meme_apres_off() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};

        let lock = tokio::sync::Mutex::new(Some(()));
        let guard = lock.lock().await;
        let allowed = AtomicBool::new(true);
        let emitted = AtomicUsize::new(0);
        let waiter = gate_under_session_lock(
            &lock,
            || allowed.load(Ordering::Acquire),
        );
        let mut waiter = std::pin::pin!(waiter);
        let mut cx = Context::from_waker(Waker::noop());
        assert!(matches!(waiter.as_mut().poll(&mut cx), Poll::Pending));
        drop(guard);
        let (session, gate) = waiter.await;
        if gate == LockedGate::Open {
            emitted.fetch_add(1, Ordering::AcqRel);
        }
        drop(session);
        assert_eq!(gate, LockedGate::Open);
        assert_eq!(emitted.load(Ordering::Acquire), 1, "un seul publish_data");
        // The callback that models `publish_data` is not called again: the
        // guard was already passed, only a targeted `expire` can clean the
        // position.
        allowed.store(false, Ordering::Release);
        assert_eq!(emitted.load(Ordering::Acquire), 1);
    }

    #[test]
    fn clic_partage_arrete_annule_ou_demarre() {
        assert_eq!(share_intent(false, false), ShareIntent::Start);
        assert_eq!(share_intent(true, false), ShareIntent::Cancel);
        assert_eq!(share_intent(false, true), ShareIntent::Stop);
        // A capture that has just been published wins over the "starting"
        // state: the second click stops it instead of leaving the track orphan.
        assert_eq!(share_intent(true, true), ShareIntent::Stop);
    }

    #[test]
    fn le_curseur_est_toujours_dans_le_flux_decouple_de_la_souris_partagee() {
        let mut preferences = Preferences::default();
        // "Mouse: shared" only concerns the sending of the user's OWN position
        // when they watch a share: the cursor stays in the capture.
        preferences.layout.share_cursor = false;
        let capture = partage_capture_prefs(&preferences);
        assert!(capture.include_cursor);
        // Defaults of the rest of the block of settings.
        assert!(capture.with_audio);
        assert_eq!(capture.quality_mode, "auto");
        assert_eq!(capture.codec, "auto");
        assert_eq!(capture.resolution, 1080);
        assert_eq!(capture.framerate, 15);

        preferences.share_quality_mode = "custom".into();
        preferences.share_resolution = 1440;
        preferences.share_framerate = 60;
        preferences.share_codec = "vp9".into();
        preferences.share_system_audio = false;
        let capture = partage_capture_prefs(&preferences);
        assert_eq!(capture.quality_mode, "custom");
        assert_eq!(capture.resolution, 1440);
        assert_eq!(capture.framerate, 60);
        assert_eq!(capture.codec, "vp9");
        assert!(!capture.with_audio);
        assert!(capture.include_cursor);
    }

    #[test]
    fn appliquer_decide_rien_sans_relance_ou_republication() {
        let base = partage_capture_prefs(&Preferences::default());
        // No change: nothing to do again.
        assert_eq!(share_apply_decision(&base, &base), ShareApply::Nothing);
        // The sound of the share is toggled without a restart nor a new
        // publication.
        let mut son = base.clone();
        son.with_audio = false;
        assert_eq!(share_apply_decision(&base, &son), ShareApply::Live);
        // Quality, codec, resolution or frame rate: the track is published
        // again.
        let mut personnalise = base.clone();
        personnalise.quality_mode = "custom".into();
        personnalise.resolution = 720;
        personnalise.framerate = 30;
        assert_eq!(
            share_apply_decision(&base, &personnalise),
            ShareApply::Republish
        );
        let mut codec = base.clone();
        codec.codec = "vp9".into();
        assert_eq!(share_apply_decision(&base, &codec), ShareApply::Republish);
        // Two modes that resolve to the same profile do not publish again: only
        // the limits really applied count.
        let mut auto_equivalent = base.clone();
        auto_equivalent.quality_mode = "custom".into();
        auto_equivalent.resolution = 1440;
        auto_equivalent.framerate = 30;
        assert_eq!(
            share_apply_decision(&base, &auto_equivalent),
            ShareApply::Nothing
        );
        // Changing the screen requires a new capture.
        let mut ecran = base.clone();
        ecran.source_index = 2;
        assert_eq!(share_apply_decision(&base, &ecran), ShareApply::Restart);
    }

    #[test]
    fn les_plafonds_vivants_suivent_appliquer_sans_rejouer_la_capture() {
        // The capture thread reads these values again: a new publication must
        // see the new definition and frame rate at once.
        let initial = screenshare_config_for("auto", 1080, 15).unwrap();
        let limits = ShareLimits::new(initial);
        assert_eq!(limits.config(), initial);
        let nouveau = screenshare_config_for("custom", 720, 60).unwrap();
        limits.update(nouveau);
        assert_eq!(limits.config(), nouveau);
        assert_eq!(limits.framerate.load(std::sync::atomic::Ordering::Acquire), 60);
    }

    #[test]
    fn l_ecran_choisi_ne_s_applique_que_sur_windows() {
        // The monitors are only listed on Windows; on Linux the portal chooses,
        // on macOS the system picker does.
        assert_eq!(choose_share_source(3, 2, "windows"), 2);
        assert_eq!(choose_share_source(3, 0, "windows"), 0);
        assert_eq!(choose_share_source(3, 5, "windows"), 0);
        assert_eq!(choose_share_source(0, 2, "windows"), 0);
        assert_eq!(choose_share_source(3, 2, "linux"), 0);
        assert_eq!(choose_share_source(3, 2, "macos"), 0);
    }

    #[test]
    fn fin_du_partage_eteint_le_badge_sans_son_sans_toucher_la_voix() {
        // Share in progress whose sound could not be published ("No sound"
        // badge), then a stop: the share state falls back entirely, and the
        // deafened state of the call is not taken away.
        let mut state = VoiceSnapshot {
            sharing: true,
            share_audio_missing: true,
            muted: true,
            deafened: true,
            ..Default::default()
        };
        close_share(&mut state);
        assert!(!state.sharing);
        assert!(!state.share_starting);
        assert!(!state.share_audio_missing);
        assert!(state.muted);
        assert!(state.deafened);
        // A start given up that never published: same exit, badge off for the
        // next share.
        let mut starting = VoiceSnapshot {
            share_starting: true,
            share_audio_missing: true,
            ..Default::default()
        };
        close_share(&mut starting);
        assert!(!starting.share_starting);
        assert!(!starting.share_audio_missing);
        // End of the call/disconnection: `leave_inner` replaces the state with
        // a default one while keeping mute/deafened; the badge must not survive
        // it.
        assert!(!VoiceSnapshot::default().share_audio_missing);
    }

    #[test]
    fn overlay_des_curseurs_seulement_pendant_un_partage() {
        // Never a permanent window: it takes the setting AND a share.
        assert!(!overlay_visible(false, false));
        assert!(!overlay_visible(true, false));
        assert!(!overlay_visible(false, true));
        assert!(overlay_visible(true, true));
    }

    #[test]
    fn afk_marque_puis_retire_le_participant() {
        let mut afk = Vec::new();
        assert!(appliquer_afk(&mut afk, "@picsou:sion.fr:PC", true));
        assert_eq!(afk, vec!["@picsou:sion.fr:PC"]);
        // Identical heartbeat: no new state to send.
        assert!(!appliquer_afk(&mut afk, "@picsou:sion.fr:PC", true));
        assert!(appliquer_afk(&mut afk, "@picsou:sion.fr:PC", false));
        assert!(afk.is_empty());
        assert!(!appliquer_afk(&mut afk, "@picsou:sion.fr:PC", false));
    }

    #[test]
    fn afk_coupe_le_son_sans_toucher_la_video() {
        // Deafened: the audio tracks are no longer received, effective gain of
        // zero.
        assert!(!abonner_audio_apres_afk(true));
        assert!(abonner_audio_apres_afk(false));
        // The video branch of `TrackSubscribed` does not read the deafened
        // state: an AFK share is still published, received and displayed.
    }

    #[test]
    fn echeancier_cadence_ne_derive_pas_et_ne_rattrape_pas_en_rafale() {
        let base = Instant::now();
        let periode = Duration::from_millis(100);
        // On time: the next deadline follows the previous one, not the time
        // when the loop wakes up.
        assert_eq!(
            prochaine_echeance(base, periode, base + Duration::from_millis(10)),
            base + periode
        );
        // 350 ms late: the 100/200/300 deadlines are skipped, a single picture
        // will be requested at 400 ms.
        assert_eq!(
            prochaine_echeance(base, periode, base + Duration::from_millis(350)),
            base + Duration::from_millis(400)
        );
        // Right on a deadline: go to the next one without a duplicate picture.
        assert_eq!(
            prochaine_echeance(base, periode, base + periode),
            base + periode * 2
        );
        // Zero period (absurd profile): no division by zero.
        assert_eq!(prochaine_echeance(base, Duration::ZERO, base), base);
    }

    #[test]
    fn preferences_partage_auto_et_custom() {
        // auto: 1440p/30 limit, whatever the stored values.
        let auto = screenshare_config_for("auto", 720, 5).unwrap();
        assert_eq!(
            (auto.max_width, auto.max_height, auto.framerate),
            (2560, 1440, 30)
        );
        assert_eq!(auto.max_bitrate, 16_000_000);
        // custom: the chosen resolution and frame rate decide the bitrate.
        let custom = screenshare_config_for("custom", 1080, 15).unwrap();
        assert_eq!(
            (custom.max_width, custom.max_height, custom.framerate),
            (1920, 1080, 15)
        );
        assert_eq!(custom.max_bitrate, 6_000_000);
        let small = screenshare_config_for("custom", 720, 5).unwrap();
        assert_eq!(small.max_bitrate, 1_500_000);
        // A frame rate outside the menu is brought back to the closest step.
        assert_eq!(
            screenshare_config_for("custom", 1080, 24)
                .unwrap()
                .framerate,
            30
        );
        assert_eq!(
            screenshare_config_for("custom", 1080, 7).unwrap().framerate,
            5
        );
    }

    #[test]
    fn livekit_identity_maps_back_to_the_matrix_user_id() {
        assert_eq!(matrix_user_id_of("@a:b.fr:DEVICE"), "@a:b.fr");
        assert_eq!(matrix_user_id_of("@a:b.fr"), "@a:b.fr");
        assert_eq!(matrix_user_id_of("participant-1"), "participant-1");
        assert_eq!(matrix_user_id_of("@a"), "@a");
        assert_eq!(matrix_user_id_of("@:b.fr"), "@:b.fr");
    }

    #[test]
    fn les_cles_de_flux_separent_la_camera_du_partage() {
        use livekit::prelude::TrackSource;
        // The camera keeps the complete identity, device suffix included: it is
        // the key of the stream and of its SID.
        assert_eq!(
            video_key("@a:b.fr:DEVICE", TrackSource::Camera),
            "camera:@a:b.fr:DEVICE"
        );
        assert_ne!(
            video_key("@a:b.fr:DEVICE", TrackSource::Camera),
            crate::camera::PREVIEW_KEY
        );
        // A share (screen and sound of the share) keeps the raw identity.
        assert_eq!(
            video_key("@a:b.fr", TrackSource::Screenshare),
            "@a:b.fr"
        );
        assert_eq!(
            video_key("@a:b.fr", TrackSource::ScreenshareAudio),
            "@a:b.fr"
        );
    }

    #[test]
    fn duree_de_badge_normalisee_comme_tauri() {
        // 0 → 3 s, beyond 60 s → 60 s.
        assert_eq!(sane_badge_ms(0), 3_000);
        assert_eq!(sane_badge_ms(500), 500);
        assert_eq!(sane_badge_ms(MEME_BADGE_MAX_MS), 10_000);
        assert_eq!(sane_badge_ms(BADGE_MAX_MS), BADGE_MAX_MS);
        assert_eq!(sane_badge_ms(BADGE_MAX_MS + 1), BADGE_MAX_MS);
    }

    #[test]
    fn la_duree_annoncee_prefere_la_mesure_de_lecture_a_la_metadonnee() {
        // The measure of the PCM really played wins, even against a wrong
        // metadata.
        assert_eq!(announced_sound_badge_ms(Some(12_000), 3_000), 12_000);
        assert_eq!(announced_sound_badge_ms(Some(12_000), 0), 12_000);
        // Silent probe (0 ms, older path or empty clip): metadata fallback.
        assert_eq!(announced_sound_badge_ms(Some(0), 8_000), 8_000);
        // Nothing was played (deafened, muted board, budget used up): fallback
        // too.
        assert_eq!(announced_sound_badge_ms(None, 8_000), 8_000);
        // Neither a measure nor a metadata: 3 s fallback.
        assert_eq!(announced_sound_badge_ms(None, 0), 3_000);
        assert_eq!(announced_sound_badge_ms(Some(0), 0), 3_000);
        // Safety limit, for the measure as for the metadata.
        assert_eq!(
            announced_sound_badge_ms(Some(90_000), 0),
            BADGE_MAX_MS
        );
        assert_eq!(
            announced_sound_badge_ms(None, 90_000),
            BADGE_MAX_MS
        );
    }

    #[test]
    fn un_son_tardif_prolonge_le_badge_sans_jamais_le_raccourcir() {
        let start = Instant::now();
        let mut badges = Vec::new();
        assert!(apply_sound_badge(&mut badges, "@a:b.fr", "🎉", 5_000, start));
        let deadline = start + Duration::from_millis(5_000);
        assert_eq!(badges[0].until, deadline);
        // A second, shorter sound received later does not shorten the badge in
        // progress; the emoji follows the last sound.
        assert!(!apply_sound_badge(
            &mut badges,
            "@a:b.fr",
            "🎬",
            1_000,
            start + Duration::from_millis(1_000)
        ));
        assert_eq!(badges[0].until, deadline);
        assert_eq!(badges[0].emoji, "🎬");
        // Longer: the deadline moves forward, so the expiry must be armed
        // again.
        assert!(apply_sound_badge(
            &mut badges,
            "@a:b.fr",
            "🎉",
            9_000,
            start + Duration::from_millis(2_000)
        ));
        assert_eq!(badges[0].until, start + Duration::from_millis(11_000));
    }

    #[test]
    fn un_ancien_minuteur_n_efface_ni_ne_raccourcit_les_autres_badges() {
        let start = Instant::now();
        let mut badges = Vec::new();
        apply_sound_badge(&mut badges, "@a:b.fr", "🎉", 4_000, start);
        apply_sound_badge(&mut badges, "@b:b.fr", "🎬", 8_000, start);
        // Alice was extended after her first timer woke up: it must erase
        // nothing, and Bob's badge stays intact.
        apply_sound_badge(
            &mut badges,
            "@a:b.fr",
            "🎉",
            8_000,
            start + Duration::from_millis(1_000),
        );
        assert!(!expire_sound_badge(
            &mut badges,
            "@a:b.fr",
            start + Duration::from_millis(5_000)
        ));
        assert_eq!(badges.len(), 2);
        // Bob's timer only removes Bob.
        assert!(expire_sound_badge(
            &mut badges,
            "@b:b.fr",
            start + Duration::from_millis(9_000)
        ));
        assert_eq!(badges.len(), 1);
        assert_eq!(badges[0].identity, "@a:b.fr");
        assert_eq!(badges[0].until, start + Duration::from_millis(9_000));
    }

    #[test]
    fn badge_trouve_par_id_matrix_meme_avec_suffixe_d_appareil() {
        let now = Instant::now();
        let badges = vec![
            SoundBadge {
                identity: "@a:b.fr:PORTABLE".into(),
                emoji: "🎉".into(),
                until: now + Duration::from_millis(5_000),
            },
            SoundBadge {
                identity: "@a:b.fr:PC".into(),
                emoji: "🎬".into(),
                until: now + Duration::from_millis(9_000),
            },
            SoundBadge {
                identity: "@c:b.fr".into(),
                emoji: "🔊".into(),
                until: now + Duration::from_millis(1_000),
            },
        ];
        // Two devices of the same account: the badge that lives the longest.
        assert_eq!(badge_emoji_at(&badges, "@a:b.fr", now), Some("🎬"));
        // An expired badge no longer paints, even before it is purged.
        assert_eq!(badge_emoji_at(&badges, "@c:b.fr", now), Some("🔊"));
        assert_eq!(
            badge_emoji_at(&badges, "@c:b.fr", now + Duration::from_millis(1_001)),
            None
        );
        assert_eq!(badge_emoji_at(&badges, "@b:b.fr", now), None);
    }

    #[test]
    fn changement_de_salon_ou_deconnexion_vide_les_badges() {
        let mut state = VoiceSnapshot {
            sound_badges: vec![SoundBadge {
                identity: "@a:b.fr:DEVICE".into(),
                emoji: "🎉".into(),
                until: Instant::now() + Duration::from_secs(30),
            }],
            ..Default::default()
        };
        assert_eq!(state.sound_emoji("@a:b.fr"), Some("🎉"));
        // Same exit as `Disconnected` and `leave_inner`: nothing survives.
        reset_sound_badges(&mut state);
        assert!(state.sound_badges.is_empty());
        assert_eq!(state.sound_emoji("@a:b.fr"), None);
    }

    /// Two devices of the same account: the badge of one must never show on the
    /// line of the other.
    #[test]
    fn le_badge_de_son_est_lu_par_identite_exacte() {
        let now = Instant::now();
        let state = VoiceSnapshot {
            sound_badges: vec![SoundBadge {
                identity: "@a:b.fr:PC".into(),
                emoji: "🎉".into(),
                until: now + Duration::from_secs(30),
            }],
            ..Default::default()
        };
        assert_eq!(state.sound_emoji_exact("@a:b.fr:PC"), Some("🎉"));
        assert_eq!(state.sound_emoji_exact("@a:b.fr:TEL"), None);
        assert_eq!(state.sound_emoji_exact("@a:b.fr"), None);
        // The aggregated reading stays that of the account outside a call.
        assert_eq!(state.sound_emoji("@a:b.fr"), Some("🎉"));
    }

    #[test]
    fn matrix_identifiers_are_recognised_and_display_names_are_not() {
        assert!(looks_like_matrix_id("@a:b.fr"));
        assert!(looks_like_matrix_id("@a:b.fr:DEVICE"));
        assert!(!looks_like_matrix_id("Alice"));
        assert!(!looks_like_matrix_id("alice@b.fr"));
        assert!(!looks_like_matrix_id("@a"));
        assert!(!looks_like_matrix_id("@a:"));
        assert!(!looks_like_matrix_id("@:b.fr"));
    }

    #[test]
    fn display_name_prefers_the_room_name_then_skips_identifiers() {
        let mut names = HashMap::new();
        names.insert("@a:b.fr".to_owned(), "Alice".to_owned());
        assert_eq!(
            resolve_display_name(&names, "@a:b.fr:DEVICE", "@a:b.fr"),
            "Alice"
        );
        // A name of the map that is an identifier does not hide the LiveKit name.
        names.insert("@c:d.fr".to_owned(), "@c:d.fr".to_owned());
        assert_eq!(
            resolve_display_name(&names, "@c:d.fr", "Carol"),
            "Carol"
        );
        // LiveKit name reduced to the identifier: fallback to the local part.
        assert_eq!(
            resolve_display_name(&HashMap::new(), "@narkow:sionchat.fr:APPAREIL", "@narkow:sionchat.fr"),
            "narkow"
        );
        // Without any source of a name, the non-Matrix identity stays readable.
        assert_eq!(
            resolve_display_name(&HashMap::new(), "participant-1", ""),
            "participant-1"
        );
        // A usable LiveKit name is kept when the map is empty.
        assert_eq!(
            resolve_display_name(&HashMap::new(), "@d:e.fr", "  Dave  "),
            "Dave"
        );
    }

    #[test]
    fn audio_selection_skips_placeholders_and_recovers_from_an_unplugged_device() {
        let devices = [
            ("", ""),
            ("default", "Microphone système"),
            ("headset", "Casque"),
        ];
        let choose = |id: &str, name: &str| {
            super::choose_audio_device(devices.into_iter(), id, name, |d| (d.0, d.1))
        };
        assert_eq!(choose("headset", "Casque"), Some((devices[2], false)));
        assert_eq!(choose("unplugged", "Casque Bluetooth"), Some((devices[1], false)));
        assert_eq!(choose("", ""), Some((devices[1], false)));
        // Changed identifier (Windows): the headset is found by its name.
        assert_eq!(choose("old-headset-id", "Casque"), Some((devices[2], true)));
        assert_eq!(
            super::choose_audio_device([("", "")].into_iter(), "", "", |d| (d.0, d.1)),
            None
        );
    }

    #[test]
    fn prepare_audio_laisse_la_capture_arretee_pour_le_moteur_vocal() {
        use crate::config::Preferences;
        // No ADM (CI without PulseAudio): nothing to prove here.
        let Ok(audio) = super::PlatformAudio::new() else {
            return;
        };
        let has_input = audio
            .recording_devices()
            .take(64)
            .any(|d| !d.name.is_empty() || !d.id.as_str().is_empty());
        drop(audio);
        if !has_input {
            return;
        }
        let audio = super::prepare_audio(&Preferences::default()).expect("préparation audio");
        // The first PeerConnection calls adm_helpers::Init ->
        // SetRecordingDevice(0), refused by the PulseAudio ADM when the capture
        // is already initialised: prepare_audio must therefore not start it.
        assert!(!audio.is_recording_initialized());
        // And the capture must still be able to start right after.
        assert!(audio.start_recording().is_ok());
        let _ = audio.stop_recording();
    }

    /// Connections leaked to the audio server (saturated PipeWire): opening,
    /// rebuilding then freeing the audio engine must not pile up connections.
    /// Real audio server, to be run alone: `run-gpui.sh --test
    /// moteur_audio_sans_fuite -- --ignored`.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "serveur audio réel, à lancer seul"]
    fn moteur_audio_sans_fuite_de_connexion() {
        let connexions = || crate::gpu_memory::audio_connections().pulse;
        let depart = connexions();
        let mut liberes = Vec::new();
        for cycle in 1..=5 {
            let Ok(audio) = super::PlatformAudio::new() else {
                return;
            };
            let ouvert = connexions();
            for essai in 1..=3 {
                let avant = crate::gpu_memory::pulse_socket_ids();
                audio.restart().expect("reconstruction du moteur audio");
                let apres = crate::gpu_memory::pulse_socket_ids();
                assert_eq!(
                    connexions(),
                    ouvert,
                    "cycle {cycle}, reconstruction {essai} : connexion en trop"
                );
                // A real rebuilding: new connection, old one closed.
                assert!(
                    avant.iter().all(|id| !apres.contains(id)),
                    "cycle {cycle}, reconstruction {essai} : connexion inchangée {avant:?}"
                );
            }
            drop(audio);
            let libere = connexions();
            eprintln!(
                "cycle {cycle} : départ {depart}, moteur ouvert {ouvert}, libéré {libere}"
            );
            liberes.push(libere);
        }
        assert!(
            liberes.windows(2).all(|paire| paire[1] <= paire[0]),
            "connexions accumulées d'un cycle à l'autre : {liberes:?}"
        );
    }

    /// Call entered muted, up to the sound received by a second local
    /// connection: `close_muted_capture` closes the capture that WebRTC opened,
    /// then unmuting is enough to be heard. Also proves what WebRTC does by
    /// itself, on which the fix relies. Real audio server whose default
    /// microphone plays a continuous sound: `run-gpui.sh --test
    /// micro_coupe_a_l_entree -- --ignored --nocapture`.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "serveur audio réel avec un son continu au micro"]
    async fn micro_coupe_a_l_entree_la_capture_se_ferme_puis_revient() {
        use super::{LocalAudioTrack, PlatformAudio, StreamExt, close_muted_capture};
        use livekit::rtc_engine::lk_runtime::LkRuntime;
        use livekit::webrtc::{
            audio_stream::native::NativeAudioStream,
            media_stream_track::MediaStreamTrack,
            peer_connection::{AnswerOptions, OfferOptions},
            peer_connection_factory::RtcConfiguration,
        };
        use std::sync::{Arc, Mutex};
        use std::time::{Duration, Instant};

        super::configure_processing(&crate::config::Preferences::default());
        sion_native_audio::set_device_capture_allowed(true);
        let runtime = LkRuntime::instance();
        let audio = PlatformAudio::new().expect("serveur audio");
        let connection = || {
            runtime
                .pc_factory()
                .create_peer_connection(RtcConfiguration::default())
                .unwrap()
        };
        let (sender, receiver) = (connection(), connection());
        for (from, to) in [(&sender, &receiver), (&receiver, &sender)] {
            let (found, mut candidates) = tokio::sync::mpsc::unbounded_channel();
            from.on_ice_candidate(Some(Box::new(move |c| drop(found.send(c)))));
            let to = to.clone();
            tokio::spawn(async move {
                while let Some(candidate) = candidates.recv().await {
                    let _ = to.add_ice_candidate(candidate).await;
                }
            });
        }
        // Date of the last received frame that carries sound.
        let heard = Arc::new(Mutex::new(None::<Instant>));
        let ears = heard.clone();
        let tokio = tokio::runtime::Handle::current();
        receiver.on_track(Some(Box::new(move |event| {
            let MediaStreamTrack::Audio(track) = event.track else {
                return;
            };
            let ears = ears.clone();
            tokio.spawn(async move {
                let mut frames = NativeAudioStream::new(track, 48_000, 1);
                while let Some(frame) = frames.next().await {
                    if frame.data.iter().any(|sample| sample.abs() > 300) {
                        *ears.lock().unwrap() = Some(Instant::now());
                    }
                }
            });
        })));

        // Same order as `connect`: capture opened, track muted, then published.
        audio.start_recording().unwrap();
        let track = LocalAudioTrack::create_audio_track("microphone", audio.rtc_source());
        track.mute();
        sender
            .add_track(MediaStreamTrack::Audio(track.rtc_track()), &["sion"])
            .unwrap();
        let offer = sender.create_offer(OfferOptions::default()).await.unwrap();
        sender.set_local_description(offer.clone()).await.unwrap();
        receiver.set_remote_description(offer).await.unwrap();
        let answer = receiver
            .create_answer(AnswerOptions::default())
            .await
            .unwrap();
        receiver.set_local_description(answer.clone()).await.unwrap();
        sender.set_remote_description(answer).await.unwrap();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(audio.is_recording_initialized(), "WebRTC a changé : correctif inutile ?");
        assert!(close_muted_capture(&audio, &track).unwrap());
        assert!(!close_muted_capture(&audio, &track).unwrap());

        for pause in [1, 5, 15] {
            tokio::time::sleep(Duration::from_secs(pause)).await;
            assert!(!audio.is_recording_initialized());
            assert!(heard.lock().unwrap().is_none(), "son reçu micro coupé");
            let start = Instant::now();
            track.unmute();
            assert!(!close_muted_capture(&audio, &track).unwrap());
            while heard.lock().unwrap().is_none() {
                assert!(start.elapsed() < Duration::from_secs(5), "aucun son reçu");
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            eprintln!("fermé {pause} s : son reçu en {:?}", start.elapsed());
            tokio::time::sleep(Duration::from_secs(1)).await;
            track.mute();
            // What is still on its way.
            tokio::time::sleep(Duration::from_secs(1)).await;
            *heard.lock().unwrap() = None;
        }
        sender.close();
        receiver.close();
    }

    /// Reproduces the exact condition of "Unable to set recording device": the
    /// PulseAudio ADM refuses SetRecordingDevice as long as the capture is
    /// initialised (audio_device_pulse_linux.cc returns -1).
    #[cfg(target_os = "linux")]
    #[test]
    fn l_adm_refuse_un_changement_de_micro_pendant_la_capture() {
        let Ok(audio) = super::PlatformAudio::new() else {
            return;
        };
        let Some(device) = audio
            .recording_devices()
            .take(64)
            .find(|d| !d.name.is_empty() || !d.id.as_str().is_empty())
        else {
            return;
        };
        if audio.start_recording().is_err() {
            return;
        }
        assert!(
            audio.set_recording_device(&device.id).is_err(),
            "l'ADM doit refuser le changement pendant la capture"
        );
        let _ = audio.stop_recording();
        assert!(
            audio.set_recording_device(&device.id).is_ok(),
            "capture arrêtée, le changement doit passer"
        );
    }
    #[test]
    fn repeated_speaker_updates_only_emit_changed_identities() {
        use crate::{
            backend::Event,
        };
        let directory = tempfile::tempdir().unwrap();
        let (backend, receiver) = crate::test_support::backend(directory.path());
        // VoiceService publishes its initial capture-gate state during new().
        while receiver.try_recv().is_ok() {}
        backend.runtime.block_on(async {
            for _ in 0..100 {
                backend
                    .voice
                    .change(|state| state.speakers = vec!["@speaking:sion.test".into()])
                    .await;
            }
            backend.voice.change(|state| state.speakers.clear()).await;
            let mut changes = vec![];
            while let Ok(event) = receiver.try_recv() {
                if let Event::Voice(super::VoiceEvent::State(state)) = event {
                    changes.push(state.speakers);
                }
            }
            assert_eq!(
                changes,
                vec![vec!["@speaking:sion.test".to_owned()], vec![]]
            );
            backend.events.close();
            backend.voice.leave().await;
        });
    }
    #[test]
    fn reconnect_and_leave_close_capture_before_the_command_worker_runs() {
        use super::VoiceCommand;
        use crate::config::Preferences;
        use std::sync::atomic::Ordering;
        let directory = tempfile::tempdir().unwrap();
        let preferences = Preferences {
            push_to_talk: true,
            ..Default::default()
        };
        let (backend, _) = crate::test_support::backend_with(directory.path(), &preferences);
        backend.runtime.block_on(async {
            backend.voice.generation.store(1, Ordering::Release);
            backend.voice.capture_generation.store(1, Ordering::Release);
            backend.voice.dispatch(VoiceCommand::Push(true));
            assert!(sion_native_audio::device_capture_allowed());
            backend.voice.dispatch(VoiceCommand::Push(false));
            assert!(!sion_native_audio::device_capture_allowed());
            backend.voice.dispatch(VoiceCommand::Push(true));
            backend
                .voice
                .dispatch(VoiceCommand::Join("!new:invalid".into()));
            assert!(!sion_native_audio::device_capture_allowed());
            backend.voice.dispatch(VoiceCommand::Push(true));
            assert!(!sion_native_audio::device_capture_allowed());
            backend.voice.dispatch(VoiceCommand::Leave);
            backend.voice.dispatch(VoiceCommand::Mute(false));
            assert!(!sion_native_audio::device_capture_allowed());
            backend.events.close();
            backend.voice.leave().await;
        });
    }
    #[test]
    fn meme_cancellation_applies_before_commands_or_downloads_finish() {
        use super::VoiceCommand;
        use crate::{config::Preferences, meme_overlay::Requete};
        let directory = tempfile::tempdir().unwrap();
        let preferences = Preferences::default();
        let (backend, _) = crate::test_support::backend_with(directory.path(), &preferences);
        let voice = &backend.voice;
        backend.runtime.block_on(async {
            let request = Requete::prendre().unwrap();
            let token = request.jeton();
            voice.dispatch(VoiceCommand::Mute(true));
            assert!(
                !token.annule(),
                "Couper le micro ne coupe pas les mèmes reçus"
            );
            voice.dispatch(VoiceCommand::Deafen(true));
            assert!(token.annule());
            assert!(!voice.meme_allowed(0));
            voice.dispatch(VoiceCommand::Deafen(false));
            assert!(
                token.annule(),
                "Réactiver le son ne ressuscite pas une lecture"
            );
            voice
                .play_meme(
                    request,
                    "mxc://invalid/must-not-download",
                    1.,
                    "Test".into(),
                    0,
                )
                .await
                .unwrap();

            let request = Requete::prendre().unwrap();
            let token = request.jeton();
            let mut disabled = preferences.clone();
            disabled.memeboard_enabled = false;
            voice.dispatch(VoiceCommand::Devices(disabled));
            assert!(token.annule());
            assert!(!voice.meme_allowed(0));
            voice.dispatch(VoiceCommand::Devices(preferences.clone()));
            assert!(token.annule());
            drop(request);

            let request = Requete::prendre().unwrap();
            let token = request.jeton();
            voice.dispatch(VoiceCommand::Leave);
            assert!(token.annule());
            assert!(!voice.meme_allowed(0), "L’ancienne génération est périmée");
            drop(request);
            backend.events.close();
            voice.leave().await;
        });
    }
    #[tokio::test]
    async fn aborting_the_event_loop_stops_its_video_tasks() {
        struct Finished(Option<tokio::sync::oneshot::Sender<()>>);
        impl Drop for Finished {
            fn drop(&mut self) {
                if let Some(sender) = self.0.take() {
                    let _ = sender.send(());
                }
            }
        }
        let (ready, started) = tokio::sync::oneshot::channel();
        let (done, stopped) = tokio::sync::oneshot::channel();
        let owner = tokio::spawn(async move {
            let mut tasks = VideoTasks::default();
            tasks.insert(
                "camera:test".into(),
                tokio::spawn(async move {
                    let _finished = Finished(Some(done));
                    let _ = ready.send(());
                    std::future::pending::<()>().await;
                }),
                Arc::new(AtomicBool::new(false)),
            );
            std::future::pending::<()>().await;
        });
        started.await.unwrap();
        owner.abort();
        let _ = owner.await;
        tokio::time::timeout(std::time::Duration::from_secs(2), stopped)
            .await
            .unwrap()
            .unwrap();
    }

    /// Builds the real content of a `com.sion.transcript.session` for the test:
    /// no data of a room, only the shape expected by the router of
    /// `backend.rs`.
    fn session_event(
        action: &str,
        id: &str,
        ts: i64,
    ) -> sion_matrix::EvenementSion {
        sion_matrix::EvenementSion {
            salon: "!vocal:sion.test".into(),
            event_id: format!("$session-{action}-{id}"),
            type_: "com.sion.transcript.session".into(),
            sender: "@alice:sion.test".into(),
            ts,
            content: serde_json::json!({ "action": action, "id": id, "ts": ts, "v": 1 }),
        }
    }

    /// A peer is transcribed (their session and segments arrive through Matrix)
    /// but no `sion-transcribe-arm` packet was received. The adopted `start`
    /// must be enough to start the LOCAL engine.
    #[test]
    fn une_session_adoptee_suffit_sans_pair_arme() {
        use crate::transcription::{SessionChange, Sessions, engine_should_run};
        let start = session_event("start", "session-a", 1_000);
        let parsed = transcript_session_event(&start).expect("start valide");
        let mut sessions = Sessions::default();
        assert_eq!(
            sessions.absorb(&parsed, 2_000),
            SessionChange::Started
        );
        assert!(engine_should_run(true, None, sessions.current()));
        // Without a local consent, the session alone starts nothing.
        assert!(!engine_should_run(false, None, sessions.current()));
    }

    /// A v2 marker has the same useful content but a distinct type: the v1
    /// engine must never adopt it.
    #[test]
    fn un_marqueur_v2_n_est_pas_adopte_par_le_moteur_v1() {
        use crate::transcription::{Sessions, engine_should_run};
        let mut marqueur = session_event("start", "session-a", 1_000);
        marqueur.type_ = crate::transcription::V2_MARKER_EVENT_TYPE.into();
        assert!(transcript_session_event(&marqueur).is_none());
        let sessions = Sessions::default();
        assert!(sessions.current().is_none());
        assert!(!engine_should_run(true, None, sessions.current()));
    }

    #[test]
    fn un_end_puis_un_start_rejoue_ne_relance_pas_le_moteur() {
        use crate::transcription::{SessionChange, Sessions, engine_should_run};
        let mut sessions = Sessions::default();
        let start = transcript_session_event(&session_event("start", "session-a", 1_000)).unwrap();
        let end = transcript_session_event(&session_event("end", "session-a", 5_000)).unwrap();
        assert_eq!(sessions.absorb(&start, 6_000), SessionChange::Started);
        assert_eq!(sessions.absorb(&end, 6_000), SessionChange::Ended);
        // Late echo / replay of the history: does not bring it back.
        assert_eq!(sessions.absorb(&start, 6_000), SessionChange::Ignored);
        assert!(sessions.current().is_none());
        assert!(!engine_should_run(true, None, sessions.current()));
    }

    #[test]
    fn un_start_perime_ou_incomplet_ne_cree_aucune_session() {
        use crate::transcription::{SessionChange, Sessions};
        let mut sessions = Sessions::default();
        let stale = transcript_session_event(&session_event(
            "start",
            "session-old",
            0,
        ))
        .unwrap();
        assert_eq!(
            sessions.absorb(&stale, crate::transcription::SESSION_FRESHNESS_MS + 1),
            SessionChange::Ignored
        );
        assert!(sessions.current().is_none());

        let mut missing = session_event("start", "", 1_000);
        missing.content = serde_json::json!({ "action": "start", "ts": 1_000 });
        assert!(transcript_session_event(&missing).is_none());
        let mut unknown = session_event("pause", "session-a", 1_000);
        unknown.content = serde_json::json!({ "action": "pause", "id": "session-a", "ts": 1_000 });
        assert!(transcript_session_event(&unknown).is_none());
    }

    #[test]
    fn lidentite_locale_nest_jamais_un_pair_arme() {
        let mut peers = vec!["@bob:sion.test:PC".to_owned()];
        assert!(!note_remote_arm(
            Some("@me:sion.test:PC"),
            "@me:sion.test:PC",
            true,
            &mut peers
        ));
        assert_eq!(peers, vec!["@bob:sion.test:PC".to_owned()]);
        // Another device of the same account stays a peer: the armed peers are
        // indexed by complete LiveKit identity.
        assert!(note_remote_arm(
            Some("@me:sion.test:PC"),
            "@me:sion.test:PORTABLE",
            true,
            &mut peers
        ));
        assert_eq!(peers.len(), 2);
        // Repeated packet: no change, so no computation.
        assert!(!note_remote_arm(
            Some("@me:sion.test:PC"),
            "@me:sion.test:PORTABLE",
            true,
            &mut peers
        ));
        // A peer is disarmed, then an unknown one: only the first changes
        // anything.
        assert!(note_remote_arm(
            Some("@me:sion.test:PC"),
            "@me:sion.test:PORTABLE",
            false,
            &mut peers
        ));
        assert!(!note_remote_arm(
            Some("@me:sion.test:PC"),
            "@me:sion.test:PORTABLE",
            false,
            &mut peers
        ));
        assert_eq!(peers, vec!["@bob:sion.test:PC".to_owned()]);
    }

    #[test]
    fn un_second_appareil_du_meme_compte_ne_compte_pas_comme_second_participant() {
        let peers = vec!["@me:sion.test:PORTABLE".to_owned()];
        assert_eq!(
            distinct_remote_users(Some("@me:sion.test:PC"), &peers),
            0,
            "même compte, autre appareil : même consentement"
        );
        // Two distinct accounts, even when one has two devices.
        let peers = vec![
            "@me:sion.test:PORTABLE".to_owned(),
            "@bob:sion.test:PC".to_owned(),
            "@bob:sion.test:PORTABLE".to_owned(),
        ];
        assert_eq!(distinct_remote_users(Some("@me:sion.test:PC"), &peers), 1);
        // Two different accounts: the second participant is there.
        let peers = vec![
            "@bob:sion.test:PC".to_owned(),
            "@carol:sion.test:PC".to_owned(),
        ];
        assert_eq!(distinct_remote_users(Some("@me:sion.test:PC"), &peers), 2);
    }
}
