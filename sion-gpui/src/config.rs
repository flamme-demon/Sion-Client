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
#[serde(default)]
pub struct Preferences {
    #[serde(default)]
    pub layout_revision: u32,
    pub layout: crate::layout::DesktopLayout,
    pub theme_id: String,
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
    pub active_room: Option<String>,
    pub active_space: Option<String>,
    pub panels: Vec<String>,
    pub panel_positions: BTreeMap<String, String>,
    pub drafts: BTreeMap<String, String>,
    pub input_device: String,
    pub output_device: String,
    pub participant_volumes: BTreeMap<String, ParticipantVolume>,
    pub echo_cancellation: bool,
    pub auto_gain_control: bool,
    pub noise_suppression: bool,
    pub sound_volume: f32,
    pub meme_volume: f32,
    pub soundboard_enabled: bool,
    pub memeboard_enabled: bool,
    pub push_to_talk: bool,
    pub share_system_audio: bool,
    pub global_shortcuts: bool,
    pub mute_shortcut: String,
    pub deafen_shortcut: String,
    pub push_shortcut: String,
    pub voice_channel_sounds: bool,
    pub mute_sounds_when_deafened: bool,
    pub recent_emojis: Vec<String>,
    pub notification_mode: String,
    pub notification_preview: bool,
    pub transcription_model: Option<String>,
    pub transcription_language: String,
    pub tts_engine: Option<String>,
    pub camera_device: String,
    pub camera_settings: serde_json::Value,
    pub sound_favorites: Vec<String>,
    pub meme_favorites: Vec<String>,
    pub sound_counts: BTreeMap<String, u64>,
    pub meme_counts: BTreeMap<String, u64>,
    pub board_categories: [String; 2],
    pub board_top: [bool; 2],
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            layout_revision: 2,
            layout: crate::layout::DesktopLayout::default(),
            theme_id: "sion-dark".into(),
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
            active_room: None,
            active_space: None,
            panels: vec![],
            panel_positions: BTreeMap::new(),
            drafts: BTreeMap::new(),
            input_device: String::new(),
            output_device: String::new(),
            participant_volumes: BTreeMap::new(),
            echo_cancellation: true,
            auto_gain_control: true,
            noise_suppression: true,
            sound_volume: 0.2,
            meme_volume: 0.5,
            soundboard_enabled: true,
            memeboard_enabled: true,
            push_to_talk: false,
            share_system_audio: false,
            global_shortcuts: false,
            mute_shortcut: "f8".into(),
            deafen_shortcut: "f9".into(),
            push_shortcut: "f10".into(),
            voice_channel_sounds: true,
            mute_sounds_when_deafened: false,
            recent_emojis: vec![],
            notification_mode: "mentions".into(),
            notification_preview: true,
            transcription_model: None,
            transcription_language: "fr".into(),
            tts_engine: None,
            camera_device: String::new(),
            camera_settings: serde_json::json!({}),
            sound_favorites: vec![],
            meme_favorites: vec![],
            sound_counts: BTreeMap::new(),
            meme_counts: BTreeMap::new(),
            board_categories: [String::new(), String::new()],
            board_top: [false; 2],
        }
    }
}

impl Preferences {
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
        self.participant_volumes.retain(|user, volume| {
            volume.volume = bound(volume.volume, 0., 2., 1.);
            !user.is_empty()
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
        self.recent_emojis.truncate(24);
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
}
