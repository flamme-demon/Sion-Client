//! Correspondance des réglages Tauri (`localStorage`, stores Zustand) vers
//! [`Preferences`]. Fonction pure : aucune lecture disque, aucun accès réseau,
//! aucun secret.
//!
//! Les clés sans équivalent sont listées dans `ImportReport.ignored` avec leur
//! raison ; la table complète est dans `docs/reprise-profil-tauri.md`.

// Les `if let Some(value)` imbriqués gardent la valeur empruntée au bon
// endroit : les aplatir en let-chains rendrait les 45 conversions moins
// lisibles que la table de correspondance.
#![allow(clippy::collapsible_if)]

use std::collections::BTreeMap;

use serde_json::Value;

use crate::config::{BoardShortcut, CustomTheme, ParticipantVolume, Preferences};

use super::ImportReport;

/// Convertit une combinaison W3C de Tauri (`Ctrl+KeyM`, `F9`, `Ctrl+Shift+2`)
/// en `gpui::Keystroke` (`ctrl-m`, `f9`, `ctrl-shift-2`).
///
/// Les codes physiques sans caractère stable (ponctuation, pavé numérique)
/// renvoient `None` : mieux vaut garder le défaut GPUI qu'inventer une touche
/// qui dépendrait de la disposition.
pub fn shortcut_to_gpui(combo: &str) -> Option<String> {
    let combo = combo.trim();
    if combo.is_empty() {
        return None;
    }
    let mut ctrl = false;
    let mut shift = false;
    let mut alt = false;
    let mut cmd = false;
    let mut main = None;
    for token in combo.split('+').map(str::trim).filter(|token| !token.is_empty()) {
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ctrl = true,
            "shift" => shift = true,
            "alt" => alt = true,
            "meta" | "cmd" | "super" | "win" => cmd = true,
            _ => {
                if main.is_some() {
                    return None;
                }
                main = Some(code_to_gpui_key(token)?);
            }
        }
    }
    let main = main?;
    let mut parts = Vec::new();
    if ctrl {
        parts.push("ctrl");
    }
    if shift {
        parts.push("shift");
    }
    if alt {
        parts.push("alt");
    }
    if cmd {
        parts.push("cmd");
    }
    parts.push(&main);
    Some(parts.join("-"))
}

fn code_to_gpui_key(code: &str) -> Option<String> {
    let lower = code.to_ascii_lowercase();
    if let Some(letter) = lower.strip_prefix("key")
        && letter.len() == 1
        && letter.as_bytes()[0].is_ascii_alphabetic()
    {
        return Some(letter.to_owned());
    }
    if let Some(digit) = lower.strip_prefix("digit")
        && digit.len() == 1
        && digit.as_bytes()[0].is_ascii_digit()
    {
        return Some(digit.to_owned());
    }
    if let Some(function) = lower.strip_prefix('f')
        && function.parse::<u8>().is_ok_and(|number| (1..=24).contains(&number))
    {
        return Some(format!("f{function}"));
    }
    let named = match lower.as_str() {
        "space" => "space",
        "enter" => "enter",
        "escape" => "escape",
        "tab" => "tab",
        "backspace" => "backspace",
        "insert" => "insert",
        "delete" => "delete",
        "home" => "home",
        "end" => "end",
        "pageup" => "pageup",
        "pagedown" => "pagedown",
        "arrowleft" => "left",
        "arrowright" => "right",
        "arrowup" => "up",
        "arrowdown" => "down",
        // Combinaisons historiques (`Ctrl+A`) déjà normalisées par Tauri.
        "a" | "b" | "c" | "d" | "e" | "f" | "g" | "h" | "i" | "j" | "k" | "l" | "m"
        | "n" | "o" | "p" | "q" | "r" | "s" | "t" | "u" | "v" | "w" | "x" | "y" | "z" => {
            return Some(lower);
        }
        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => return Some(lower),
        _ => return None,
    };
    Some(named.to_owned())
}

fn state_of<'a>(documents: &'a BTreeMap<String, Value>, key: &str) -> Option<&'a Value> {
    documents.get(key)?.get("state")
}

fn parse_documents(storage: &BTreeMap<String, String>) -> BTreeMap<String, Value> {
    storage
        .iter()
        .filter_map(|(key, raw)| serde_json::from_str(raw).ok().map(|value| (key.clone(), value)))
        .collect()
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|number| number.is_finite())
}

fn text(value: &Value) -> Option<&str> {
    value.as_str()
}

fn hex_color(value: &str) -> Option<u32> {
    let value = value.trim();
    let value = value.strip_prefix('#')?;
    (value.len() == 6)
        .then(|| u32::from_str_radix(value, 16).ok())
        .flatten()
}

fn panel_id(value: &str) -> Option<&'static str> {
    match value {
        "members" => Some("members"),
        "soundboard" => Some("soundboard"),
        "memeboard" => Some("memeboard"),
        "transcript" | "transcription" => Some("transcription"),
        "pinned" | "pins" => Some("pins"),
        _ => None,
    }
}

fn imported(report: &mut ImportReport, tauri_key: &str, gpui_field: &str) {
    report
        .imported
        .insert(tauri_key.to_owned(), gpui_field.to_owned());
}

/// Applique les réglages Tauri à `prefs`. Ne touche ni au disque ni au réseau.
pub fn map_tauri(
    storage: &BTreeMap<String, String>,
    prefs: &mut Preferences,
    report: &mut ImportReport,
) {
    let documents = parse_documents(storage);

    // `sion-settings` : le gros store Zustand.
    if let Some(state) = state_of(&documents, "sion-settings") {
        map_settings(state, prefs, report);
    } else if storage.contains_key("sion-settings") {
        report.ignore("sion-settings", "JSON Zustand illisible");
    } else {
        report
            .notes
            .push("localStorage Tauri sans sion-settings".into());
    }

    // `sion-layout`
    if let Some(state) = state_of(&documents, "sion-layout") {
        map_layout(state, prefs, report);
    } else if storage.contains_key("sion-layout") {
        report.ignore("sion-layout", "JSON Zustand illisible");
    }

    // `sion-theme`
    if let Some(state) = state_of(&documents, "sion-theme") {
        map_theme(state, prefs, report);
    } else if storage.contains_key("sion-theme") {
        report.ignore("sion-theme", "JSON Zustand illisible");
    }

    // `sion-recent-emojis`
    if let Some(state) = state_of(&documents, "sion-recent-emojis") {
        map_recent_emojis(state, prefs, report);
    }

    // Le serveur et le dernier identifiant sont des chaînes brutes.
    if let Some(server) = storage.get("sion_last_homeserver") {
        let server = server.trim();
        if (server.starts_with("http://") || server.starts_with("https://"))
            && server.len() <= 2048
        {
            prefs.server = server.to_owned();
            imported(report, "sion_last_homeserver", "server");
        } else {
            report.ignore("sion_last_homeserver", "adresse de serveur invalide");
        }
    }

    map_active_space(storage, prefs, report);
    map_board_hotkeys(storage, prefs, report);

    // Clés volontairement sans équivalent. `sion_auth_credentials_rust` n'est
    // jamais lue (filtrée dès le lecteur), on ne consigne que son nom.
    for (key, reason) in [
        (
            "sion_auth_credentials_rust",
            "jeton d'authentification : jamais lu et jamais recopié",
        ),
        (
            "sion-last-read",
            "identifiants d'événement Matrix ; GPUI mémorise des horodatages (ms)",
        ),
        (
            "sion-downloaded-files",
            "liste de fichiers déjà ouverts, gérée par la WebView Tauri",
        ),
        (
            "sion-headset-action",
            "bouton de casque Android, sans équivalent sur ordinateur",
        ),
        (
            "sion_last_username",
            "préremplissage de l'écran de connexion ; GPUI n'a pas de champ",
        ),
        (
            "i18nextLng",
            "cache de détection de langue ; `sion-settings.language` fait foi",
        ),
        ("sion-cache-v4", "cache Tauri"),
    ] {
        if storage.contains_key(key) {
            report.ignore(key, reason);
        }
    }
    for key in storage.keys() {
        if key.starts_with("sion_hierarchies:") {
            report.ignore(key, "cache de hiérarchie, reconstruit par le serveur");
        } else if key.starts_with("mxjssdk_") {
            report.ignore(key, "état du SDK Matrix JS de Tauri");
        }
    }

    // Toute clé restée inconnue reçoit une raison explicite.
    let connues: std::collections::BTreeSet<String> = report
        .imported
        .keys()
        .map(|key| key.split('.').next().unwrap_or(key).to_owned())
        .chain(report.imported.keys().cloned())
        .chain(report.ignored.iter().map(|entry| entry.key.clone()))
        .collect();
    for key in storage.keys() {
        if !connues.contains(key) && !key.starts_with("sion_hierarchies:") {
            report.ignore(key, "aucun équivalent GPUI");
        }
    }
}

/// `sion.soundboard.hotkeys` : `{eventId: "Ctrl+Digit1"}`, sons seulement
/// (Tauri n'avait pas de raccourcis de mèmes). Le nom de chaque son arrive
/// avec la board ; une combinaison introuvable, simple, déjà prise par la
/// voix ou par un autre son n'est pas reprise.
fn map_board_hotkeys(
    storage: &BTreeMap<String, String>,
    prefs: &mut Preferences,
    report: &mut ImportReport,
) {
    const KEY: &str = "sion.soundboard.hotkeys";
    let Some(raw) = storage.get(KEY) else {
        return;
    };
    let Some(map) = serde_json::from_str::<Value>(raw)
        .ok()
        .and_then(|value| value.as_object().cloned())
    else {
        report.ignore(KEY, "JSON illisible");
        return;
    };
    let mut skipped = 0usize;
    let mut added = 0usize;
    for (id, combo) in &map {
        let Some(combo) = combo.as_str() else {
            skipped += 1;
            continue;
        };
        let Some(key) = shortcut_to_gpui(combo) else {
            skipped += 1;
            continue;
        };
        let Some(parsed) = crate::shortcuts::parse(&key) else {
            skipped += 1;
            continue;
        };
        let taken = [
            &prefs.mute_shortcut,
            &prefs.deafen_shortcut,
            &prefs.push_shortcut,
            &prefs.soundboard_shortcut,
            &prefs.memeboard_shortcut,
        ]
        .into_iter()
        .any(|other| crate::shortcuts::matches(&parsed, other))
            || prefs
                .board_shortcuts
                .iter()
                .any(|entry| entry.id == *id || crate::shortcuts::matches(&parsed, &entry.key));
        if id.is_empty() || !crate::shortcuts::global_combo(&parsed) || taken {
            skipped += 1;
            continue;
        }
        prefs.board_shortcuts.push(BoardShortcut {
            id: id.clone(),
            meme: false,
            key,
            label: String::new(),
        });
        added += 1;
    }
    if added > 0 {
        imported(report, KEY, "board_shortcuts");
    } else if !map.is_empty() {
        report.ignore(KEY, "aucune combinaison utilisable par GPUI");
    }
    if skipped > 0 {
        report.notes.push(format!(
            "{skipped} raccourci(s) de son non repris (touche simple, ponctuation, pavé numérique ou déjà prise)"
        ));
    }
}

fn map_settings(state: &Value, prefs: &mut Preferences, report: &mut ImportReport) {
    let Some(object) = state.as_object() else {
        report.ignore("sion-settings", "état Zustand non objet");
        return;
    };
    macro_rules! set {
        ($name:literal, $field:literal) => {
            imported(report, concat!("sion-settings.", $name), $field)
        };
    }

    if let Some(value) = object.get("mutedSpeakAlert").and_then(Value::as_bool) {
        prefs.muted_speak_alert = value;
        set!("mutedSpeakAlert", "muted_speak_alert");
    }
    if let Some(value) = object.get("joinMuted").and_then(Value::as_bool) {
        prefs.join_muted = value;
        set!("joinMuted", "join_muted");
    }
    if let Some(value) = object.get("micThreshold").and_then(number) {
        prefs.mic_threshold = value as f32;
        set!("micThreshold", "mic_threshold");
    }
    if let Some(value) = object.get("muteShortcut").and_then(text) {
        if !value.trim().is_empty() {
            if let Some(shortcut) = shortcut_to_gpui(value) {
                prefs.mute_shortcut = shortcut;
                set!("muteShortcut", "mute_shortcut");
            } else {
                report.ignore(
                    "sion-settings.muteShortcut",
                    "combinaison physique sans équivalent GPUI stable",
                );
            }
        }
    }
    if let Some(value) = object.get("deafenShortcut").and_then(text) {
        if !value.trim().is_empty() {
            if let Some(shortcut) = shortcut_to_gpui(value) {
                prefs.deafen_shortcut = shortcut;
                set!("deafenShortcut", "deafen_shortcut");
            } else {
                report.ignore(
                    "sion-settings.deafenShortcut",
                    "combinaison physique sans équivalent GPUI stable",
                );
            }
        }
    }
    if let Some(value) = object.get("notificationMode").and_then(text) {
        if matches!(value, "all" | "mentions" | "minimal" | "off") {
            prefs.notification_mode = value.to_owned();
            set!("notificationMode", "notification_mode");
        }
    }
    if let Some(value) = object.get("channelSort").and_then(text) {
        if matches!(value, "created" | "name" | "activity") {
            prefs.channel_sort = value.to_owned();
            set!("channelSort", "channel_sort");
        }
    }
    if let Some(value) = object.get("echoCancellation").and_then(Value::as_bool) {
        prefs.echo_cancellation = value;
        set!("echoCancellation", "echo_cancellation");
    }
    if let Some(value) = object.get("autoGainControl").and_then(Value::as_bool) {
        prefs.auto_gain_control = value;
        set!("autoGainControl", "auto_gain_control");
    }
    if let Some(value) = object.get("aiNoiseSuppression").and_then(Value::as_bool) {
        prefs.noise_suppression = value;
        set!("aiNoiseSuppression", "noise_suppression");
    }
    if let Some(value) = object.get("aiNoiseSuppressionMix").and_then(number) {
        prefs.noise_mix = value as f32;
        set!("aiNoiseSuppressionMix", "noise_mix");
    }
    if let Some(value) = object.get("audioQuality").and_then(text) {
        if matches!(value, "voice" | "voiceHD" | "musicStereo") {
            prefs.audio_quality = value.to_owned();
            set!("audioQuality", "audio_quality");
        }
    }
    if let Some(value) = object.get("linkPreviews").and_then(Value::as_bool) {
        prefs.link_previews = value;
        set!("linkPreviews", "link_previews");
    }
    // Les identifiants natifs viennent du même module audio que GPUI.
    if let Some(value) = object.get("nativeAudioInputDevice").and_then(text) {
        prefs.input_device = value.to_owned();
        set!("nativeAudioInputDevice", "input_device");
    }
    if let Some(value) = object.get("nativeAudioOutputDevice").and_then(text) {
        prefs.output_device = value.to_owned();
        set!("nativeAudioOutputDevice", "output_device");
    }
    if let Some(value) = object.get("cameraDeviceId").and_then(text) {
        prefs.camera_device = value.to_owned();
        set!("cameraDeviceId", "camera_device");
    }
    if let Some(value) = object.get("cameraEffects").filter(|value| value.is_object()) {
        prefs.camera_settings = value.clone();
        set!("cameraEffects", "camera_settings");
    }
    if let Some(value) = object.get("videoVolume").and_then(number) {
        prefs.video_volume = value as f32;
        set!("videoVolume", "video_volume");
    }
    if let Some(value) = object.get("ytdlpPath").and_then(text) {
        prefs.ytdlp_path = value.to_owned();
        set!("ytdlpPath", "ytdlp_path");
    }
    if let Some(value) = object.get("ttsEnginePath").and_then(text) {
        prefs.tts_engine = (!value.trim().is_empty()).then(|| value.to_owned());
        set!("ttsEnginePath", "tts_engine");
    }
    if let Some(value) = object.get("defaultChannel").and_then(text) {
        prefs.default_channel = value.to_owned();
        set!("defaultChannel", "default_channel");
    }
    if let Some(value) = object.get("autoJoinVoice").and_then(Value::as_bool) {
        prefs.auto_join_voice = value;
        set!("autoJoinVoice", "auto_join_voice");
    }
    if let Some(value) = object.get("enableGifs").and_then(Value::as_bool) {
        prefs.enable_gifs = value;
        set!("enableGifs", "enable_gifs");
    }
    if let Some(value) = object.get("language").and_then(text) {
        if matches!(value, "" | "fr" | "en") {
            prefs.language = value.to_owned();
            set!("language", "language");
        }
    }
    if let Some(value) = object.get("soundboardEnabled").and_then(Value::as_bool) {
        prefs.soundboard_enabled = value;
        set!("soundboardEnabled", "soundboard_enabled");
    }
    if let Some(value) = object.get("soundboardVolume").and_then(number) {
        prefs.sound_volume = value as f32;
        set!("soundboardVolume", "sound_volume");
    }
    if let Some(value) = object.get("memeboardEnabled").and_then(Value::as_bool) {
        prefs.memeboard_enabled = value;
        set!("memeboardEnabled", "memeboard_enabled");
    }
    if let Some(value) = object.get("memeboardVolume").and_then(number) {
        prefs.meme_volume = value as f32;
        set!("memeboardVolume", "meme_volume");
    }
    if let Some(counts) = object.get("memeboardPlayCounts").and_then(Value::as_object) {
        prefs.meme_counts = counts
            .iter()
            .filter_map(|(key, value)| {
                value
                    .as_u64()
                    .map(|count| (key.clone(), count))
            })
            .collect();
        set!("memeboardPlayCounts", "meme_counts");
    }
    if let Some(value) = object.get("memeboardView").and_then(text) {
        if matches!(value, "all" | "top") {
            prefs.board_top[1] = value == "top";
            set!("memeboardView", "board_top[1]");
        }
    }
    if let Some(value) = object.get("memeboardCategory") {
        if let Some(category) = value.as_str() {
            prefs.board_categories[1] = category.to_owned();
            set!("memeboardCategory", "board_categories[1]");
        }
    }
    if let Some(counts) = object.get("soundboardPlayCounts").and_then(Value::as_object) {
        prefs.sound_counts = counts
            .iter()
            .filter_map(|(key, value)| value.as_u64().map(|count| (key.clone(), count)))
            .collect();
        set!("soundboardPlayCounts", "sound_counts");
    }
    if let Some(view) = object.get("soundboardView").and_then(Value::as_object) {
        if let Some(mode) = view.get("mode").and_then(text) {
            if matches!(mode, "all" | "top") {
                prefs.board_top[0] = mode == "top";
                set!("soundboardView.mode", "board_top[0]");
            }
        }
        if let Some(category) = view.get("category").and_then(text) {
            prefs.board_categories[0] = category.to_owned();
            set!("soundboardView.category", "board_categories[0]");
        }
    }
    if object.get("soundboardOpenAtLaunch").and_then(Value::as_bool) == Some(true)
        && !prefs.panels.iter().any(|panel| panel == "soundboard")
    {
        prefs.panels.push("soundboard".into());
        set!("soundboardOpenAtLaunch", "panels");
    }
    if let Some(value) = object.get("screenShareAudio").and_then(Value::as_bool) {
        prefs.share_system_audio = value;
        set!("screenShareAudio", "share_system_audio");
    }
    if let Some(value) = object.get("screenShareCursorOverlay").and_then(Value::as_bool) {
        prefs.share_cursor_overlay = value;
        set!("screenShareCursorOverlay", "share_cursor_overlay");
    }
    if let Some(value) = object.get("screenShareQualityMode").and_then(text) {
        if matches!(value, "auto" | "custom") {
            prefs.share_quality_mode = value.to_owned();
            set!("screenShareQualityMode", "share_quality_mode");
        }
    }
    if let Some(value) = object.get("screenShareResolution").and_then(text) {
        let resolution = match value {
            "720p" => Some(720),
            "1080p" => Some(1080),
            "1440p" => Some(1440),
            _ => None,
        };
        if let Some(resolution) = resolution {
            prefs.share_resolution = resolution;
            set!("screenShareResolution", "share_resolution");
        }
    }
    if let Some(value) = object.get("screenShareFramerate").and_then(Value::as_u64) {
        if matches!(value, 5 | 15 | 30 | 60) {
            prefs.share_framerate = value as u32;
            set!("screenShareFramerate", "share_framerate");
        }
    }
    if let Some(value) = object.get("screenShareCodec").and_then(text) {
        if matches!(value, "auto" | "av1" | "h264" | "vp9" | "vp8") {
            prefs.share_codec = value.to_owned();
            set!("screenShareCodec", "share_codec");
        }
    }
    if let Some(value) = object.get("screenShareSourceId").and_then(text) {
        if let Some(index) = parse_screen_source(value) {
            prefs.share_source_index = index;
            set!("screenShareSourceId", "share_source_index");
        }
    }
    if let Some(value) = object.get("transcribeModel").and_then(text) {
        if matches!(
            value,
            "whisper-base" | "whisper-small" | "whisper-medium" | "parakeet-v3"
        ) {
            prefs.transcription_preset = value.to_owned();
            set!("transcribeModel", "transcription_preset");
        }
    }
    if let Some(value) = object.get("transcribeLang").and_then(text) {
        if matches!(value, "auto" | "fr" | "en") {
            prefs.transcription_language = value.to_owned();
            set!("transcribeLang", "transcription_language");
        }
    }
    if let Some(values) = object.get("volumesParticipants").and_then(Value::as_object) {
        prefs.participant_volumes = values
            .iter()
            .filter_map(|(user, value)| {
                let object = value.as_object()?;
                let volume = object.get("volume").and_then(number).unwrap_or(1.) as f32;
                let muted = object.get("coupe").and_then(Value::as_bool).unwrap_or(false);
                Some((
                    user.clone(),
                    ParticipantVolume { volume, muted },
                ))
            })
            .collect();
        set!("volumesParticipants", "participant_volumes");
    }
    if let Some(value) = object.get("voiceChannelSounds").and_then(Value::as_bool) {
        prefs.voice_channel_sounds = value;
        set!("voiceChannelSounds", "voice_channel_sounds");
    }
    if let Some(value) = object.get("muteSoundsWhenDeafened").and_then(Value::as_bool) {
        prefs.mute_sounds_when_deafened = value;
        set!("muteSoundsWhenDeafened", "mute_sounds_when_deafened");
    }
    if let Some(value) = object.get("experimentalUpdates").and_then(Value::as_bool) {
        prefs.beta_updates = value;
        set!("experimentalUpdates", "beta_updates");
    }

    // Clés explicitement sans équivalent (raisons reprises dans la doc).
    for (name, reason) in [
        ("notifyDM", "GPUI suit notificationMode, sans réglage par MP"),
        ("sidebarView", "la barre GPUI n'a pas de vue Messages directs séparée"),
        (
            "audioInputDevice",
            "identifiant de périphérique WebView, non portable hors navigateur",
        ),
        (
            "audioOutputDevice",
            "identifiant de périphérique WebView, non portable hors navigateur",
        ),
        ("ttsModel", "GPUI choisit le modèle TTS par génération"),
        (
            "voiceSounds",
            "extraits avec plage start/end : réencodage non repris",
        ),
        ("hiddenCategories", "masquage local des catégories soundboard, pas de champ GPUI"),
        (
            "ffmpegPath",
            "GPUI lie FFmpeg dans son module vidéo et n'appelle aucun binaire",
        ),
        ("partagesVideoReseauMobile", "réglage mobile Tauri"),
    ] {
        if object.contains_key(name) {
            report.ignore(format!("sion-settings.{name}"), reason);
        }
    }
}

fn parse_screen_source(value: &str) -> Option<u32> {
    let rest = value.strip_prefix("screen:")?;
    let index = rest.split(':').next()?;
    index.parse::<u32>().ok().filter(|index| *index <= 15)
}

fn map_layout(state: &Value, prefs: &mut Preferences, report: &mut ImportReport) {
    let Some(object) = state.as_object() else {
        report.ignore("sion-layout", "état Zustand non objet");
        return;
    };
    if let Some(width) = object.get("sidebarWidth").and_then(number) {
        prefs.layout.sidebar_width = width as f32;
        prefs.sidebar_width = width as f32;
        imported(report, "sion-layout.sidebarWidth", "layout.sidebar_width");
    }
    if let Some(mode) = object.get("sidebarMode").and_then(text) {
        let mode = match mode {
            "full" => Some(crate::layout::SidebarMode::Full),
            "rail" => Some(crate::layout::SidebarMode::Rail),
            "hidden" => Some(crate::layout::SidebarMode::Hidden),
            _ => None,
        };
        if let Some(mode) = mode {
            prefs.layout.sidebar_mode = mode;
            imported(report, "sion-layout.sidebarMode", "layout.sidebar_mode");
        }
    }
    if let Some(side) = object.get("sidebarSide").and_then(text) {
        if matches!(side, "left" | "right") {
            prefs.layout.sidebar_side = side.to_owned();
            imported(report, "sion-layout.sidebarSide", "layout.sidebar_side");
        }
    }
    for (tauri_key, zone) in [
        ("largeurPanneau", "right"),
        ("largeurPanneauGauche", "left"),
        ("hauteurPanneauxBas", "bottom"),
        ("hauteurPanneauxHaut", "top"),
    ] {
        if let Some(value) = object.get(tauri_key).and_then(number) {
            prefs.layout.set_size(zone, value as f32);
            imported(
                report,
                &format!("sion-layout.{tauri_key}"),
                &format!("layout.zone_sizes.{zone}"),
            );
        }
    }
    if let Some(panels) = object.get("panneaux").and_then(Value::as_array) {
        let mut mapped = Vec::new();
        for panel in panels.iter().filter_map(Value::as_str) {
            if let Some(panel) = panel_id(panel)
                && !mapped.iter().any(|known| known == panel)
            {
                mapped.push(panel.to_owned());
            }
        }
        prefs.panels = mapped;
        imported(report, "sion-layout.panneaux", "panels");
    }
    if let Some(positions) = object.get("positionsPanneaux").and_then(Value::as_object) {
        prefs.panel_positions = positions
            .iter()
            .filter_map(|(panel, zone)| {
                let panel = panel_id(panel)?;
                let zone = zone.as_str().filter(|zone| {
                    matches!(*zone, "left" | "right" | "top" | "bottom")
                })?;
                Some((panel.to_owned(), zone.to_owned()))
            })
            .collect();
        imported(
            report,
            "sion-layout.positionsPanneaux",
            "panel_positions",
        );
    }
    if let Some(value) = object.get("positionEspaces").and_then(text) {
        if matches!(value, "left" | "right" | "top" | "bottom") {
            prefs.layout.navigation_position = value.to_owned();
            imported(
                report,
                "sion-layout.positionEspaces",
                "layout.navigation_position",
            );
        }
    }
    if let Some(value) = object.get("shareViewMaxVh").and_then(number) {
        prefs.layout.share_height_vh = value as f32;
        imported(
            report,
            "sion-layout.shareViewMaxVh",
            "layout.share_height_vh",
        );
    }
    if let Some(dock) = object.get("shareDock").and_then(text) {
        if matches!(dock, "inline" | "floating") {
            prefs.layout.share_floating = dock == "floating";
            imported(report, "sion-layout.shareDock", "layout.share_floating");
        }
    }
    if let Some(rect) = object.get("shareFloating").and_then(Value::as_object) {
        let mut values = [f32::NAN; 4];
        for (index, key) in ["x", "y", "w", "h"].iter().enumerate() {
            if let Some(value) = rect.get(*key).and_then(number) {
                values[index] = value as f32;
            }
        }
        if values.iter().all(|value| value.is_finite()) {
            prefs.layout.share_rect = values;
            imported(
                report,
                "sion-layout.shareFloating",
                "layout.share_rect",
            );
        }
    }
    if let Some(backgrounds) = object.get("panelBackgrounds").and_then(Value::as_object) {
        for (scope, config) in backgrounds {
            let scope = match scope.as_str() {
                "chat" => "chat",
                "channels" => "channels",
                other => match panel_id(other) {
                    Some(panel) => panel,
                    None => continue,
                },
            };
            let Some(config) = config.as_object() else {
                continue;
            };
            let Some(path) = config.get("path").and_then(text).filter(|path| !path.is_empty())
            else {
                continue;
            };
            prefs.layout.backgrounds.insert(
                scope.to_owned(),
                crate::layout::Background {
                    path: path.to_owned(),
                    opacity: config.get("opacity").and_then(number).unwrap_or(0.45) as f32,
                    mode: config
                        .get("mode")
                        .and_then(text)
                        .unwrap_or("veil")
                        .to_owned(),
                    anchor: config
                        .get("anchor")
                        .and_then(text)
                        .unwrap_or("mc")
                        .to_owned(),
                },
            );
            imported(
                report,
                &format!("sion-layout.panelBackgrounds.{scope}"),
                &format!("layout.backgrounds.{scope}"),
            );
        }
    }
    if object.contains_key("panneau") {
        report.ignore(
            "sion-layout.panneau",
            "GPUI n'a pas de panneau actif unique mémorisé",
        );
    }
}

fn map_theme(state: &Value, prefs: &mut Preferences, report: &mut ImportReport) {
    let Some(object) = state.as_object() else {
        report.ignore("sion-theme", "état Zustand non objet");
        return;
    };
    let mut custom_themes = Vec::new();
    if let Some(themes) = object.get("customThemes").and_then(Value::as_array) {
        for theme in themes {
            let Some(theme) = theme.as_object() else {
                continue;
            };
            let Some(id) = theme.get("id").and_then(text) else {
                continue;
            };
            if !id.starts_with("custom-") {
                continue;
            }
            let tokens = theme
                .get("tokens")
                .and_then(Value::as_object)
                .map(|tokens| {
                    tokens
                        .iter()
                        .filter_map(|(key, value)| {
                            (key.starts_with("color-") || key.starts_with("font-family-"))
                                .then(|| value.as_str().map(|value| (key.clone(), value.to_owned())))
                                .flatten()
                        })
                        .collect::<BTreeMap<_, _>>()
                })
                .unwrap_or_default();
            custom_themes.push(CustomTheme {
                id: id.to_owned(),
                name: theme
                    .get("name")
                    .and_then(text)
                    .unwrap_or("Thème importé")
                    .to_owned(),
                author: theme.get("author").and_then(text).map(str::to_owned),
                mode: if theme.get("mode").and_then(text) == Some("light") {
                    "light".into()
                } else {
                    "dark".into()
                },
                tokens,
            });
        }
    }
    if !custom_themes.is_empty() {
        prefs.custom_themes = custom_themes;
        imported(report, "sion-theme.customThemes", "custom_themes");
    }
    if let Some(theme_id) = object.get("themeId").and_then(text) {
        let known = matches!(theme_id, "sion-dark" | "sion-light" | "sion-amoled")
            || prefs.custom_themes.iter().any(|theme| theme.id == theme_id);
        if known {
            prefs.theme_id = theme_id.to_owned();
            if let Some(theme) = prefs.custom_themes.iter().find(|theme| theme.id == theme_id) {
                prefs.dark = theme.mode == "dark";
                prefs.theme_tokens = theme.tokens.clone();
            } else {
                prefs.dark = theme_id != "sion-light";
                prefs.theme_tokens.clear();
            }
            imported(report, "sion-theme.themeId", "theme_id + dark");
        } else {
            report.ignore(
                "sion-theme.themeId",
                "thème inconnu de GPUI (thème fourni absent de la liste reprise)",
            );
        }
    }
    if let Some(accent) = object.get("accent") {
        if let Some(accent) = accent.as_str().and_then(hex_color) {
            prefs.accent = accent;
            prefs.accent_custom = Some(accent);
            imported(report, "sion-theme.accent", "accent_custom");
        }
    }
}

fn map_recent_emojis(state: &Value, prefs: &mut Preferences, report: &mut ImportReport) {
    let Some(object) = state.as_object() else {
        report.ignore("sion-recent-emojis", "état Zustand non objet");
        return;
    };
    if let Some(usage) = object.get("_usage").and_then(Value::as_object) {
        prefs.emoji_counts = usage
            .iter()
            .filter_map(|(emoji, value)| {
                value
                    .get("count")
                    .and_then(Value::as_u64)
                    .map(|count| (emoji.clone(), count))
            })
            .collect();
        imported(report, "sion-recent-emojis._usage", "emoji_counts");
    }
    if let Some(recent) = object.get("recent").and_then(Value::as_array) {
        prefs.recent_emojis = recent
            .iter()
            .filter_map(Value::as_str)
            .take(8)
            .map(str::to_owned)
            .collect();
        imported(report, "sion-recent-emojis.recent", "recent_emojis");
    }
}

fn map_active_space(
    storage: &BTreeMap<String, String>,
    prefs: &mut Preferences,
    report: &mut ImportReport,
) {
    let prefix = "sion_espace_actif:";
    let candidates: Vec<(&String, &String)> = storage
        .iter()
        .filter(|(key, _)| key.starts_with(prefix))
        .collect();
    if candidates.is_empty() {
        return;
    }
    let last_username = storage.get("sion_last_username").map(String::as_str);
    let selected = if candidates.len() == 1 {
        candidates.first()
    } else {
        last_username.and_then(|user| {
            candidates
                .iter()
                .find(|(key, _)| key.strip_prefix(prefix) == Some(user))
        })
    };
    let Some((key, space)) = selected else {
        for (key, _) in &candidates {
            report.ignore(
                (*key).clone(),
                "plusieurs comptes Tauri : espace actif ambigu",
            );
        }
        return;
    };
    if space.starts_with('!') && space.len() <= 255 {
        prefs.active_space = Some((*space).clone());
        imported(report, key, "active_space");
    } else {
        report.ignore((*key).clone(), "espace actif invalide");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn storage(settings: Value, extra: &[(&str, &str)]) -> BTreeMap<String, String> {
        let mut storage = BTreeMap::from([(
            "sion-settings".to_owned(),
            json!({"state": settings, "version": 2}).to_string(),
        )]);
        for (key, value) in extra {
            storage.insert((*key).to_owned(), (*value).to_owned());
        }
        storage
    }

    #[test]
    fn shortcut_conversion_handles_w3c_codes_and_letters() {
        assert_eq!(shortcut_to_gpui("Ctrl+KeyM").as_deref(), Some("ctrl-m"));
        assert_eq!(
            shortcut_to_gpui("Ctrl+Shift+KeyM").as_deref(),
            Some("ctrl-shift-m")
        );
        assert_eq!(shortcut_to_gpui("F8").as_deref(), Some("f8"));
        assert_eq!(shortcut_to_gpui("Alt+F24").as_deref(), Some("alt-f24"));
        assert_eq!(shortcut_to_gpui("").as_deref(), None);
        assert_eq!(shortcut_to_gpui("Ctrl+").as_deref(), None);
        assert_eq!(shortcut_to_gpui("Ctrl+Backquote").as_deref(), None);
    }

    #[test]
    fn volumes_and_codecs_and_language_are_mapped() {
        let mut prefs = Preferences::default();
        let mut report = ImportReport::default();
        map_tauri(
            &storage(
                json!({
                    "soundboardVolume": 0.3,
                    "memeboardVolume": 0.4,
                    "videoVolume": 0.8,
                    "screenShareCodec": "h264",
                    "screenShareResolution": "1440p",
                    "screenShareFramerate": 30,
                    "screenShareQualityMode": "custom",
                    "language": "en",
                    "volumesParticipants": {
                        "@a:sion": {"volume": 0.5, "coupe": true}
                    }
                }),
                &[],
            ),
            &mut prefs,
            &mut report,
        );
        assert_eq!(prefs.sound_volume, 0.3);
        assert_eq!(prefs.meme_volume, 0.4);
        assert_eq!(prefs.video_volume, 0.8);
        assert_eq!(prefs.share_codec, "h264");
        assert_eq!(prefs.share_resolution, 1440);
        assert_eq!(prefs.share_framerate, 30);
        assert_eq!(prefs.share_quality_mode, "custom");
        assert_eq!(prefs.language, "en");
        assert_eq!(prefs.participant_volumes["@a:sion"].volume, 0.5);
        assert!(prefs.participant_volumes["@a:sion"].muted);
        assert!(!report.imported.contains_key("sion-settings.muteShortcut"));
    }

    #[test]
    fn shortcuts_keep_gpui_defaults_when_tauri_has_an_empty_value() {
        let mut prefs = Preferences::default();
        let mut report = ImportReport::default();
        map_tauri(
            &storage(
                json!({
                    "muteShortcut": "",
                    "deafenShortcut": "Ctrl+KeyM"
                }),
                &[],
            ),
            &mut prefs,
            &mut report,
        );
        assert_eq!(prefs.mute_shortcut, "f8");
        assert_eq!(prefs.deafen_shortcut, "ctrl-m");
    }

    #[test]
    fn layout_and_theme_preserve_scopes_paths_and_custom_themes() {
        let mut prefs = Preferences::default();
        let mut report = ImportReport::default();
        let mut storage = storage(json!({}), &[]);
        storage.insert(
            "sion-layout".into(),
            json!({"state": {
                "sidebarWidth": 200,
                "sidebarMode": "rail",
                "panneaux": ["members", "transcript"],
                "positionsPanneaux": {"transcript":"right","pinned":"left"},
                "panelBackgrounds": {"chat": {"path":"/tmp/fond.webp","opacity":0.55,"mode":"veil","anchor":"mc"}}
            }, "version": 8})
            .to_string(),
        );
        storage.insert(
            "sion-theme".into(),
            json!({"state": {
                "themeId": "custom-abc",
                "customThemes": [{"id":"custom-abc","name":"Perso","mode":"light","format":1,
                    "tokens":{"color-primary":"#123456","ignored":"x"}}],
                "accent": "#01796f"
            }, "version": 1})
            .to_string(),
        );
        map_tauri(&storage, &mut prefs, &mut report);
        assert_eq!(prefs.layout.sidebar_width, 200.);
        assert_eq!(prefs.layout.sidebar_mode, crate::layout::SidebarMode::Rail);
        assert_eq!(prefs.panels, vec!["members", "transcription"]);
        assert_eq!(prefs.panel_positions["pins"], "left");
        assert_eq!(prefs.layout.backgrounds["chat"].path, "/tmp/fond.webp");
        assert_eq!(prefs.theme_id, "custom-abc");
        assert!(!prefs.dark);
        assert_eq!(prefs.custom_themes[0].tokens["color-primary"], "#123456");
        assert!(!prefs.custom_themes[0].tokens.contains_key("ignored"));
        assert_eq!(prefs.accent_custom, Some(0x01796f));
    }

    #[test]
    fn sound_hotkeys_are_kept_when_gpui_can_register_them() {
        let mut prefs = Preferences::default();
        let mut report = ImportReport::default();
        let hotkeys = json!({
            "$a:sion.test": "Ctrl+Digit1",
            "$b:sion.test": "F6",
            "$c:sion.test": "KeyA",
            "$d:sion.test": "F8",
            "$e:sion.test": "Ctrl+Backquote",
            "$f:sion.test": "Alt+Shift+KeyT",
            "$g:sion.test": "Ctrl+1",
        })
        .to_string();
        let values = storage(json!({}), &[("sion.soundboard.hotkeys", &hotkeys)]);
        map_tauri(&values, &mut prefs, &mut report);
        let kept: Vec<_> = prefs
            .board_shortcuts
            .iter()
            .map(|entry| (entry.id.as_str(), entry.key.as_str(), entry.meme))
            .collect();
        // Touche simple, Muet (F8), ponctuation et doublon de Ctrl+1 écartés.
        assert_eq!(
            kept,
            [
                ("$a:sion.test", "ctrl-1", false),
                ("$b:sion.test", "f6", false),
                ("$f:sion.test", "shift-alt-t", false),
            ]
        );
        assert_eq!(
            report.imported.get("sion.soundboard.hotkeys").map(String::as_str),
            Some("board_shortcuts")
        );
        assert!(!report
            .ignored
            .iter()
            .any(|entry| entry.key == "sion.soundboard.hotkeys"));
        assert!(report.notes.iter().any(|note| note.starts_with("4 ")));
    }

    #[test]
    fn unknown_keys_and_known_unmapped_keys_get_a_reason() {
        let mut prefs = Preferences::default();
        let mut report = ImportReport::default();
        let mut values = storage(json!({"ttsModel": "chatterbox"}), &[]);
        values.insert("sion-last-read".into(), "{}".into());
        values.insert("inconnue".into(), "x".into());
        map_tauri(&values, &mut prefs, &mut report);
        assert!(report.ignored.iter().any(|entry| entry.key == "sion-last-read"));
        assert!(report
            .ignored
            .iter()
            .any(|entry| entry.key == "inconnue"));
        assert!(report
            .ignored
            .iter()
            .any(|entry| entry.key == "sion-settings.ttsModel"));
    }

    #[test]
    fn active_space_uses_the_tauri_account_when_several_exist() {
        let mut prefs = Preferences::default();
        let mut report = ImportReport::default();
        let values = storage(
            json!({}),
            &[
                ("sion_last_username", "@me:sion"),
                ("sion_espace_actif:@other:sion", "!other:sion"),
                ("sion_espace_actif:@me:sion", "!mine:sion"),
            ],
        );
        map_tauri(&values, &mut prefs, &mut report);
        assert_eq!(prefs.active_space.as_deref(), Some("!mine:sion"));
    }

    #[test]
    fn emoji_counts_and_frequency_order_are_kept() {
        let mut prefs = Preferences::default();
        let mut report = ImportReport::default();
        let mut values = storage(json!({}), &[]);
        values.insert(
            "sion-recent-emojis".into(),
            json!({"state":{"_usage":{"😂":{"count":5,"lastUsed":2},"❤️":{"count":1,"lastUsed":3}},
                "recent":["😂","❤️"]},"version":2})
            .to_string(),
        );
        map_tauri(&values, &mut prefs, &mut report);
        assert_eq!(prefs.recent_emojis, vec!["😂", "❤️"]);
        assert_eq!(prefs.emoji_counts["😂"], 5);
    }
}
