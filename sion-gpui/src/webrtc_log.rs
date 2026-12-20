//! Journalisation libwebrtc pour le partage d'écran et le diagnostic vocal.
//!
//! Le portail xdg ScreenCast ne parle qu'en messages WebRTC (`RTC_LOG`), pas
//! dans le journal GPUI : sans ce puits, une capture qui n'obtient aucune
//! image ne laisse aucune trace de l'endroit où la séquence s'arrête. On
//! reprend le filtre de Tauri (`voice_engine::install_webrtc_log_sink`) en y
//! ajoutant les jalons du portail, qui ne contiennent pas tous « portal ».
//!
//! Depuis que ce puits relaie aussi les WARN/ERROR, il rend visibles les
//! messages bénins que Tauri affiche déjà sans conséquence. Le classement
//! ci-dessous les abaisse en debug : seuls les ERROR (dédupliqués) et les
//! WARN des fichiers de capture/portail/encodeur restent en warn, et les
//! jalons portail restent en info. Les diagnostics `[Sion][capture]` du
//! capteur vendored, émis en LS_WARNING pour apparaître dans tous les
//! journaux, sont des jalons : ils passent en info. `SION_WEBRTC_LOG=all`
//! réaffiche tout.

use crate::sync_ext::LockExt;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use webrtc_sys::webrtc::ffi::LoggingSeverity;

/// Jalons du portail conservés pour le diagnostic (`--check-portal-screencast`).
static PORTAL_MESSAGES: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
const MAX_PORTAL_MESSAGES: usize = 256;

fn portal_messages() -> &'static Mutex<Vec<String>> {
    PORTAL_MESSAGES.get_or_init(|| Mutex::new(Vec::new()))
}

/// Dernière émission de chaque ERROR pour ne pas répéter la même file:ligne.
static REPEATS: OnceLock<Mutex<HashMap<String, Repeat>>> = OnceLock::new();

/// Une ERROR identique n'est réaffichée qu'après ce délai (compteur joint).
const REPEAT_INTERVAL: Duration = Duration::from_secs(60);

/// Borne la table de déduplication ; un dépassement la vide.
const MAX_REPEAT_KEYS: usize = 256;

#[derive(Debug)]
struct Repeat {
    count: u64,
    notified: Instant,
}

/// Niveau final d'un message après classement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Relay {
    Drop,
    Debug,
    Info,
    Warn,
    Error,
}

/// Vrai pour un message de la séquence ScreenCast/PipeWire, y compris ceux
/// qui ne citent ni « portal » ni « PipeWire » (« Desktop session requested »).
fn portal_milestone(message: &str) -> bool {
    const JALONS: &[&str] = &[
        "CreateRawScreenCapturer",
        "Successfully created proxy for the portal",
        "Failed to get a proxy for the portal",
        "Desktop session requested",
        "Failed to request session",
        "Initializing the session",
        "Failed to initialize the session",
        "Requesting sources from the screen cast session",
        "Sources requested from the screen cast session",
        "Failed to request the sources",
        "Received sources signal from session",
        "Failed to select sources for the screen cast session",
        "Starting the portal session",
        "Subscribed to the start signal",
        "Start signal received",
        "Failed to start the screen cast session",
        "Opening the PipeWire remote",
        "Failed to open the PipeWire remote",
        "Failed to get file descriptor from the list",
        "ScreenCastPortal failed",
        "Received closed signal from session",
    ];
    JALONS.iter().any(|jalon| message.contains(jalon))
}

/// Messages génériques de capture (mêmes termes que le filtre de Tauri).
fn capture_message(message: &str) -> bool {
    message.contains("PipeWire")
        || message.contains("pipewire")
        || message.contains("screencast")
        || message.contains("ScreenCast")
        || message.contains("portal")
        || message.contains("Portal")
        || message.contains("apturer")
        || message.contains("ayland")
}

/// Messages connus, déjà présents chez Tauri, sans action pour le diagnostic :
/// ils sont visibles en debug seulement.
fn benign_message(message: &str) -> bool {
    const BENINS: &[&str] = &[
        // Sondage de latence sur une piste reçue déjà retirée.
        "Can't query latency",
        "Attempting to get RTP receive parameters",
        // Absence de feedback TWCC chez un pair ancien.
        "Inconsistent congestion control feedback types",
        // Candidats TCP vus sur le même composant que l'UDP.
        "Candidate has an unknown component",
        "DataChannelObserver - adapter needed",
        // STUN IPv6 que le serveur ignore.
        "STUN server address is incompatible",
        "SDP munging:",
        // Histogrammes APM absents du build.
        "Will not log any `WebRTC.Audio.Apm.",
        // L'ADM rebranche son transport pendant le partage.
        "Setting audio transport while media is active",
    ];
    BENINS.iter().any(|benin| message.contains(benin))
}

/// Diagnostics volontaires de Sion dans le code vendored (`[Sion][capture]`
/// pour le capteur, `[Sion][réseau]` pour la politique ICE). Ils sont émis en
/// `LS_WARNING` uniquement pour traverser les filtres par défaut de libwebrtc :
/// pour ce puits ce sont des jalons, donc de l'info, pas des avertissements.
fn sion_diagnostic(message: &str) -> bool {
    message.contains("[Sion][capture]")
        || message.contains("[Sion][réseau]")
        || message.contains("[Sion][audio]")
}

/// Fichiers dont un WARN reste utile (capture, portail, encodeurs).
fn capture_file(source: &str) -> bool {
    const FICHIERS: &[&str] = &[
        "desktop_capturer",
        "screencast_portal",
        "xdg_desktop_portal_utils",
        "shared_screencast_stream",
        "base_capturer_pipewire",
        "vaapi",
        "screen_capture",
    ];
    FICHIERS.iter().any(|fichier| source.contains(fichier))
}

/// Emplacement `fichier:ligne` du préfixe `(fichier:ligne):` des logs WebRTC.
fn source_location(message: &str) -> Option<&str> {
    let rest = message.trim_start().strip_prefix('(')?;
    let end = rest.find(')')?;
    let inside = &rest[..end];
    inside.rsplit_once(':')?;
    Some(inside)
}

/// Vrai si le message provient d'un fichier de capture/portail/encodeur, ou,
/// à défaut d'emplacement, cite un terme de capture.
fn capture_context(message: &str) -> bool {
    match source_location(message) {
        Some(source) => capture_file(source),
        None => capture_message(message),
    }
}

/// Classe un message WebRTC. `everything` correspond à `SION_WEBRTC_LOG=all`.
pub(crate) fn classify(message: &str, severity: LoggingSeverity, everything: bool) -> Relay {
    if everything {
        return match severity {
            LoggingSeverity::Error => Relay::Error,
            LoggingSeverity::Warning => Relay::Warn,
            LoggingSeverity::Info => Relay::Info,
            _ => Relay::Debug,
        };
    }
    if benign_message(message) {
        return Relay::Debug;
    }
    match severity {
        // Une ERROR n'est jamais écartée, mais peut être dédupliquée.
        LoggingSeverity::Error => Relay::Error,
        // Hors capture, un WARN n'apporte rien : debug (visible si activé).
        LoggingSeverity::Warning => {
            if sion_diagnostic(message) {
                // Jalons volontaires du capteur Sion, émis en WARNING pour
                // traverser le filtre libwebrtc : info, pas warn.
                Relay::Info
            } else if capture_context(message) {
                Relay::Warn
            } else {
                Relay::Debug
            }
        }
        // Les jalons du portail restent en info.
        LoggingSeverity::Info => {
            if portal_milestone(message) || capture_context(message) {
                Relay::Info
            } else {
                Relay::Drop
            }
        }
        _ => Relay::Drop,
    }
}

/// Faut-il réémettre maintenant une ERROR déjà vue `count` fois, la dernière
/// émission remontant à `since` ?
pub(crate) fn repeat_due(count: u64, since: Duration) -> bool {
    count <= 1 || since >= REPEAT_INTERVAL
}

/// Clé de déduplication : emplacement `fichier:ligne`, sinon début du message.
fn repeat_key(message: &str) -> String {
    source_location(message)
        .map(str::to_owned)
        .unwrap_or_else(|| message.chars().take(64).collect())
}

fn relay_error(message: &str) {
    let key = repeat_key(message);
    let now = Instant::now();
    let mut repeats = REPEATS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock_or_recover();
    if repeats.len() >= MAX_REPEAT_KEYS && !repeats.contains_key(&key) {
        repeats.clear();
    }
    let repeat = repeats.entry(key).or_insert(Repeat {
        count: 0,
        notified: now,
    });
    repeat.count += 1;
    if repeat_due(repeat.count, now.duration_since(repeat.notified)) {
        repeat.notified = now;
        if repeat.count == 1 {
            log::error!("[webrtc] {message}");
        } else {
            log::error!("[webrtc] {message} (répété {} fois)", repeat.count);
        }
    }
}

/// `SION_WEBRTC_LOG=all` : relu par le puits (fn pointer sans capture).
static EVERYTHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Vrai une fois le puits Sion installé : le pont `log` du vendor libwebrtc
/// émet alors la même ligne en double (voir `diagnostic::Logger`).
static INSTALLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Vrai si `install()` a déjà pris le relais des messages WebRTC.
pub fn installed() -> bool {
    INSTALLED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Installe le puits WebRTC du processus. Idempotent et volontairement fuité :
/// le C++ garde un pointeur vers le Rust logger pour toute la vie du processus.
pub fn install() {
    use std::sync::atomic::Ordering;
    use std::sync::Once;
    use webrtc_sys::webrtc::ffi::new_log_sink;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        INSTALLED.store(true, Ordering::Relaxed);
        EVERYTHING.store(
            std::env::var("SION_WEBRTC_LOG")
                .map(|value| value.trim().eq_ignore_ascii_case("all"))
                .unwrap_or(false),
            Ordering::Relaxed,
        );
        let sink = new_log_sink(move |message, severity| {
            let everything = EVERYTHING.load(Ordering::Relaxed);
            if portal_milestone(&message) {
                // Each share adds its milestones for the whole process life:
                // keep the first ones for the diagnostic, never an unbounded log.
                if let Ok(mut trace) = portal_messages().lock() {
                    if trace.len() < MAX_PORTAL_MESSAGES {
                        trace.push(message.clone());
                    }
                }
            }
            match classify(&message, severity, everything) {
                Relay::Drop => {}
                Relay::Debug => log::debug!("[webrtc] {message}"),
                Relay::Info => log::info!("[webrtc] {message}"),
                Relay::Warn => log::warn!("[webrtc] {message}"),
                Relay::Error => {
                    if everything {
                        log::error!("[webrtc] {message}");
                    } else {
                        relay_error(&message);
                    }
                }
            }
        });
        std::mem::forget(sink);
    });
}

/// Copie des jalons du portail observés depuis l'installation du puits.
#[cfg(debug_assertions)]
pub fn observed_portal_milestones() -> Vec<String> {
    portal_messages()
        .lock()
        .map(|trace| trace.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{
        capture_message, classify, portal_milestone, repeat_due, source_location, Relay,
    };
    use std::time::Duration;
    use webrtc_sys::webrtc::ffi::LoggingSeverity;

    #[test]
    fn les_jalons_du_portail_sans_mot_portail_sont_reconnus() {
        for message in [
            "Desktop session requested.\n",
            "Initializing the session.\n",
            "Requesting sources from the screen cast session.\n",
            "Received sources signal from session.\n",
            "Starting the portal session.\n",
            "Opening the PipeWire remote.\n",
        ] {
            assert!(portal_milestone(message), "{message}");
        }
        // Le filtre générique « capture » ne couvre que les messages qui
        // citent PipeWire/Wayland/portal ; les jalons ci-dessus n'en ont pas
        // besoin puisque `portal_milestone` les garde déjà.
        assert!(capture_message("Opening the PipeWire remote.\n"));
        assert!(capture_message(
            "DesktopCapturer::CreateRawScreenCapturer creates ...\n"
        ));
        assert!(!capture_message("Initializing the session.\n"));
    }

    #[test]
    fn les_messages_ordinaires_ne_sont_pas_des_jalons() {
        for message in [
            "Successfully connected to the ICE server.\n",
            "Sending STUN binding request.\n",
            "Attempting to get RTP receive parameters.\n",
        ] {
            assert!(!portal_milestone(message), "{message}");
            assert!(!capture_message(message), "{message}");
        }
    }

    #[test]
    fn une_error_hors_capture_reste_relayee_mais_les_benins_passent_en_debug() {
        let error = "(adm_helpers.cc:64): Unable to set recording device.\n";
        assert_eq!(classify(error, LoggingSeverity::Error, false), Relay::Error);
        // Bénins connus : Tauri les affiche sans conséquence.
        assert_eq!(
            classify(
                "(audio_device_pulse_linux.cc:1965): Can't query latency\n",
                LoggingSeverity::Error,
                false
            ),
            Relay::Debug
        );
        assert_eq!(
            classify(
                "(sdp_offer_answer.cc:5511): Warning: Inconsistent congestion control feedback types, ignoring all.\n",
                LoggingSeverity::Error,
                false
            ),
            Relay::Debug
        );
        assert_eq!(
            classify(
                "(peer_connection.cc:2797): Candidate has an unknown component: Cand[...] for mid 0\n",
                LoggingSeverity::Warning,
                false
            ),
            Relay::Debug
        );
    }

    #[test]
    fn un_warn_ne_reste_qu_pour_la_capture_le_portail_ou_l_encodeur() {
        assert_eq!(
            classify(
                "(desktop_capturer.cc:123): capture failed\n",
                LoggingSeverity::Warning,
                false
            ),
            Relay::Warn
        );
        assert_eq!(
            classify(
                "(xdg_desktop_portal_utils.cc:88): portal warning\n",
                LoggingSeverity::Warning,
                false
            ),
            Relay::Warn
        );
        assert_eq!(
            classify(
                "(vaapi_h264_encoder.cc:42): encode warning\n",
                LoggingSeverity::Warning,
                false
            ),
            Relay::Warn
        );
        // Hors capture : debug, pas warn.
        assert_eq!(
            classify(
                "(data_channel.cc:10): unrelated warning\n",
                LoggingSeverity::Warning,
                false
            ),
            Relay::Debug
        );
        // INFO : seuls les jalons portail et la capture restent visibles.
        assert_eq!(
            classify(
                "(screencast_portal.cc:10): Starting the portal session.\n",
                LoggingSeverity::Info,
                false
            ),
            Relay::Info
        );
        assert_eq!(
            classify(
                "(pulse_audio.cc:10): unrelated info\n",
                LoggingSeverity::Info,
                false
            ),
            Relay::Drop
        );
    }

    #[test]
    fn les_diagnostics_de_capture_sion_passent_en_info() {
        // Le capteur vendored émet ces lignes en LS_WARNING pour traverser le
        // filtre par défaut de libwebrtc : dans le journal GPUI ce sont des
        // jalons (premières images, mode du curseur), donc de l'info.
        for message in [
            "(desktop_capturer.cpp:188): [Sion][capture] image #1 1920x1080\n",
            "(desktop_capturer.cpp:193): [Sion][capture] image #5 1920x1080\n",
            "(desktop_capturer.cpp:140): [Sion][capture] prefer_cursor_embedded=1 requested=1\n",
        ] {
            assert_eq!(
                classify(message, LoggingSeverity::Warning, false),
                Relay::Info,
                "{message}"
            );
            // Si la même ligne arrive déjà en info, elle reste un jalon.
            assert_eq!(
                classify(message, LoggingSeverity::Info, false),
                Relay::Info,
                "{message}"
            );
        }
        // Un vrai avertissement du même fichier reste un warn : c'est le
        // préfixe qui décide, pas le fichier.
        assert_eq!(
            classify(
                "(desktop_capturer.cpp:200): frame pool exhausted\n",
                LoggingSeverity::Warning,
                false
            ),
            Relay::Warn
        );
        // La politique ICE vendored émet sa synthèse dans le même style.
        assert_eq!(
            classify(
                "(sion_network.cpp:250): [Sion][réseau] interface par défaut: enp2s0f1 ; secours: wlp3s0 ; ignorées (virtuelles): docker0\n",
                LoggingSeverity::Warning,
                false
            ),
            Relay::Info
        );
        // `SION_WEBRTC_LOG=all` garde la sévérité brute : l'abaissement ne
        // s'applique qu'au classement normal.
        assert_eq!(
            classify(
                "(desktop_capturer.cpp:188): [Sion][capture] image #1 1920x1080\n",
                LoggingSeverity::Warning,
                true
            ),
            Relay::Warn
        );
    }

    #[test]
    fn la_reconstruction_du_moteur_audio_reste_dans_le_journal() {
        // Émise en LS_WARNING par l'AdmProxy Sion : un jalon, gardé en info.
        assert_eq!(
            classify(
                "(adm_proxy.cpp:230): [Sion][audio] AdmProxy: platform ADM rebuilt\n",
                LoggingSeverity::Warning,
                false
            ),
            Relay::Info
        );
        // Son échec est une ERROR, relayée comme les autres.
        assert_eq!(
            classify(
                "(adm_proxy.cpp:217): [Sion][audio] AdmProxy: platform ADM rebuild failed, Init() error=-1\n",
                LoggingSeverity::Error,
                false
            ),
            Relay::Error
        );
    }

    #[test]
    fn sion_webrtc_log_all_reactive_tout() {
        for (message, severity, attendu) in [
            (
                "(data_channel.cc:1): warn\n",
                LoggingSeverity::Warning,
                Relay::Warn,
            ),
            (
                "(audio_device_pulse_linux.cc:1965): Can't query latency\n",
                LoggingSeverity::Error,
                Relay::Error,
            ),
            (
                "(pulse_audio.cc:10): info\n",
                LoggingSeverity::Info,
                Relay::Info,
            ),
        ] {
            assert_eq!(classify(message, severity, true), attendu, "{message}");
        }
    }

    #[test]
    fn l_emplacement_et_le_compteur_de_repetition_sont_lus() {
        assert_eq!(
            source_location("(adm_helpers.cc:64): Unable to set recording device."),
            Some("adm_helpers.cc:64")
        );
        assert_eq!(source_location("pas d'emplacement"), None);
        assert!(repeat_due(1, Duration::ZERO));
        assert!(!repeat_due(2, Duration::from_secs(1)));
        assert!(repeat_due(2, Duration::from_secs(60)));
        assert!(repeat_due(37, Duration::from_secs(61)));
    }
}
