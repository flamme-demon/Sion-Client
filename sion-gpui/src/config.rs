use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sion_matrix::Coffre;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ParticipantVolume {
    pub volume: f32,
    pub muted: bool,
}
impl Default for ParticipantVolume {
    fn default() -> Self {
        Self {
            volume: 1.,
            muted: false,
        }
    }
}
impl ParticipantVolume {
    pub fn gain(&self) -> f32 {
        if self.muted {
            0.
        } else if self.volume.is_finite() {
            self.volume.clamp(0., 2.)
        } else {
            1.
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomTheme {
    pub id: String,
    pub name: String,
    pub author: Option<String>,
    pub mode: String,
    pub tokens: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct CueSettings {
    pub path: Option<String>,
    pub label: Option<String>,
    pub gain: f32,
}
impl Default for CueSettings {
    fn default() -> Self {
        Self {
            path: None,
            label: None,
            gain: 0.7,
        }
    }
}

pub const VOICE_CUES: [&str; 10] = [
    "join",
    "leave",
    "timeout",
    "poke",
    "kick",
    "memberKicked",
    "mute",
    "unmute",
    "deafen",
    "undeafen",
];

/// Private text (name or folder of a browser profile): serialised as it is, but
/// never shown by `Debug`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Private(pub String);

impl std::fmt::Debug for Private {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("[masqué]")
    }
}

/// Browser profile remembered for a site: the last one that worked, and whether
/// it must be used at once ("Always use this profile").
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VideoSiteProfile {
    /// yt-dlp identifier of the browser (`firefox`, `chrome`…).
    pub browser: String,
    /// Name or absolute folder of the profile; none: the one yt-dlp chooses.
    pub profile: Option<Private>,
    pub always: bool,
}

/// Shortcut of a sound or a meme. `label` keeps the displayed name, for the
/// portal and Settings → Shortcuts before the boards are loaded.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoardShortcut {
    /// Matrix event identifier of the entry.
    pub id: String,
    pub meme: bool,
    /// Combination in the `gpui::Keystroke` format (`ctrl-shift-b`, `f6`).
    pub key: String,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    #[serde(default)]
    pub layout_revision: u32,
    pub layout: crate::layout::DesktopLayout,
    pub theme_id: String,
    pub custom_themes: Vec<CustomTheme>,
    pub ytdlp_path: String,
    pub language: String,
    pub theme_tokens: BTreeMap<String, String>,
    pub accent_custom: Option<u32>,
    pub server: String,
    pub dark: bool,
    pub accent: u32,
    pub font_size: f32,
    pub channel_sort: String,
    pub sidebar_width: f32,
    pub panel_width: f32,
    pub sidebar_visible: bool,
    pub default_channel: String,
    pub auto_join_voice: bool,
    pub join_muted: bool,
    pub muted_speak_alert: bool,
    pub mic_threshold: f32,
    pub noise_mix: f32,
    pub audio_quality: String,
    pub link_previews: bool,
    /// The import starts as soon as a valid link is pasted, without an
    /// "Analyse" step. On by default.
    #[serde(default = "video_import_auto_par_defaut")]
    pub video_import_auto: bool,
    /// Browser profile remembered per site (`instagram`, `tiktok`, `facebook`,
    /// `x`) for the video import. On this device only: never synchronised, nor
    /// exported in a diagnostic.
    #[serde(default)]
    pub video_sites: BTreeMap<String, VideoSiteProfile>,
    /// Server then device (default), server alone, or device alone.
    #[serde(default)]
    pub preview_source: crate::links::PreviewSourceSetting,
    /// Previews in the encrypted rooms: off by default (like Element).
    #[serde(default)]
    pub previews_in_encrypted_rooms: bool,
    pub voice_sounds: BTreeMap<String, CueSettings>,
    pub active_room: Option<String>,
    pub active_space: Option<String>,
    pub panels: Vec<String>,
    pub panel_positions: BTreeMap<String, String>,
    pub drafts: BTreeMap<String, String>,
    /// Rooms and spaces whose access was requested: the invitation that answers
    /// the request is accepted at once (otherwise a space invitation waits for
    /// a click in the rail).
    pub knocked: Vec<String>,
    /// Space invitations already announced by a notification: only once each,
    /// whether received with Sion open or closed.
    pub announced_invites: Vec<String>,
    pub draft_files: BTreeMap<String, Vec<crate::composer::DraftFile>>,
    /// WebRTC identifier of the chosen microphone and output (empty: default),
    /// then their name, to find them again when Windows changes the identifier
    /// (see `audio_device`).
    pub input_device: String,
    pub output_device: String,
    pub input_device_name: String,
    pub output_device_name: String,
    pub participant_volumes: BTreeMap<String, ParticipantVolume>,
    pub echo_cancellation: bool,
    pub auto_gain_control: bool,
    pub noise_suppression: bool,
    pub sound_volume: f32,
    pub meme_volume: f32,
    pub video_volume: f32,
    pub soundboard_enabled: bool,
    pub memeboard_enabled: bool,
    pub push_to_talk: bool,
    pub share_system_audio: bool,
    /// Sharer side: transparent window over the shared screen that shows the
    /// cursors and clicks of the viewers. Off by default; can be switched
    /// during a share.
    #[serde(default)]
    pub share_cursor_overlay: bool,
    /// Highest definition sent to the viewers: 720, 1080 or 1440.
    #[serde(default = "partage_1080")]
    pub share_resolution: u32,
    /// Target frames per second: 5, 15, 30 or 60.
    #[serde(default = "partage_15")]
    pub share_framerate: u32,
    /// Old fixed bitrate: kept to read the existing profiles, but the
    /// publication now follows the table of `screenshare_config`.
    #[serde(default = "partage_debit")]
    pub share_bitrate: u32,
    /// Quality mode of the share: `auto` (default) keeps the native definition
    /// up to a 1440p/30 limit; `custom` applies the resolution and the frame
    /// rate.
    #[serde(default = "partage_auto")]
    pub share_quality_mode: String,
    /// Published codec: `auto` (default), `av1`, `h264`, `vp9` or `vp8`.
    #[serde(default = "partage_auto")]
    pub share_codec: String,
    /// Shared screen chosen in the options window, by index in the list of
    /// monitors. Windows only: on Wayland the portal chooses by itself. `0` =
    /// first.
    #[serde(default)]
    pub share_source_index: u32,
    /// Volume of the sound of the shares, independent of that of the
    /// participants.
    #[serde(default = "volume_plein")]
    pub share_volume: f32,
    /// Volumes and mute state per share.
    #[serde(default)]
    pub share_volumes: BTreeMap<String, ParticipantVolume>,
    pub global_shortcuts: bool,
    #[serde(default)]
    pub shortcuts_revision: u32,
    pub mute_shortcut: String,
    pub deafen_shortcut: String,
    pub push_shortcut: String,
    /// Mute or restore the soundboard or the memeboard with a key (sending and
    /// receiving, like the switch of the panel). Empty: no key.
    pub soundboard_shortcut: String,
    pub memeboard_shortcut: String,
    /// Shortcuts of the sounds and memes (right click on the card), one
    /// combination per entry and never two entries on the same one.
    pub board_shortcuts: Vec<BoardShortcut>,
    pub voice_channel_sounds: bool,
    pub mute_sounds_when_deafened: bool,
    /// Also offer the pre-releases (alpha, beta, rc).
    pub beta_updates: bool,
    pub recent_emojis: Vec<String>,
    pub emoji_counts: BTreeMap<String, u64>,
    pub enable_gifs: bool,
    pub notification_mode: String,
    pub notification_preview: bool,
    /// Display of the threads (`m.thread`): "conversation" (replies in the
    /// room, by default) or "separate" (separate threads, opened in the Threads
    /// module).
    pub threads_view: String,
    /// Read marker of each thread: root → time of the last message read.
    pub thread_read_markers: BTreeMap<String, i64>,
    /// Choice made by hand ("Follow", "Stop following"); without one, the user
    /// follows the threads they started, replied to or were mentioned in.
    pub thread_follow: BTreeMap<String, bool>,
    pub transcription_model: Option<String>,
    pub transcription_preset: String,
    pub transcription_language: String,
    pub tts_engine: Option<String>,
    pub camera_device: String,
    pub camera_settings: serde_json::Value,
    pub sound_favorites: Vec<String>,
    /// Folder where "Save" stores the media; `None`: `Downloads/Sion` of the
    /// system (ui/downloads.rs).
    pub download_dir: Option<String>,
    pub meme_favorites: Vec<String>,
    pub sound_counts: BTreeMap<String, u64>,
    pub meme_counts: BTreeMap<String, u64>,
    pub board_categories: [String; 2],
    pub board_top: [bool; 2],
    /// Last message seen per room, in milliseconds. Persisted: otherwise a
    /// restart would reset all the unread counters.
    #[serde(default)]
    pub read_markers: BTreeMap<String, i64>,
    /// Departure witnesses (`com.sion.call.left`) that could not be published:
    /// the display applies the same eviction locally until the next LiveKit
    /// connection or the disappearance of the declaration.
    #[serde(default)]
    pub call_witnesses: Vec<crate::call_witness::TemoinLocal>,
    /// Last time the user read something. Serves as a marker for the rooms never
    /// opened: what has arrived since counts as unread.
    #[serde(default)]
    pub last_seen_at: i64,
    /// Account that owns the settings emptied by `forget_account`.
    pub account: Option<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            layout_revision: 2,
            layout: crate::layout::DesktopLayout::default(),
            theme_id: "sion-dark".into(),
            custom_themes: vec![],
            ytdlp_path: String::new(),
            language: String::new(),
            theme_tokens: BTreeMap::new(),
            accent_custom: None,
            server: "https://sionchat.fr".into(),
            dark: true,
            accent: 0xa8c7fa,
            font_size: 14.,
            channel_sort: "created".into(),
            sidebar_width: 260.,
            panel_width: 340.,
            sidebar_visible: true,
            default_channel: String::new(),
            auto_join_voice: false,
            join_muted: false,
            muted_speak_alert: true,
            mic_threshold: 0.015,
            noise_mix: 1.,
            audio_quality: "voiceHD".into(),
            link_previews: true,
            video_import_auto: true,
            video_sites: BTreeMap::new(),
            preview_source: crate::links::PreviewSourceSetting::ServerThenClient,
            previews_in_encrypted_rooms: false,
            voice_sounds: BTreeMap::new(),
            active_room: None,
            active_space: None,
            panels: vec![],
            panel_positions: BTreeMap::new(),
            drafts: BTreeMap::new(),
            knocked: Vec::new(),
            announced_invites: Vec::new(),
            draft_files: BTreeMap::new(),
            input_device: String::new(),
            output_device: String::new(),
            input_device_name: String::new(),
            output_device_name: String::new(),
            participant_volumes: BTreeMap::new(),
            echo_cancellation: true,
            auto_gain_control: true,
            noise_suppression: true,
            sound_volume: 0.2,
            meme_volume: 0.5,
            video_volume: 1.,
            soundboard_enabled: true,
            memeboard_enabled: true,
            push_to_talk: false,
            share_system_audio: true,
            share_cursor_overlay: false,
            share_resolution: 1080,
            share_framerate: 15,
            share_bitrate: 5_000_000,
            share_quality_mode: "auto".into(),
            share_codec: "auto".into(),
            share_source_index: 0,
            share_volume: 1.,
            share_volumes: BTreeMap::new(),
            global_shortcuts: true,
            shortcuts_revision: 1,
            mute_shortcut: "f8".into(),
            deafen_shortcut: "f9".into(),
            push_shortcut: "f10".into(),
            soundboard_shortcut: String::new(),
            memeboard_shortcut: String::new(),
            board_shortcuts: Vec::new(),
            voice_channel_sounds: true,
            mute_sounds_when_deafened: false,
            // An installed pre-release offers the next ones as long as the user
            // (or the Tauri import) has chosen nothing.
            beta_updates: env!("CARGO_PKG_VERSION").contains('-'),
            recent_emojis: vec![],
            emoji_counts: BTreeMap::new(),
            enable_gifs: false,
            notification_mode: "mentions".into(),
            notification_preview: true,
            threads_view: "conversation".into(),
            thread_read_markers: BTreeMap::new(),
            thread_follow: BTreeMap::new(),
            transcription_model: None,
            transcription_preset: "parakeet-v3".into(),
            transcription_language: "auto".into(),
            tts_engine: None,
            camera_device: String::new(),
            camera_settings: serde_json::json!({}),
            sound_favorites: vec![],
            download_dir: None,
            meme_favorites: vec![],
            sound_counts: BTreeMap::new(),
            meme_counts: BTreeMap::new(),
            board_categories: [String::new(), String::new()],
            board_top: [false; 2],
            read_markers: BTreeMap::new(),
            call_witnesses: Vec::new(),
            last_seen_at: 0,
            account: None,
        }
    }
}

impl Preferences {
    /// Account left: nothing that belongs to it (room and voice of the startup,
    /// drafts, read markers, favourites, volumes per person) goes to the next
    /// one. The settings of the device stay.
    pub fn forget_account(&mut self) {
        let neuves = Self::default();
        self.default_channel = neuves.default_channel;
        self.auto_join_voice = neuves.auto_join_voice;
        self.active_room = neuves.active_room;
        self.active_space = neuves.active_space;
        self.drafts = neuves.drafts;
        self.draft_files = neuves.draft_files;
        self.knocked = neuves.knocked;
        self.announced_invites = neuves.announced_invites;
        self.participant_volumes = neuves.participant_volumes;
        self.share_volumes = neuves.share_volumes;
        self.board_shortcuts = neuves.board_shortcuts;
        self.board_categories = neuves.board_categories;
        self.board_top = neuves.board_top;
        self.sound_favorites = neuves.sound_favorites;
        self.meme_favorites = neuves.meme_favorites;
        self.sound_counts = neuves.sound_counts;
        self.meme_counts = neuves.meme_counts;
        self.recent_emojis = neuves.recent_emojis;
        self.emoji_counts = neuves.emoji_counts;
        self.thread_read_markers = neuves.thread_read_markers;
        self.thread_follow = neuves.thread_follow;
        self.read_markers = neuves.read_markers;
        self.call_witnesses = neuves.call_witnesses;
        self.last_seen_at = neuves.last_seen_at;
        self.account = neuves.account;
    }

    pub fn asr_preset(path: &str) -> Option<&'static str> {
        [
            ("whisper-base", "whisper-base"),
            ("whisper-small", "whisper-small"),
            ("whisper-medium", "whisper-medium"),
            ("parakeet-", "parakeet-v3"),
        ]
        .into_iter()
        .find(|(part, _)| {
            std::path::Path::new(path)
                .file_name()
                .is_some_and(|name| name.to_string_lossy().contains(part))
        })
        .map(|(_, id)| id)
    }
    pub fn remember_emoji(&mut self, value: &str) {
        self.normalize_emojis();
        let count = self.emoji_counts.entry(value.into()).or_default();
        *count = count.saturating_add(1);
        self.recent_emojis.retain(|e| e != value);
        self.recent_emojis.insert(0, value.into());
        self.recent_emojis
            .sort_by(|a, b| self.emoji_counts.get(b).cmp(&self.emoji_counts.get(a)));
        self.recent_emojis.truncate(8);
    }

    fn normalize_emojis(&mut self) {
        if self.emoji_counts.is_empty() {
            for (i, value) in self.recent_emojis.iter().enumerate() {
                self.emoji_counts
                    .insert(value.clone(), (self.recent_emojis.len() - i) as u64);
            }
        }
        self.recent_emojis
            .sort_by(|a, b| self.emoji_counts.get(b).cmp(&self.emoji_counts.get(a)));
        self.recent_emojis.dedup();
        self.recent_emojis.truncate(8);
    }

    /// Gain applied to share audio tracks. Separate from the voice gain, so a
    /// loud share does not force the listener to turn the person down.
    pub fn share_gain(&self) -> f32 {
        self.share_volume.clamp(0., 1.)
    }

    /// Gain of a given share, from its own configuration, or the global value by
    /// default.
    pub fn share_volume_gain(&self, key: &str) -> f32 {
        self.share_volumes
            .get(key)
            .map(|v| v.gain())
            .unwrap_or_else(|| self.share_gain())
    }

    pub fn participant_gain(&self, identity: &str) -> f32 {
        self.participant_volumes
            .iter()
            .find(|(user, _)| {
                identity == user.as_str()
                    || identity
                        .strip_prefix(user.as_str())
                        .is_some_and(|suffix| suffix.starts_with(':'))
            })
            .map(|(_, value)| value.gain())
            .unwrap_or(1.)
    }
    /// The two libraries have independent receiver controls. Disabling one
    /// must not silence the other or change a media player's volume.
    pub fn board_gain(&self, meme: bool, gain: f32) -> Option<f32> {
        let (enabled, volume) = if meme {
            (self.memeboard_enabled, self.meme_volume)
        } else {
            (self.soundboard_enabled, self.sound_volume)
        };
        (enabled && gain.is_finite() && volume.is_finite())
            .then(|| gain.clamp(0., 5.) * volume.clamp(0., 1.))
    }
    pub fn load(directory: &Path) -> Self {
        let mut preferences: Self = std::fs::read(directory.join("preferences.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        preferences.normalize();
        preferences
    }

    pub fn normalize(&mut self) {
        // Old GPUI profiles silently limited the configured F8/F9 keys to
        // the application. Match Sion's system-wide shortcut default once.
        if self.shortcuts_revision == 0 {
            self.global_shortcuts = true;
            self.shortcuts_revision = 1;
        }
        if let Some(preset) = self
            .transcription_model
            .as_deref()
            .and_then(Self::asr_preset)
        {
            self.transcription_preset = preset.into();
        }
        if !matches!(
            self.transcription_preset.as_str(),
            "whisper-base" | "whisper-small" | "whisper-medium" | "parakeet-v3"
        ) {
            self.transcription_preset = "parakeet-v3".into();
        }
        if !matches!(self.transcription_language.as_str(), "auto" | "fr" | "en") {
            self.transcription_language = "auto".into();
        }
        if !matches!(self.language.as_str(), "" | "fr" | "en") {
            self.language.clear();
        }
        if self.layout_revision < 2 {
            self.layout.sidebar_width = self.sidebar_width;
            self.layout.set_size("right", self.panel_width);
            if !self.sidebar_visible {
                self.layout.sidebar_mode = crate::layout::SidebarMode::Hidden;
            }
            if self.accent != 0xb4a1ff && self.accent != 0xa8c7fa {
                self.accent_custom = Some(self.accent);
            }
            self.layout_revision = 2;
        }
        self.layout.normalize();
        fn bound(value: f32, min: f32, max: f32, default: f32) -> f32 {
            if value.is_finite() {
                value.clamp(min, max)
            } else {
                default
            }
        }
        self.font_size = bound(self.font_size, 11., 22., 14.);
        self.sidebar_width = bound(self.sidebar_width, 200., 420., 260.);
        self.panel_width = bound(self.panel_width, 280., 520., 340.);
        self.sound_volume = bound(self.sound_volume, 0., 1., 0.2);
        self.meme_volume = bound(self.meme_volume, 0., 1., 0.5);
        self.video_volume = bound(self.video_volume, 0., 1.5, 1.);
        self.participant_volumes.retain(|user, volume| {
            volume.volume = bound(volume.volume, 0., 2., 1.);
            !user.is_empty()
        });
        self.mic_threshold = bound(self.mic_threshold, 0.001, 0.1, 0.015);
        self.noise_mix = bound(self.noise_mix, 0., 1., 1.);
        if !matches!(
            self.audio_quality.as_str(),
            "voice" | "voiceHD" | "musicStereo"
        ) {
            self.audio_quality = "voiceHD".into();
        }
        // Share settings: an unknown value (profile edited by hand, old
        // version) falls back to the default instead of making the start of the
        // share fail.
        if !matches!(self.share_quality_mode.as_str(), "auto" | "custom") {
            self.share_quality_mode = "auto".into();
        }
        if !matches!(
            self.share_codec.as_str(),
            "auto" | "av1" | "h264" | "vp9" | "vp8"
        ) {
            self.share_codec = "auto".into();
        }
        if !matches!(self.share_resolution, 720 | 1080 | 1440) {
            self.share_resolution = 1080;
        }
        if !matches!(self.share_framerate, 5 | 15 | 30 | 60) {
            self.share_framerate = 15;
        }
        // Screen index: a hand-made profile must not make the selection of the
        // source fail when the share starts.
        if self.share_source_index > 15 {
            self.share_source_index = 0;
        }
        self.share_volume = bound(self.share_volume, 0., 1., 1.);
        self.share_volumes.retain(|key, volume| {
            volume.volume = bound(volume.volume, 0., 2., 1.);
            !key.is_empty()
        });
        self.voice_sounds.retain(|key, cfg| {
            cfg.gain = bound(cfg.gain, 0., 3., 0.7);
            VOICE_CUES.contains(&key.as_str())
        });
        self.custom_themes.retain(|theme| {
            theme.id.starts_with("custom-") && matches!(theme.mode.as_str(), "dark" | "light")
        });
        self.accent &= 0xffffff;
        self.panels.retain(|p| {
            matches!(
                p.as_str(),
                "members" | "pins" | "soundboard" | "memeboard" | "transcription"
            )
        });
        let mut seen = std::collections::HashSet::new();
        self.panels.retain(|p| seen.insert(p.clone()));
        self.panel_positions.retain(|key, value| {
            matches!(
                key.as_str(),
                "members" | "pins" | "soundboard" | "memeboard" | "transcription"
            ) && matches!(value.as_str(), "left" | "right" | "top" | "bottom")
        });
        self.drafts.retain(|_, value| !value.trim().is_empty());
        self.recent_emojis
            .retain(|value| !value.is_empty() && value.len() <= 128);
        self.normalize_emojis();
        if !matches!(self.threads_view.as_str(), "conversation" | "separate") {
            self.threads_view = "conversation".into();
        }
        // One marker per thread seen: the most recent ones are kept, the list
        // does not grow for ever.
        const THREADS_KEPT: usize = 1000;
        if self.thread_read_markers.len() > THREADS_KEPT {
            let mut recent: Vec<(String, i64)> = std::mem::take(&mut self.thread_read_markers)
                .into_iter()
                .collect();
            recent.sort_by(|a, b| b.1.cmp(&a.1));
            recent.truncate(THREADS_KEPT);
            self.thread_read_markers = recent.into_iter().collect();
        }
        while self.thread_follow.len() > THREADS_KEPT {
            self.thread_follow.pop_first();
        }
        if !matches!(
            self.notification_mode.as_str(),
            "all" | "mentions" | "minimal" | "off"
        ) {
            self.notification_mode = "mentions".into();
        }
    }

    pub fn save(&self, directory: &Path) -> Result<()> {
        private_write(
            &directory.join("preferences.json"),
            &serde_json::to_vec_pretty(self)?,
        )
    }
}

pub fn directory() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("SION_GPUI_DATA_DIR") {
        return Ok(PathBuf::from(path));
    }
    directories::ProjectDirs::from("fr", "sion", "sion-gpui")
        .map(|project| project.data_dir().to_path_buf())
        .context("Le dossier des données utilisateur est introuvable")
}

pub fn private_write(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let parent = path
        .parent()
        .context("Le fichier n'a pas de dossier parent")?;
    std::fs::create_dir_all(parent)?;
    let temporary = parent.join(format!(".sion-{}.tmp", uuid::Uuid::new_v4()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = (|| -> Result<()> {
        let mut file = options.open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

pub struct SystemVault {
    entry: Option<keyring::Entry>,
}

impl SystemVault {
    pub fn new(directory: &Path) -> Arc<Self> {
        // The directory is part of the key so separate test profiles cannot
        // overwrite each other's encryption-store passphrase.
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        directory.hash(&mut hash);
        Arc::new(Self {
            entry: keyring::Entry::new(
                "com.sion.gpui.matrix",
                &format!("session-{:016x}", hash.finish()),
            )
            .ok(),
        })
    }
}

impl Coffre for SystemVault {
    fn lire(&self) -> Option<String> {
        self.lire_verifie().ok().flatten()
    }
    fn lire_verifie(&self) -> Result<Option<String>, String> {
        match self
            .entry
            .as_ref()
            .ok_or("Trousseau système indisponible")?
            .get_password()
        {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }
    fn ecrire(&self, secret: &str) -> bool {
        self.entry.as_ref().is_some_and(|entry| {
            entry.set_password(secret).is_ok()
                && entry.get_password().ok().as_deref() == Some(secret)
        })
    }
    fn effacer(&self) {
        if let Some(entry) = &self.entry {
            let _ = entry.delete_credential();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_shortcuts_become_global_once_and_explicit_opt_out_is_preserved() {
        let mut old: Preferences = serde_json::from_str(
            r#"{"global_shortcuts":false,"mute_shortcut":"f8","deafen_shortcut":"f9"}"#,
        )
        .unwrap();
        old.normalize();
        assert!(old.global_shortcuts);
        assert_eq!(old.shortcuts_revision, 1);
        old.global_shortcuts = false;
        let mut saved: Preferences =
            serde_json::from_slice(&serde_json::to_vec(&old).unwrap()).unwrap();
        saved.normalize();
        assert!(!saved.global_shortcuts);
        assert_eq!(saved.mute_shortcut, "f8");
        assert_eq!(saved.deafen_shortcut, "f9");
    }

    #[test]
    fn un_compte_quitte_ne_laisse_que_les_reglages_de_l_appareil() {
        let mut p = Preferences::default();
        // Settings of the device: they stay.
        p.theme_id = "sion-light".into();
        p.language = "fr".into();
        p.input_device = "casque".into();
        p.join_muted = true;
        p.mute_shortcut = "f7".into();
        p.sidebar_width = 300.;
        let appareil = serde_json::to_value(&p).unwrap();
        // Everything that names a room, a person or a message of the account.
        p.account = Some("@ancien:sion.test".into());
        p.default_channel = "!vocal:sion.test".into();
        p.auto_join_voice = true;
        p.active_room = Some("!vocal:sion.test".into());
        p.active_space = Some("!espace:sion.test".into());
        p.drafts.insert("!vocal:sion.test".into(), "secret".into());
        p.knocked.push("!porte:sion.test".into());
        p.announced_invites.push("!espace:sion.test".into());
        p.participant_volumes
            .insert("@ami:sion.test".into(), ParticipantVolume::default());
        p.share_volumes
            .insert("@ami:sion.test".into(), ParticipantVolume::default());
        p.board_shortcuts.push(BoardShortcut::default());
        p.sound_favorites.push("$son".into());
        p.meme_favorites.push("$meme".into());
        p.sound_counts.insert("$son".into(), 3);
        p.meme_counts.insert("$meme".into(), 2);
        p.board_categories = ["Films".into(), "Chats".into()];
        p.board_top = [true; 2];
        p.remember_emoji("🐣");
        p.read_markers.insert("!vocal:sion.test".into(), 12);
        p.thread_read_markers.insert("$fil".into(), 12);
        p.thread_follow.insert("$fil".into(), true);
        p.last_seen_at = 12;
        p.forget_account();
        assert_eq!(serde_json::to_value(&p).unwrap(), appareil);
    }

    #[test]
    fn settings_migrate_old_profiles_and_round_trip_independent_audio_controls() {
        let mut p: Preferences = serde_json::from_str("{}").unwrap();
        assert_eq!(p.audio_quality, "voiceHD");
        assert_eq!(p.transcription_preset, "parakeet-v3");
        assert_eq!(p.transcription_language, "auto");
        assert!(p.link_previews && p.muted_speak_alert);
        assert!(!p.join_muted && !p.auto_join_voice && !p.enable_gifs);
        p.default_channel = "!voice:example.org".into();
        p.auto_join_voice = true;
        p.join_muted = true;
        p.noise_mix = 0.4;
        p.mic_threshold = 0.02;
        p.audio_quality = "musicStereo".into();
        p.transcription_preset = "whisper-small".into();
        p.transcription_language = "fr".into();
        p.voice_sounds.insert(
            "poke".into(),
            CueSettings {
                path: Some("/tmp/example.pcm".into()),
                label: Some("Coucou".into()),
                gain: 0.2,
            },
        );
        p.voice_sounds
            .insert("unsupported".into(), CueSettings::default());
        p.normalize();
        let copy: Preferences = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
        assert!(copy.join_muted && copy.auto_join_voice);
        assert_eq!(copy.default_channel, p.default_channel);
        assert_eq!(copy.noise_mix, 0.4);
        assert_eq!(copy.mic_threshold, 0.02);
        assert_eq!(copy.audio_quality, "musicStereo");
        assert_eq!(copy.transcription_preset, "whisper-small");
        assert_eq!(copy.transcription_language, "fr");
        assert_eq!(copy.voice_sounds.len(), 1);
        assert_eq!(copy.voice_sounds["poke"].gain, 0.2);
        assert!(!copy.voice_sounds.contains_key("join"));
        let mut legacy: Preferences =
            serde_json::from_str(r#"{"transcription_model":"/models/whisper-small-Q5_K_M.gguf"}"#)
                .unwrap();
        legacy.normalize();
        assert_eq!(legacy.transcription_preset, "whisper-small");
        assert_eq!(
            Preferences::asr_preset("/models/parakeet-tdt-0.6b-v3-Q5_K_M.gguf"),
            Some("parakeet-v3")
        );
    }

    #[test]
    fn emoji_frequency_migrates_old_recents_and_survives_restart() {
        let mut preferences: Preferences =
            serde_json::from_str(r#"{"recent_emojis":["😂","❤️","👍"]}"#).unwrap();
        preferences.normalize();
        assert_eq!(preferences.recent_emojis, vec!["😂", "❤️", "👍"]);
        assert!(!preferences.enable_gifs);
        for _ in 0..5 {
            preferences.remember_emoji("❤️");
        }
        preferences.remember_emoji("😂");
        assert_eq!(preferences.recent_emojis[0], "❤️");
        for value in ["😀", "👋", "🐱", "🍔", "✈️", "⚽", "💡", "🏳️", "🎉"] {
            preferences.remember_emoji(value);
        }
        assert_eq!(preferences.recent_emojis.len(), 8);
        assert_eq!(preferences.recent_emojis[0], "❤️");
        assert_eq!(preferences.recent_emojis[2], "🎉");
        preferences.enable_gifs = true;
        let directory = tempfile::tempdir().unwrap();
        preferences.save(directory.path()).unwrap();
        let loaded = Preferences::load(directory.path());
        assert_eq!(loaded.recent_emojis, preferences.recent_emojis);
        assert_eq!(loaded.emoji_counts, preferences.emoji_counts);
        assert!(loaded.enable_gifs);
    }

    #[test]
    fn language_choice_survives_restart_and_legacy_profiles_follow_the_system() {
        let directory = tempfile::tempdir().unwrap();
        let mut preferences: Preferences = serde_json::from_str("{}").unwrap();
        assert!(preferences.language.is_empty());
        for language in ["en", "fr", ""] {
            preferences.language = language.into();
            preferences.save(directory.path()).unwrap();
            assert_eq!(Preferences::load(directory.path()).language, language);
        }
        preferences.language = "unsupported".into();
        preferences.normalize();
        assert!(preferences.language.is_empty());
    }

    #[test]
    fn individual_listening_volume_keeps_mute_separate_and_matches_all_devices() {
        let directory = tempfile::tempdir().unwrap();
        let mut preferences = Preferences::default();
        preferences.participant_volumes.insert(
            "@alice:sion.test".into(),
            ParticipantVolume {
                volume: 0.35,
                muted: false,
            },
        );
        assert_eq!(preferences.participant_gain("@alice:sion.test:PC"), 0.35);
        assert_eq!(preferences.participant_gain("@alice:sion.test:PHONE"), 0.35);
        assert_eq!(preferences.participant_gain("@alice:sion.test.evil:PC"), 1.);
        preferences
            .participant_volumes
            .get_mut("@alice:sion.test")
            .unwrap()
            .muted = true;
        assert_eq!(preferences.participant_gain("@alice:sion.test:PC"), 0.);
        preferences.save(directory.path()).unwrap();
        let mut restored = Preferences::load(directory.path());
        assert_eq!(restored.participant_gain("@alice:sion.test:PHONE"), 0.);
        restored
            .participant_volumes
            .get_mut("@alice:sion.test")
            .unwrap()
            .muted = false;
        assert_eq!(restored.participant_gain("@alice:sion.test:PHONE"), 0.35);
    }

    #[test]
    fn library_volumes_and_enabled_states_are_independent_and_persisted() {
        let mut preferences: Preferences = serde_json::from_str(r#"{"sound_volume":0.3}"#).unwrap();
        assert_eq!(preferences.sound_volume, 0.3); // Preserve an existing profile.
        assert_eq!(preferences.meme_volume, 0.5);
        preferences.meme_volume = 0.8;
        assert_eq!(preferences.board_gain(false, 2.), Some(0.6));
        assert_eq!(preferences.board_gain(true, 2.), Some(1.6));
        preferences.soundboard_enabled = false;
        assert_eq!(preferences.board_gain(false, 1.), None);
        assert_eq!(preferences.board_gain(true, 1.), Some(0.8));
        preferences.memeboard_enabled = false;
        preferences.soundboard_enabled = true;
        assert_eq!(preferences.board_gain(false, 1.), Some(0.3));
        assert_eq!(preferences.board_gain(true, 1.), None);
        assert_eq!(preferences.board_gain(false, f32::NAN), None);
        preferences.board_categories[1] = "Films/Comédies".into();
        preferences.board_top[0] = true;
        let directory = tempfile::tempdir().unwrap();
        preferences.save(directory.path()).unwrap();
        let restored = Preferences::load(directory.path());
        assert_eq!(restored.board_gain(true, 1.), None);
        assert_eq!(restored.board_gain(false, 1.), Some(0.3));
        assert_eq!(restored.board_categories[1], "Films/Comédies");
        assert!(restored.board_top[0]);
    }
    #[test]
    fn previous_gpui_layout_migrates_once_and_keeps_new_independent_sizes() {
        let mut preferences:Preferences=serde_json::from_value(serde_json::json!({"sidebar_width":310,"panel_width":420,"sidebar_visible":false,"accent":0x7e57c2})).unwrap();
        preferences.normalize();
        assert_eq!(preferences.layout.sidebar_width, 310.);
        assert_eq!(
            preferences.layout.sidebar_mode,
            crate::layout::SidebarMode::Hidden
        );
        assert_eq!(preferences.layout.size("right"), 420.);
        assert_eq!(preferences.accent_custom, Some(0x7e57c2));
        preferences.layout.set_size("right", 500.);
        preferences.normalize();
        assert_eq!(preferences.layout.size("right"), 500.);
        assert_eq!(preferences.layout.size("left"), 360.);
    }
    #[test]
    fn repairs_invalid_preferences_and_preserves_drafts() {
        let mut preferences = Preferences {
            font_size: f32::NAN,
            sidebar_width: -10.,
            panels: vec!["members".into(), "obsolete".into(), "members".into()],
            ..Default::default()
        };
        preferences
            .drafts
            .insert("!one:server".into(), "brouillon".into());
        preferences.normalize();
        assert_eq!(preferences.font_size, 14.);
        assert_eq!(preferences.sidebar_width, 200.);
        assert_eq!(preferences.panels, vec!["members"]);
        let directory = tempfile::tempdir().unwrap();
        preferences.save(directory.path()).unwrap();
        assert_eq!(
            Preferences::load(directory.path()).drafts["!one:server"],
            "brouillon"
        );
    }
    #[test]
    fn separate_profiles_and_private_files() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested/preferences.json");
        private_write(&path, b"{}").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    /// A profile written before the single-FFmpeg work still carries
    /// `ffmpeg_path`. Dropping the field must not reset the rest of the
    /// profile: serde ignores unknown keys, and every stored setting survives.
    #[test]
    fn legacy_profile_with_an_ffmpeg_path_still_loads_every_other_setting() {
        let directory = tempfile::tempdir().unwrap();
        let legacy = r#"{
            "ffmpeg_path": "/home/flamme/.local/bin/ffmpeg",
            "ytdlp_path": "/custom/yt-dlp",
            "theme_id": "sion-light",
            "server": "https://sion.example.org",
            "font_size": 17.0,
            "sidebar_width": 300.0,
            "dark": false,
            "link_previews": false,
            "drafts": {"!one:server": "brouillon ancien"}
        }"#;
        std::fs::write(directory.path().join("preferences.json"), legacy).unwrap();
        let loaded = Preferences::load(directory.path());
        assert_eq!(loaded.ytdlp_path, "/custom/yt-dlp");
        assert_eq!(loaded.theme_id, "sion-light");
        assert_eq!(loaded.server, "https://sion.example.org");
        assert_eq!(loaded.font_size, 17.);
        assert_eq!(loaded.sidebar_width, 300.);
        assert!(!loaded.dark);
        assert!(!loaded.link_previews);
        assert_eq!(loaded.drafts["!one:server"], "brouillon ancien");
        // Saving rewrites the profile without the obsolete key.
        loaded.save(directory.path()).unwrap();
        let saved = std::fs::read_to_string(directory.path().join("preferences.json")).unwrap();
        assert!(!saved.contains("ffmpeg_path"), "{saved}");
        assert_eq!(Preferences::load(directory.path()).theme_id, "sion-light");
    }

    #[test]
    fn remembered_site_profiles_round_trip_and_never_print_the_profile() {
        let mut preferences = Preferences::default();
        preferences.video_sites.insert(
            "instagram".into(),
            VideoSiteProfile {
                browser: "firefox".into(),
                profile: Some(Private("/home/secret/.mozilla/firefox/ab.default".into())),
                always: true,
            },
        );
        let text = serde_json::to_string(&preferences).unwrap();
        let back: Preferences = serde_json::from_str(&text).unwrap();
        assert_eq!(back.video_sites, preferences.video_sites);
        let debug = format!("{preferences:?}");
        assert!(!debug.contains("/home/secret"), "profil visible dans Debug");
        // Older preferences: no memory, no error.
        let old: Preferences = serde_json::from_str("{}").unwrap();
        assert!(old.video_sites.is_empty());
    }
}

fn partage_1080() -> u32 {
    1080
}

fn partage_15() -> u32 {
    15
}

fn partage_debit() -> u32 {
    5_000_000
}

fn partage_auto() -> String {
    "auto".into()
}

fn volume_plein() -> f32 {
    1.
}

fn video_import_auto_par_defaut() -> bool {
    true
}
