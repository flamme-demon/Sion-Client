//! Native LiveKit transport. MatrixRTC owns membership and media keys;
//! libwebrtc owns capture/playout and the shared Sion RNNoise processor.
use crate::i18n::t;
use anyhow::{Context, Result};
use futures_util::StreamExt;
use gpui::RenderImage;
use livekit::{
    e2ee::{
        E2eeOptions, EncryptionType,
        key_provider::{KeyDerivationAlgorithm, KeyProvider, KeyProviderOptions},
    },
    options::{AudioEncoding, TrackPublishOptions, VideoEncoding},
    prelude::*,
};
use serde_json::{Value, json};
use sion_matrix::{CoeurMatrix, Meme, Son};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use crate::{backend::Event, config::Preferences};

#[path = "voice_settings.rs"]
mod settings;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VoiceSnapshot {
    pub room: Option<String>,
    pub connecting: bool,
    pub reconnecting: bool,
    pub muted: bool,
    pub deafened: bool,
    pub sharing: bool,
    pub camera: bool,
    pub participants: Vec<String>,
    pub speakers: Vec<String>,
    pub local_speaking: bool,
    pub transcription_armed: bool,
    pub transcribing: bool,
    pub armed_peers: Vec<String>,
}

pub enum VoiceEvent {
    State(VoiceSnapshot),
    Frames,
    RemoveVideo(String),
    Devices(Value),
    AudioLevel(f32),
    MutedSpeak,
    Error(String),
    Played { event: String, meme: bool },
}

pub enum VoiceCommand {
    Join(String),
    Leave,
    ConnectionLost,
    Mute(bool),
    Deafen(bool),
    Share,
    ShareFailed(uuid::Uuid),
    Camera,
    CameraFailed(u64),
    Devices(Preferences),
    Enumerate,
    AudioSettings(bool),
    Sound(Son),
    Meme(Meme),
    Transcribe(Preferences),
    Push(bool),
    TranscriptSession(sion_matrix::EvenementSion),
    ModerationEvent(sion_matrix::EvenementSion),
    ParticipantVolumes(Preferences),
}

/// At most one unpresented frame per stream. A slow UI can never accumulate
/// a queue of decoded screen frames behind Matrix events.
pub struct FrameMailbox {
    frames: Mutex<HashMap<String, Arc<RenderImage>>>,
    pending: AtomicBool,
    events: async_channel::Sender<Event>,
}

impl FrameMailbox {
    fn new(events: async_channel::Sender<Event>) -> Self {
        Self {
            frames: Mutex::new(HashMap::new()),
            pending: AtomicBool::new(false),
            events,
        }
    }
    pub fn push(&self, key: String, frame: Arc<RenderImage>) {
        let mut frames = self.frames.lock().unwrap_or_else(|e| e.into_inner());
        if frames.len() < 8 || frames.contains_key(&key) {
            frames.insert(key, frame);
        }
        if !self.pending.swap(true, Ordering::AcqRel) {
            if self
                .events
                .try_send(Event::Voice(VoiceEvent::Frames))
                .is_err()
            {
                self.pending.store(false, Ordering::Release);
            }
        }
    }
    pub fn take(&self) -> HashMap<String, Arc<RenderImage>> {
        let mut frames = self.frames.lock().unwrap_or_else(|e| e.into_inner());
        self.pending.store(false, Ordering::Release);
        std::mem::take(&mut *frames)
    }
    fn clear(&self) {
        self.frames
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

struct Capture {
    stop: Arc<AtomicBool>,
    sid: Option<TrackSid>,
    audio_sid: Option<TrackSid>,
    id: uuid::Uuid,
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if self.audio_sid.is_some() {
            std::thread::spawn(crate::system_audio::system_audio_stop);
        }
    }
}

struct Camera {
    capture: crate::camera_capture::CameraCapture,
    sid: TrackSid,
    preview: tokio::task::JoinHandle<()>,
}
impl Drop for Camera {
    fn drop(&mut self) {
        self.preview.abort();
    }
}

struct Session {
    room: Arc<Room>,
    audio: PlatformAudio,
    audio_selection: [String; 2],
    audio_quality: String,
    microphone: LocalAudioTrack,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    capture: Option<Capture>,
    camera: Option<Camera>,
}

/// Tokio detaches dropped JoinHandles. Keep ownership even when the room's
/// event loop is itself aborted during leave or reconnect.
#[derive(Default)]
struct VideoTasks(HashMap<String, tokio::task::JoinHandle<()>>);
impl VideoTasks {
    fn insert(&mut self, key: String, task: tokio::task::JoinHandle<()>) {
        if let Some(previous) = self.0.remove(&key) {
            previous.abort();
        }
        if self.0.len() >= 8 {
            task.abort();
        } else {
            self.0.insert(key, task);
        }
    }
    fn remove(&mut self, key: &str) {
        if let Some(task) = self.0.remove(key) {
            task.abort();
        }
    }
}
impl Drop for VideoTasks {
    fn drop(&mut self) {
        for task in self.0.values() {
            task.abort();
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

pub struct VoiceService {
    core: Arc<CoeurMatrix>,
    events: async_channel::Sender<Event>,
    runtime: Arc<crate::runtime::Runtime>,
    directory: PathBuf,
    session: tokio::sync::Mutex<Option<Session>>,
    transition: tokio::sync::Mutex<()>,
    state: Mutex<VoiceSnapshot>,
    preferences: Mutex<Preferences>,
    controls: Mutex<crate::audio_controls::AudioControls>,
    commands: async_channel::Sender<(u64, VoiceCommand)>,
    generation: AtomicU64,
    capture_generation: AtomicU64,
    cancel_join: tokio::sync::Notify,
    transcript_id: Arc<Mutex<Option<String>>>,
    transcript_start: Mutex<i64>,
    keys: KeyProvider,
    own_key: Mutex<Option<sion_matrix::CleMedia>>,
    pub frames: Arc<FrameMailbox>,
    meme_times: Mutex<HashMap<String, std::time::Instant>>,
    cues: Arc<crate::cues::Player>,
    recent_kicks: Mutex<HashMap<String, std::time::Instant>>,
    settings_meter: Mutex<Option<settings::SettingsMeter>>,
    #[cfg(feature = "local-inference")]
    transcription: tokio::sync::Mutex<Option<crate::transcription::Session>>,
}

static CAMERA_SERVICE: OnceLock<Mutex<Weak<VoiceService>>> = OnceLock::new();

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
        let service = Arc::new(Self {
            core,
            events,
            runtime,
            frames,
            directory,
            session: tokio::sync::Mutex::new(None),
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
            cancel_join: tokio::sync::Notify::new(),
            transcript_id: Arc::new(Mutex::new(None)),
            transcript_start: Mutex::new(0),
            keys: KeyProvider::new(KeyProviderOptions {
                ratchet_window_size: 10,
                key_ring_size: 256,
                failure_tolerance: 10,
                key_derivation_algorithm: KeyDerivationAlgorithm::HKDF,
                ..Default::default()
            }),
            own_key: Mutex::new(None),
            meme_times: Mutex::new(HashMap::new()),
            cues: Arc::new(crate::cues::Player::default()),
            recent_kicks: Mutex::new(HashMap::new()),
            settings_meter: Mutex::new(None),
            #[cfg(feature = "local-inference")]
            transcription: tokio::sync::Mutex::new(None),
        });
        let weak = Arc::downgrade(&service);
        service.runtime.spawn(async move {
            while let Ok((generation, command)) = receiver.recv().await {
                let Some(service) = weak.upgrade() else { break };
                if generation != service.generation.load(Ordering::Acquire)
                    && !matches!(&command, VoiceCommand::AudioSettings(_))
                {
                    continue;
                }
                if let Err(error) = service.execute(command, generation).await {
                    service.emit(VoiceEvent::Error(format!("{error:#}"))).await;
                }
            }
        });
        service.refresh_capture_gate();
        service
    }

    pub fn dispatch(self: &Arc<Self>, command: VoiceCommand) {
        let updates_capture = matches!(
            &command,
            VoiceCommand::Mute(_)
                | VoiceCommand::Deafen(_)
                | VoiceCommand::Push(_)
                | VoiceCommand::Join(_)
                | VoiceCommand::Leave
                | VoiceCommand::Devices(_)
                | VoiceCommand::Transcribe(_)
        );
        let mut feedback = None;
        {
            let mut controls = self
                .controls
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let previous = *controls;
            match &command {
                VoiceCommand::Mute(value) => controls.muted = *value,
                VoiceCommand::Deafen(value) => controls.deafened = *value,
                VoiceCommand::Push(value) => controls.push(*value),
                VoiceCommand::Join(_) => {
                    controls.release();
                    if self
                        .preferences
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .join_muted
                    {
                        controls.muted = true;
                    }
                }
                VoiceCommand::Leave => controls.release(),
                VoiceCommand::Devices(preferences) | VoiceCommand::Transcribe(preferences) => {
                    controls.set_push_to_talk(preferences.push_to_talk);
                    *self
                        .preferences
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()) = preferences.clone();
                }
                VoiceCommand::ParticipantVolumes(preferences) => {
                    *self.preferences.lock().unwrap_or_else(|e| e.into_inner()) =
                        preferences.clone();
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
        if matches!(&command, VoiceCommand::Join(_) | VoiceCommand::Leave) {
            self.cues.cancel_automatic();
        }
        if let Some(cue) = feedback {
            self.play_cue(cue);
        }
        if matches!(&command, VoiceCommand::Leave)
            && self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .room
                .is_some()
        {
            self.play_cue(crate::cues::Cue::Leave);
        }
        if matches!(
            &command,
            VoiceCommand::Join(_)
                | VoiceCommand::Leave
                | VoiceCommand::ConnectionLost
                | VoiceCommand::Deafen(true)
        ) || matches!(&command, VoiceCommand::Devices(p) | VoiceCommand::Transcribe(p) if !p.memeboard_enabled)
        {
            crate::meme_overlay::arreter();
        }
        let generation = if matches!(command, VoiceCommand::Join(_) | VoiceCommand::Leave) {
            let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
            self.cancel_join.notify_waiters();
            generation
        } else {
            self.generation.load(Ordering::Acquire)
        };
        if updates_capture {
            self.refresh_capture_gate();
        }
        self.enqueue(generation, command);
    }

    fn enqueue(&self, generation: u64, command: VoiceCommand) {
        if self.commands.try_send((generation, command)).is_err() {
            let _ = self.events.try_send(Event::Voice(VoiceEvent::Error(
                t("gpui.ui.a_voice_operation_is_already_in_progress_try_again_in_a_moment").into(),
            )));
        }
    }

    fn refresh_capture_gate(&self) {
        let controls = self
            .controls
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let active = self.capture_generation.load(Ordering::Acquire);
        let allowed = active != 0
            && active == self.generation.load(Ordering::Acquire)
            && !controls.capture_muted();
        sion_native_audio::set_device_capture_allowed(allowed);
        #[cfg(feature = "local-inference")]
        sion_asr::note_native_mic_enabled(allowed);
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.muted = controls.capture_muted();
        state.deafened = controls.deafened;
        if !allowed {
            state.local_speaking = false;
        }
        let _ = self
            .events
            .try_send(Event::Voice(VoiceEvent::State(state.clone())));
    }

    pub fn play_cue(&self, cue: crate::cues::Cue) {
        let deafened = self
            .controls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .deafened;
        let preferences = self.preferences.lock().unwrap_or_else(|e| e.into_inner());
        self.cues.play(cue, &preferences, deafened);
    }

    async fn emit(&self, event: VoiceEvent) {
        let _ = self.events.send(Event::Voice(event)).await;
    }
    async fn change(&self, apply: impl FnOnce(&mut VoiceSnapshot)) {
        let snapshot = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let previous = state.clone();
            apply(&mut state);
            // LiveKit can report audio levels repeatedly while the same people
            // keep speaking. The UI displays identities, not those levels.
            if *state == previous {
                return;
            }
            state.clone()
        };
        self.emit(VoiceEvent::State(snapshot)).await;
    }

    async fn execute(self: &Arc<Self>, command: VoiceCommand, generation: u64) -> Result<()> {
        match command {
            VoiceCommand::ParticipantVolumes(_) => self.apply_participant_volumes().await,
            VoiceCommand::ModerationEvent(event) => {
                self.moderation_event(event, generation).await?
            }
            VoiceCommand::Join(room) => self.join(room, generation).await?,
            VoiceCommand::Leave | VoiceCommand::ConnectionLost => {
                let _transition = self.transition.lock().await;
                self.leave_inner().await;
            }
            VoiceCommand::Mute(_) | VoiceCommand::Deafen(_) | VoiceCommand::Push(_) => {
                self.apply_controls().await
            }
            VoiceCommand::Share => self.toggle_share().await?,
            VoiceCommand::ShareFailed(id) => {
                let current = self
                    .session
                    .lock()
                    .await
                    .as_ref()
                    .and_then(|session| session.capture.as_ref())
                    .is_some_and(|capture| capture.id == id);
                if current {
                    self.toggle_share().await?;
                    anyhow::bail!(t("gpui.ui.screen_sharing_was_canceled_or_interrupted"));
                }
            }
            VoiceCommand::Camera => self.toggle_camera().await?,
            VoiceCommand::CameraFailed(token) => {
                let failed = self
                    .session
                    .lock()
                    .await
                    .as_ref()
                    .and_then(|session| session.camera.as_ref())
                    .is_some_and(|camera| camera.capture.matches_token(token));
                if failed {
                    self.toggle_camera().await?;
                    anyhow::bail!(t("gpui.ui.the_camera_stopped_transmitting"));
                }
            }
            VoiceCommand::Devices(_) => {
                let preferences = self
                    .preferences
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone();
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
                        tokio::task::spawn_blocking(move || {
                            configure_devices(&audio, &next, Some(&old))
                        })
                        .await??;
                        session.audio_selection = requested;
                    }
                    settings::update_quality(session, &preferences.audio_quality).await?;
                }
                self.update_meter_devices(&preferences).await?;
                let settings =
                    serde_json::from_value(preferences.camera_settings).unwrap_or_default();
                tokio::task::spawn_blocking(move || {
                    crate::camera_effects::control().configure(settings)
                })
                .await?
                .map_err(anyhow::Error::msg)?;
                self.apply_controls().await;
            }
            VoiceCommand::Enumerate => {
                let devices = tokio::task::spawn_blocking(|| -> Result<Value> {
                    let audio = PlatformAudio::new().map_err(|e| anyhow::anyhow!(e.to_string()))?;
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
                    let cameras = crate::camera_capture::devices(&crate::tools::resolve("ffmpeg"))
                        .unwrap_or_default();
                    Ok(json!({ "input": inputs, "output": outputs, "camera": cameras }))
                })
                .await??;
                self.emit(VoiceEvent::Devices(devices)).await;
            }
            VoiceCommand::AudioSettings(active) => self.set_audio_settings(active).await?,
            VoiceCommand::Sound(sound) => {
                self.play_sound(&sound.mxc_url, sound.gain as f32).await?;
                self.publish("sion-soundboard", json!({ "mxc": sound.mxc_url, "emoji": sound.emoji, "duration": sound.duration.unwrap_or(3000), "gain": sound.gain })).await?;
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
                            let name = local.name();
                            if name.trim().is_empty() {
                                local.identity().to_string()
                            } else {
                                name
                            }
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
                    self.publish("sion-memeboard", json!({ "mxc": meme.mxc_url, "emoji": "🎬", "duration": meme.duration_ms.unwrap_or(10000).min(10000), "gain": meme.gain })).await?;
                    self.emit(VoiceEvent::Played {
                        event: meme.event_id,
                        meme: true,
                    })
                    .await;
                } else {
                    anyhow::bail!(t("gpui.ui.wait_a_few_seconds_before_playing_another_meme"));
                }
            }
            VoiceCommand::Transcribe(preferences) => {
                anyhow::ensure!(
                    self.state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .room
                        .is_some(),
                    t("gpui.ui.join_a_voice_channel_to_participate_in_transcription")
                );
                *self.preferences.lock().unwrap_or_else(|e| e.into_inner()) = preferences;
                self.change(|state| state.transcription_armed = !state.transcription_armed)
                    .await;
                let armed = self
                    .state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .transcription_armed;
                self.publish("sion-transcribe-arm", json!({ "armed": armed }))
                    .await?;
                self.update_transcription().await?;
            }
            VoiceCommand::TranscriptSession(event) => {
                if self
                    .state
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .room
                    .as_deref()
                    != Some(&event.salon)
                {
                    return Ok(());
                }
                let id = event.content["id"].as_str().unwrap_or_default();
                let timestamp = event.content["ts"].as_i64().unwrap_or_default();
                if id.is_empty()
                    || chrono::Utc::now().timestamp_millis() - timestamp > 12 * 3600 * 1000
                {
                    return Ok(());
                }
                if event.content["action"] == "start" {
                    let mut current = self
                        .transcript_id
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    let mut started = self
                        .transcript_start
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    if current.is_none()
                        || timestamp < *started
                        || (timestamp == *started && current.as_deref().is_some_and(|old| id < old))
                    {
                        *current = Some(id.into());
                        *started = timestamp;
                    }
                } else if event.content["action"] == "end" {
                    let matches = self
                        .transcript_id
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .as_deref()
                        == Some(id);
                    if matches {
                        self.transcript_id
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .take();
                        self.change(|state| state.transcription_armed = false).await;
                        self.publish("sion-transcribe-arm", json!({ "armed": false }))
                            .await?;
                        self.update_transcription().await?;
                    }
                }
            }
        }
        Ok(())
    }

    async fn apply_controls(&self) {
        let controls = *self
            .controls
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some(session) = self.session.lock().await.as_ref() {
            for participant in session.room.remote_participants().values() {
                for publication in participant.track_publications().values() {
                    if publication.kind() == TrackKind::Audio {
                        publication.set_subscribed(!controls.deafened);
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
        // Enable platform ADM before LiveKit creates its peer connection.
        // A provisional or missing device must be handled before joining,
        // rather than aborting after membership and remote tracks are live.
        let preferences = self
            .preferences
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        configure_processing(&preferences);
        let audio_preferences = preferences.clone();
        let audio =
            tokio::task::spawn_blocking(move || initialize_audio(&audio_preferences)).await??;
        let mut key_events = self.core.cles_voix();
        let connection = self.core.rejoindre_voix(&room_id).await?;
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
        let (room, mut events) = tokio::time::timeout(
            Duration::from_secs(40),
            Room::connect(&connection.url, &connection.jeton, options),
        )
        .await??;
        let room = Arc::new(room);
        let microphone = LocalAudioTrack::create_audio_track("microphone", audio.rtc_source());
        let desired = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if desired.muted || desired.deafened {
            microphone.mute();
        }
        room.local_participant()
            .publish_track(
                LocalTrack::Audio(microphone.clone()),
                TrackPublishOptions {
                    source: TrackSource::Microphone,
                    audio_encoding: Some(AudioEncoding {
                        max_bitrate: settings::audio_bitrate(&preferences.audio_quality),
                    }),
                    ..Default::default()
                },
            )
            .await?;
        let identity = room.local_participant().identity().to_string();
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
        let event_room = room.clone();
        let local_identity = identity.clone();
        let event_task = self.runtime.spawn(async move {
            let mut videos = VideoTasks::default();
            let mut participants = HashSet::new();
            while let Some(event) = events.recv().await {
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
                                if publication.source() == TrackSource::Microphone {
                                    if let Some(RemoteTrack::Audio(track)) = publication.track() {
                                        service.apply_participant_gain(
                                            &participant.identity().to_string(),
                                            &track,
                                        );
                                    }
                                }
                                if let Some(RemoteTrack::Video(track)) = publication.track() {
                                    let key = video_key(
                                        &participant.identity().to_string(),
                                        publication.source(),
                                    );
                                    let handle = service.video_pump(key.clone(), track.rtc_track());
                                    videos.insert(key, handle);
                                }
                            }
                        }
                        service
                            .change(|state| {
                                state.participants = participants.iter().cloned().collect()
                            })
                            .await;
                    }
                    RoomEvent::ParticipantConnected(participant) => {
                        if participants.insert(participant.identity().to_string())
                            && service
                                .state
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .room
                                .is_some()
                        {
                            service.play_cue(crate::cues::Cue::Join);
                        }
                        service
                            .change(|state| {
                                state.participants = participants.iter().cloned().collect()
                            })
                            .await;
                    }
                    RoomEvent::ParticipantDisconnected(participant) => {
                        let id = participant.identity().to_string();
                        if participants.remove(&id) {
                            if !service.recently_kicked(&id) {
                                service.play_cue(match participant.disconnect_reason() {
                                    livekit::prelude::DisconnectReason::ParticipantRemoved => {
                                        crate::cues::Cue::MemberKicked
                                    }
                                    livekit::prelude::DisconnectReason::ConnectionTimeout
                                    | livekit::prelude::DisconnectReason::SignalClose
                                    | livekit::prelude::DisconnectReason::MediaFailure => {
                                        crate::cues::Cue::Timeout
                                    }
                                    _ => crate::cues::Cue::Leave,
                                });
                            }
                        }
                        for key in [id.clone(), format!("camera:{id}")] {
                            videos.remove(&key);
                            service.emit(VoiceEvent::RemoveVideo(key)).await;
                        }
                        service
                            .change(|state| {
                                state.participants = participants.iter().cloned().collect()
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
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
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
                    RoomEvent::TrackSubscribed {
                        track,
                        publication,
                        participant,
                    } => {
                        if let RemoteTrack::Audio(track) = &track {
                            if publication.source() == TrackSource::Microphone {
                                service.apply_participant_gain(
                                    &participant.identity().to_string(),
                                    track,
                                );
                            }
                        }
                        if let RemoteTrack::Video(track) = track {
                            let key = video_key(
                                &participant.identity().to_string(),
                                publication.source(),
                            );
                            videos.insert(key.clone(), service.video_pump(key, track.rtc_track()));
                        } else if service
                            .state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .deafened
                        {
                            publication.set_subscribed(false);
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
                            videos.remove(&key);
                            service.emit(VoiceEvent::RemoveVideo(key)).await;
                        }
                    }
                    RoomEvent::Reconnecting => {
                        service.change(|state| state.reconnecting = true).await
                    }
                    RoomEvent::Reconnected => {
                        service.core.republier_voix().await;
                        service.change(|state| state.reconnecting = false).await;
                    }
                    RoomEvent::Disconnected { reason } => {
                        if generation != service.generation.load(Ordering::Acquire) {
                            break;
                        }
                        service.cues.cancel_automatic();
                        service.play_cue(
                            if reason == livekit::DisconnectReason::ParticipantRemoved {
                                crate::cues::Cue::Kick
                            } else {
                                crate::cues::Cue::Timeout
                            },
                        );
                        service.capture_generation.store(0, Ordering::Release);
                        service.refresh_capture_gate();
                        service
                            .change(|state| {
                                state.room = None;
                                state.reconnecting = false;
                                state.sharing = false;
                                state.camera = false;
                            })
                            .await;
                        service
                            .emit(VoiceEvent::Error(crate::i18n::args(
                                "gpui.callInterrupted",
                                &[("reason", format!("{reason:?}"))],
                            )))
                            .await;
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
                        if topic.as_deref() == Some("sion-transcribe-arm") {
                            if let Some(participant) = participant {
                                let identity = participant.identity().to_string();
                                service
                                    .change(|state| {
                                        state.armed_peers.retain(|peer| peer != &identity);
                                        if data["armed"] == true {
                                            state.armed_peers.push(identity);
                                        }
                                    })
                                    .await;
                                if let Err(error) = service.update_transcription().await {
                                    service.emit(VoiceEvent::Error(error.to_string())).await;
                                }
                            }
                            continue;
                        }
                        if service
                            .state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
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
                                let name = participant.name();
                                if name.trim().is_empty() {
                                    participant.identity().to_string()
                                } else {
                                    name
                                }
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
                        service.runtime.clone().spawn(async move {
                            let result = match topic.as_deref() {
                                Some("sion-soundboard") => {
                                    service
                                        .play_sound(
                                            &source,
                                            data["gain"].as_f64().unwrap_or(1.).clamp(0., 3.)
                                                as f32,
                                        )
                                        .await
                                }
                                Some("sion-memeboard") => {
                                    service
                                        .play_meme(
                                            request.expect("réservation du mème"),
                                            &source,
                                            data["gain"].as_f64().unwrap_or(1.).clamp(0., 3.)
                                                as f32,
                                            sender_name,
                                            generation,
                                        )
                                        .await
                                }
                                _ => Ok(()),
                            };
                            if let Err(error) = result {
                                log::warn!("Lecture reçue : {error}");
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
                let alert = {
                    let controls = service.controls.lock().unwrap_or_else(|e| e.into_inner());
                    let preferences = service
                        .preferences
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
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
        *self.session.lock().await = Some(Session {
            room,
            audio,
            audio_selection: [
                preferences.input_device.clone(),
                preferences.output_device.clone(),
            ],
            audio_quality: preferences.audio_quality.clone(),
            microphone,
            tasks: vec![key_task, event_task, meter_task],
            capture: None,
            camera: None,
        });
        *CAMERA_SERVICE
            .get_or_init(|| Mutex::new(Weak::new()))
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(self);
        self.change(|state| {
            state.room = Some(room_id);
            state.connecting = false;
        })
        .await;
        self.capture_generation.store(generation, Ordering::Release);
        self.refresh_capture_gate();
        self.play_cue(crate::cues::Cue::Join);
        log::info!("[Sion GPUI] appel connecté : {identity}");
        Ok(())
    }

    fn apply_participant_gain(&self, identity: &str, track: &RemoteAudioTrack) {
        let preferences = self.preferences.lock().unwrap_or_else(|e| e.into_inner());
        let gain = preferences.participant_gain(identity);
        if !track.rtc_track().set_volume(gain as f64) {
            log::warn!("Volume individuel refusé par WebRTC");
        }
    }

    async fn apply_participant_volumes(&self) {
        if let Some(session) = self.session.lock().await.as_ref() {
            for participant in session.room.remote_participants().values() {
                for publication in participant.track_publications().values() {
                    if publication.source() == TrackSource::Microphone {
                        if let Some(RemoteTrack::Audio(track)) = publication.track() {
                            self.apply_participant_gain(
                                &participant.identity().to_string(),
                                &track,
                            );
                        }
                    }
                }
            }
        }
    }

    fn recently_kicked(&self, id: &str) -> bool {
        self.recent_kicks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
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
        if self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .room
            .as_ref()
            != Some(&event.salon)
        {
            return Ok(());
        }
        let details = self.core.details_salon(&event.salon).await?;
        if generation != self.generation.load(Ordering::Acquire)
            || self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .room
                .as_ref()
                != Some(&event.salon)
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
            let mut recent = self.recent_kicks.lock().unwrap_or_else(|e| e.into_inner());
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
            self.play_cue(crate::cues::Cue::Kick);
            crate::meme_overlay::arreter();
            let _transition = self.transition.lock().await;
            if self.generation.load(Ordering::Acquire) == generation + 1 {
                self.leave_inner().await;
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
            *self.own_key.lock().unwrap_or_else(|e| e.into_inner()) = Some(key.clone());
            if let Some(room) = room {
                for ((identity, _), cryptor) in room.e2ee_manager().frame_cryptors() {
                    if identity.as_str() == key.identite {
                        cryptor.set_key_index(key.index as i32);
                    }
                }
            }
        }
    }

    pub async fn leave(&self) {
        self.cues.cancel_automatic();
        crate::meme_overlay::arreter();
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.cancel_join.notify_waiters();
        self.controls
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .release();
        self.refresh_capture_gate();
        let _transition = self.transition.lock().await;
        self.leave_inner().await;
    }
    async fn leave_inner(&self) {
        crate::meme_overlay::arreter();
        self.capture_generation.store(0, Ordering::Release);
        self.refresh_capture_gate();
        {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.transcription_armed = false;
            state.armed_peers.clear();
        }
        #[cfg(feature = "local-inference")]
        if let Some(transcription) = self.transcription.lock().await.take() {
            let _ = tokio::task::spawn_blocking(move || transcription.stop()).await;
        }
        if let Some(mut session) = self.session.lock().await.take() {
            if let Some(mut capture) = session.capture.take() {
                capture.stop.store(true, Ordering::Release);
                if capture.audio_sid.take().is_some() {
                    let _ =
                        tokio::task::spawn_blocking(crate::system_audio::system_audio_stop).await;
                }
            }
            session.camera.take();
            for task in &session.tasks {
                task.abort();
            }
            let _ = tokio::time::timeout(Duration::from_secs(5), session.room.close()).await;
        }
        self.core.quitter_voix().await;
        self.transcript_id
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        self.frames.clear();
        self.change(|state| {
            let (muted, deafened) = (state.muted, state.deafened);
            *state = VoiceSnapshot {
                muted,
                deafened,
                ..Default::default()
            };
        })
        .await;
    }

    fn video_pump(
        &self,
        key: String,
        track: livekit::webrtc::video_track::RtcVideoTrack,
    ) -> tokio::task::JoinHandle<()> {
        let mailbox = self.frames.clone();
        self.runtime.spawn(async move {
            use livekit::webrtc::video_frame::{
                VideoBuffer, VideoFormatType, native::VideoFrameBufferExt,
            };
            let mut stream = livekit::webrtc::video_stream::native::NativeVideoStream::new(track);
            while let Some(frame) = stream.next().await {
                let mut buffer = frame.buffer.to_i420();
                let (mut width, mut height) = (buffer.width(), buffer.height());
                if width == 0 || height == 0 || width > 16384 || height > 16384 {
                    continue;
                }
                let scale = (1280. / width as f32).min(720. / height as f32).min(1.);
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
                    mailbox.push(
                        key.clone(),
                        Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
                    );
                }
            }
        })
    }

    async fn toggle_share(self: &Arc<Self>) -> Result<()> {
        let mut guard = self.session.lock().await;
        let session = guard
            .as_mut()
            .context(t("gpui.ui.join_a_voice_channel_before_sharing_your_screen"))?;
        if let Some(mut capture) = session.capture.take() {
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
                let _ = tokio::task::spawn_blocking(crate::system_audio::system_audio_stop).await;
            }
            self.change(|state| state.sharing = false).await;
            return Ok(());
        }
        use livekit::webrtc::{
            desktop_capturer::{DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions},
            video_source::{RtcVideoSource, VideoResolution, native::NativeVideoSource},
        };
        let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
        options.set_include_cursor(true);
        let mut capturer =
            DesktopCapturer::new(options).context(t("gpui.ui.screen_capture_unavailable"))?;
        let source = capturer
            .get_source_list()
            .into_iter()
            .next()
            .context(t("gpui.ui.no_capture_source_available"))?;
        let video = NativeVideoSource::new(
            VideoResolution {
                width: 1920,
                height: 1080,
            },
            true,
        );
        let track = LocalVideoTrack::create_video_track(
            "screen-share",
            RtcVideoSource::Native(video.clone()),
        );
        let stop = Arc::new(AtomicBool::new(false));
        let id = uuid::Uuid::new_v4();
        let mut capture = Capture {
            stop: stop.clone(),
            sid: None,
            audio_sid: None,
            id,
        };
        let worker_stop = stop.clone();
        let callback_stop = stop.clone();
        let service = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("sion-gpui-capture".into())
            .spawn(move || {
                let start = std::time::Instant::now();
                capturer.start_capture(Some(source), move |result| {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let frame = match result {
                            Ok(frame) => frame,
                            Err(livekit::webrtc::desktop_capturer::CaptureError::Temporary)
                                if start.elapsed() < Duration::from_secs(120) =>
                            {
                                return;
                            }
                            Err(_) => {
                                callback_stop.store(true, Ordering::Release);
                                if let Some(service) = service.upgrade() {
                                    service.dispatch(VoiceCommand::ShareFailed(id));
                                }
                                return;
                            }
                        };
                        use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
                        let (width, height) =
                            (frame.width().max(0) as u32, frame.height().max(0) as u32);
                        if width < 2 || height < 2 || width > 16384 || height > 16384 {
                            return;
                        }
                        let stride = frame.stride() as usize;
                        if stride < width as usize * 4
                            || frame.data().len() < stride * height as usize
                        {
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
                        let scale = (1920. / width as f32).min(1080. / height as f32).min(1.);
                        if scale < 1. {
                            buffer = buffer.scale(
                                ((width as f32 * scale) as i32 / 2 * 2).max(2),
                                ((height as f32 * scale) as i32 / 2 * 2).max(2),
                            );
                        }
                        video
                            .capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
                    }));
                    if result.is_err() {
                        callback_stop.store(true, Ordering::Release);
                    }
                });
                while !worker_stop.load(Ordering::Acquire) {
                    capturer.capture_frame();
                    std::thread::sleep(Duration::from_millis(33));
                }
            })?;
        let publication = session
            .room
            .local_participant()
            .publish_track(
                LocalTrack::Video(track),
                TrackPublishOptions {
                    source: TrackSource::Screenshare,
                    video_encoding: Some(VideoEncoding {
                        max_bitrate: 5_000_000,
                        max_framerate: 30.,
                    }),
                    ..Default::default()
                },
            )
            .await?;
        capture.sid = Some(publication.sid());
        let share_audio = self
            .preferences
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .share_system_audio;
        if share_audio {
            match self.start_share_audio(&session.room, stop).await {
                Ok(sid) => capture.audio_sid = Some(sid),
                Err(error) => {
                    self.emit(VoiceEvent::Error(crate::i18n::args(
                        "gpui.shareAudioUnavailable",
                        &[("error", error.to_string())],
                    )))
                    .await
                }
            }
        }
        session.capture = Some(capture);
        self.change(|state| state.sharing = true).await;
        Ok(())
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

    async fn toggle_camera(self: &Arc<Self>) -> Result<()> {
        let mut guard = self.session.lock().await;
        let session = guard
            .as_mut()
            .context(t("gpui.ui.join_a_voice_channel_before_enabling_the_camera"))?;
        if let Some(camera) = session.camera.take() {
            session
                .room
                .local_participant()
                .unpublish_track(&camera.sid)
                .await?;
            drop(camera);
            self.emit(VoiceEvent::RemoveVideo("camera:local-preview".into()))
                .await;
            self.change(|state| state.camera = false).await;
            return Ok(());
        }
        let preferences = self
            .preferences
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let settings = serde_json::from_value(preferences.camera_settings).unwrap_or_default();
        let device = tokio::task::spawn_blocking(move || -> Result<_> {
            crate::camera_effects::control()
                .configure(settings)
                .map_err(anyhow::Error::msg)?;
            let devices = crate::camera_capture::devices(&crate::tools::resolve("ffmpeg"))
                .map_err(anyhow::Error::msg)?;
            devices
                .iter()
                .find(|device| device.id == preferences.camera_device)
                .cloned()
                .or_else(|| devices.into_iter().next())
                .context(t("camera.noDevice"))
        })
        .await??;
        use livekit::webrtc::video_source::{
            RtcVideoSource, VideoResolution, native::NativeVideoSource,
        };
        let source = NativeVideoSource::new(
            VideoResolution {
                width: 1280,
                height: 720,
            },
            false,
        );
        let track =
            LocalVideoTrack::create_video_track("camera", RtcVideoSource::Native(source.clone()));
        let capture = tokio::task::spawn_blocking(move || {
            crate::camera_capture::CameraCapture::start(
                device,
                &crate::tools::resolve("ffmpeg"),
                source,
            )
        })
        .await?
        .map_err(anyhow::Error::msg)?;
        let preview = self.video_pump("camera:local-preview".into(), track.rtc_track());
        let publication = session
            .room
            .local_participant()
            .publish_track(
                LocalTrack::Video(track),
                TrackPublishOptions {
                    source: TrackSource::Camera,
                    ..Default::default()
                },
            )
            .await?;
        session.camera = Some(Camera {
            capture,
            sid: publication.sid(),
            preview,
        });
        self.change(|state| state.camera = true).await;
        Ok(())
    }

    async fn publish(&self, topic: &str, payload: Value) -> Result<()> {
        if let Some(session) = self.session.lock().await.as_ref() {
            if let Some(key) = self
                .own_key
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
            {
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
        }
        Ok(())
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

    async fn play_sound(&self, mxc: &str, gain: f32) -> Result<()> {
        let preferences = self
            .preferences
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let Some(gain) = preferences.board_gain(false, gain) else {
            return Ok(());
        };
        if self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .deafened
        {
            return Ok(());
        }
        let path = self.media_path(mxc, "audio", None).await?;
        crate::media::play_clip(path, gain, self.events.clone()).await
    }

    fn meme_allowed(&self, generation: u64) -> bool {
        generation == self.generation.load(Ordering::Acquire)
            && !self
                .controls
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .deafened
            && self
                .preferences
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .memeboard_enabled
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
        let gain = self
            .preferences
            .lock()
            .unwrap_or_else(|e| e.into_inner())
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
        let mut times = self.meme_times.lock().unwrap_or_else(|e| e.into_inner());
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

    async fn update_transcription(self: &Arc<Self>) -> Result<()> {
        // An event loop can be aborted while ASR is starting. The owned task
        // finishes registration under the mutex so leave can always stop it.
        let service = self.clone();
        let generation = self.generation.load(Ordering::Acquire);
        self.runtime
            .spawn(async move { service.update_transcription_inner(generation).await })
            .await?
    }

    async fn update_transcription_inner(&self, _generation: u64) -> Result<()> {
        #[cfg(feature = "local-inference")]
        {
            let mut running = self.transcription.lock().await;
            if self.generation.load(Ordering::Acquire) != _generation {
                return Ok(());
            }
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let should_run =
                state.transcription_armed && !state.armed_peers.is_empty() && state.room.is_some();
            if should_run && running.is_none() {
                let preferences = self
                    .preferences
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();
                let model = preferences
                    .transcription_model
                    .or_else(|| {
                        sion_inference::asr_assets::detect_asr_model(
                            crate::model_storage::context(self.directory.clone(), |_, _| {}),
                            preferences.transcription_preset.clone(),
                        )
                    })
                    .context(t("gpui.ui.choose_a_transcription_model_in_audio_settings"))?;
                let room = state.room.unwrap();
                if self
                    .transcript_id
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .is_none()
                {
                    let history = self
                        .core
                        .historique_filtre(&room, &["com.sion.transcript.session".into()])
                        .await
                        .unwrap_or_default();
                    let ended: HashSet<&str> = history
                        .iter()
                        .filter(|event| event.content["action"] == "end")
                        .filter_map(|event| event.content["id"].as_str())
                        .collect();
                    let now = chrono::Utc::now().timestamp_millis();
                    let earliest = history
                        .iter()
                        .filter(|event| event.content["action"] == "start")
                        .filter_map(|event| {
                            let id = event.content["id"].as_str()?;
                            let timestamp = event.content["ts"].as_i64()?;
                            (now - timestamp < 12 * 3600 * 1000 && !ended.contains(id))
                                .then_some((timestamp, id))
                        })
                        .min();
                    if let Some((timestamp, id)) = earliest {
                        *self
                            .transcript_id
                            .lock()
                            .unwrap_or_else(|error| error.into_inner()) = Some(id.into());
                        *self
                            .transcript_start
                            .lock()
                            .unwrap_or_else(|error| error.into_inner()) = timestamp;
                    }
                }
                if self
                    .transcript_id
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .is_none()
                {
                    let id = uuid::Uuid::new_v4().to_string();
                    let timestamp = chrono::Utc::now().timestamp_millis();
                    self.core
                        .envoyer_evenement(
                            &room,
                            "com.sion.transcript.session",
                            json!({ "action": "start", "id": id, "ts": timestamp, "v": 1 }),
                        )
                        .await?;
                    let mut current = self
                        .transcript_id
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    if current.is_none() {
                        *current = Some(id);
                        *self
                            .transcript_start
                            .lock()
                            .unwrap_or_else(|error| error.into_inner()) = timestamp;
                    }
                }
                let session = crate::transcription::Session::start(
                    self.core.clone(),
                    self.runtime.clone(),
                    self.events.clone(),
                    self.directory.clone(),
                    self.transcript_id.clone(),
                    room,
                    model,
                    preferences.transcription_language,
                    !state.muted && !state.deafened,
                )
                .await?;
                *running = Some(session);
                self.change(|state| state.transcribing = true).await;
            } else if !should_run {
                if let Some(session) = running.take() {
                    tokio::task::spawn_blocking(move || session.stop()).await?;
                }
                self.change(|state| state.transcribing = false).await;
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
}

/// Ignore placeholder ADM entries and retain the OS default when a saved
/// headset has been unplugged. The native Tauri engine follows the same rule.
fn choose_audio_device<T>(
    devices: impl Iterator<Item = T>,
    preferred: &str,
    describe: impl Fn(&T) -> (&str, &str),
) -> Option<T> {
    let mut default = None;
    for device in devices.take(64) {
        let (id, name) = describe(&device);
        if id.trim().is_empty() && name.trim().is_empty() {
            continue;
        }
        if !preferred.is_empty() && id == preferred {
            return Some(device);
        }
        if default.is_none() {
            default = Some(device);
        }
    }
    default
}

fn configure_devices(
    audio: &PlatformAudio,
    preferences: &Preferences,
    previous: Option<&[String; 2]>,
) -> Result<()> {
    if previous.is_none_or(|old| old[0] != preferences.input_device) {
        let input =
            choose_audio_device(audio.recording_devices(), &preferences.input_device, |d| {
                (d.id.as_str(), &d.name)
            })
            .context(t(
                "gpui.ui.no_microphone_available_waiting_for_audio_devices",
            ))?;
        audio
            .switch_recording_device(&input.id)
            .map_err(|e| anyhow::anyhow!(e.to_string()))
            .with_context(|| {
                crate::i18n::args("gpui.deviceMicrophone", &[("name", input.name.to_owned())])
            })?;
    }
    if previous.is_none_or(|old| old[1] != preferences.output_device) {
        let output =
            choose_audio_device(audio.playout_devices(), &preferences.output_device, |d| {
                (d.id.as_str(), &d.name)
            })
            .context(t(
                "gpui.ui.no_audio_output_available_waiting_for_audio_devices",
            ))?;
        audio
            .switch_playout_device(&output.id)
            .map_err(|e| anyhow::anyhow!(e.to_string()))
            .with_context(|| {
                crate::i18n::args("gpui.deviceOutput", &[("name", output.name.to_owned())])
            })?;
    }
    Ok(())
}

fn initialize_audio(preferences: &Preferences) -> Result<PlatformAudio> {
    let audio = PlatformAudio::new()
        .map_err(|e| anyhow::anyhow!(e.to_string()))
        .context(t("gpui.ui.initializing_the_audio_engine"))?;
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

fn video_key(identity: &str, source: TrackSource) -> String {
    if source == TrackSource::Camera {
        format!("camera:{identity}")
    } else {
        identity.into()
    }
}

#[cfg(test)]
mod tests {
    use super::VideoTasks;
    #[test]
    fn audio_selection_skips_placeholders_and_recovers_from_an_unplugged_device() {
        let devices = [
            ("", ""),
            ("default", "Microphone système"),
            ("headset", "Casque"),
        ];
        assert_eq!(
            super::choose_audio_device(devices.into_iter(), "headset", |d| (d.0, d.1)),
            Some(devices[2])
        );
        assert_eq!(
            super::choose_audio_device(devices.into_iter(), "unplugged", |d| (d.0, d.1)),
            Some(devices[1])
        );
        assert_eq!(
            super::choose_audio_device(devices.into_iter(), "", |d| (d.0, d.1)),
            Some(devices[1])
        );
        assert_eq!(
            super::choose_audio_device([("", "")].into_iter(), "", |d| (d.0, d.1)),
            None
        );
    }
    #[test]
    fn repeated_speaker_updates_only_emit_changed_identities() {
        use crate::{
            backend::{Backend, Event},
            config::Preferences,
        };
        use std::sync::Arc;
        let directory = tempfile::tempdir().unwrap();
        let (backend, receiver) = Backend::with_vault(
            directory.path().into(),
            &Preferences::default(),
            Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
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
        use crate::{backend::Backend, config::Preferences};
        use std::sync::{Arc, atomic::Ordering};
        let directory = tempfile::tempdir().unwrap();
        let preferences = Preferences {
            push_to_talk: true,
            ..Default::default()
        };
        let (backend, _) = Backend::with_vault(
            directory.path().into(),
            &preferences,
            Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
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
        use crate::{backend::Backend, config::Preferences, meme_overlay::Requete};
        use std::sync::Arc;
        let directory = tempfile::tempdir().unwrap();
        let preferences = Preferences::default();
        let (backend, _) = Backend::with_vault(
            directory.path().into(),
            &preferences,
            Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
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
}
