//! libwebrtc logging for the screen share and the voice diagnostic.
//!
//! The xdg ScreenCast portal only speaks through WebRTC messages (`RTC_LOG`),
//! not in the GPUI log: without this sink, a capture that gets no picture
//! leaves no trace of the place where the sequence stops. The filter also keeps
//! the milestones of the portal, which do not all contain "portal".
//!
//! As this sink also relays the WARN/ERROR, it would show harmless messages.
//! The classification below lowers them to debug: only the ERROR (deduplicated)
//! and the WARN of the capture/portal/encoder files stay as warn, and the
//! portal milestones stay as info. The `[Sion][capture]` diagnostics of the
//! vendored capturer, sent as LS_WARNING to appear in all the logs, are
//! milestones: they go to info. `SION_WEBRTC_LOG=all` shows everything again.

use crate::sync_ext::LockExt;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use webrtc_sys::webrtc::ffi::LoggingSeverity;

/// Portal milestones kept for the diagnostic (`--check-portal-screencast`).
static PORTAL_MESSAGES: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
const MAX_PORTAL_MESSAGES: usize = 256;

fn portal_messages() -> &'static Mutex<Vec<String>> {
    PORTAL_MESSAGES.get_or_init(|| Mutex::new(Vec::new()))
}

/// Last output of each ERROR so as not to repeat the same file:line.
static REPEATS: OnceLock<Mutex<HashMap<String, Repeat>>> = OnceLock::new();

/// An identical ERROR is only shown again after this delay (with a counter).
const REPEAT_INTERVAL: Duration = Duration::from_secs(60);

/// Bounds the deduplication table; an overflow empties it.
const MAX_REPEAT_KEYS: usize = 256;

#[derive(Debug)]
struct Repeat {
    count: u64,
    notified: Instant,
}

/// Final level of a message after the classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Relay {
    Drop,
    Debug,
    Info,
    Warn,
    Error,
}

/// True for a message of the ScreenCast/PipeWire sequence, including those that
/// name neither "portal" nor "PipeWire" ("Desktop session requested").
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

/// Generic capture messages.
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

/// Known messages, without an action for the diagnostic: only visible in debug.
fn benign_message(message: &str) -> bool {
    const BENINS: &[&str] = &[
        // Latency poll on a received track already removed.
        "Can't query latency",
        "Attempting to get RTP receive parameters",
        // No TWCC feedback from an older peer.
        "Inconsistent congestion control feedback types",
        // TCP candidates seen on the same component as the UDP.
        "Candidate has an unknown component",
        "DataChannelObserver - adapter needed",
        // IPv6 STUN that the server ignores.
        "STUN server address is incompatible",
        "SDP munging:",
        // APM histograms missing from the build.
        "Will not log any `WebRTC.Audio.Apm.",
        // The ADM connects its transport again during the share.
        "Setting audio transport while media is active",
    ];
    BENINS.iter().any(|benin| message.contains(benin))
}

/// Deliberate diagnostics of Sion in the vendored code (`[Sion][capture]` for
/// the capturer, `[Sion][réseau]` for the ICE policy). They are sent as
/// `LS_WARNING` only to go through the default filters of libwebrtc: for this
/// sink they are milestones, so info, not warnings.
fn sion_diagnostic(message: &str) -> bool {
    message.contains("[Sion][capture]")
        || message.contains("[Sion][réseau]")
        || message.contains("[Sion][audio]")
}

/// Files whose WARN stays useful (capture, portal, encoders).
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

/// `file:line` place of the `(file:line):` prefix of the WebRTC logs.
fn source_location(message: &str) -> Option<&str> {
    let rest = message.trim_start().strip_prefix('(')?;
    let end = rest.find(')')?;
    let inside = &rest[..end];
    inside.rsplit_once(':')?;
    Some(inside)
}

/// True when the message comes from a capture/portal/encoder file or, without a
/// place, names a capture term.
fn capture_context(message: &str) -> bool {
    match source_location(message) {
        Some(source) => capture_file(source),
        None => capture_message(message),
    }
}

/// Classifies a WebRTC message. `everything` matches `SION_WEBRTC_LOG=all`.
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
        // An ERROR is never dropped, but may be deduplicated.
        LoggingSeverity::Error => Relay::Error,
        // Outside the capture, a WARN brings nothing: debug (visible when
        // enabled).
        LoggingSeverity::Warning => {
            if sion_diagnostic(message) {
                // Deliberate milestones of the Sion capturer, sent as WARNING
                // to go through the libwebrtc filter: info, not warn.
                Relay::Info
            } else if capture_context(message) {
                Relay::Warn
            } else {
                Relay::Debug
            }
        }
        // The portal milestones stay as info.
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

/// Should an ERROR already seen `count` times be output again now, the last
/// output being `since` old?
pub(crate) fn repeat_due(count: u64, since: Duration) -> bool {
    count <= 1 || since >= REPEAT_INTERVAL
}

/// Deduplication key: `file:line` place, otherwise start of the message.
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

/// `SION_WEBRTC_LOG=all`: read again by the sink (fn pointer without a
/// capture).
static EVERYTHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True once the Sion sink is installed: the `log` bridge of the libwebrtc
/// vendor then outputs the same line twice (see `diagnostic::Logger`).
static INSTALLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True when `install()` already took the WebRTC messages over.
pub fn installed() -> bool {
    INSTALLED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Installs the WebRTC sink of the process. Idempotent and leaked on purpose:
/// the C++ side keeps a pointer to the Rust logger for the whole life of the
/// process.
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
                if let Ok(mut trace) = portal_messages().lock()
                    && trace.len() < MAX_PORTAL_MESSAGES {
                        trace.push(message.clone());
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

/// Copy of the portal milestones observed since the sink was installed.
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
        // The generic "capture" filter only covers the messages that name
        // PipeWire/Wayland/portal; the milestones above do not need it since
        // `portal_milestone` already keeps them.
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
        // Known harmless messages.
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
        // Outside the capture: debug, not warn.
        assert_eq!(
            classify(
                "(data_channel.cc:10): unrelated warning\n",
                LoggingSeverity::Warning,
                false
            ),
            Relay::Debug
        );
        // INFO: only the portal milestones and the capture stay visible.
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
        // The vendored capturer sends these lines as LS_WARNING to go through
        // the default filter of libwebrtc: in the GPUI log they are milestones
        // (first pictures, cursor mode), so info.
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
            // When the same line already arrives as info, it stays a milestone.
            assert_eq!(
                classify(message, LoggingSeverity::Info, false),
                Relay::Info,
                "{message}"
            );
        }
        // A real warning of the same file stays a warn: the prefix decides, not
        // the file.
        assert_eq!(
            classify(
                "(desktop_capturer.cpp:200): frame pool exhausted\n",
                LoggingSeverity::Warning,
                false
            ),
            Relay::Warn
        );
        // The vendored ICE policy outputs its summary in the same style.
        assert_eq!(
            classify(
                "(sion_network.cpp:250): [Sion][réseau] interface par défaut: enp2s0f1 ; secours: wlp3s0 ; ignorées (virtuelles): docker0\n",
                LoggingSeverity::Warning,
                false
            ),
            Relay::Info
        );
        // `SION_WEBRTC_LOG=all` keeps the raw severity: the lowering only
        // applies to the normal classification.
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
        // Sent as LS_WARNING by the Sion AdmProxy: a milestone, kept as info.
        assert_eq!(
            classify(
                "(adm_proxy.cpp:230): [Sion][audio] AdmProxy: platform ADM rebuilt\n",
                LoggingSeverity::Warning,
                false
            ),
            Relay::Info
        );
        // Its failure is an ERROR, relayed like the others.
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
