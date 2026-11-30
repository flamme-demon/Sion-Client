//! Réglages purs du partage d'écran, partagés par le client Tauri et GPUI.
//!
//! Aucune dépendance Tauri ici : uniquement LiveKit (options de publication) et
//! `log`, pour que `sion-gpui` inclue ce fichier par `#[path]` sans copie
//! divergente. `voice_engine` le ré-exporte sous ses anciens noms publics.
use livekit::options::{
    AudioEncoding, TrackPublishOptions, VideoCodec, VideoEncoderBackend, VideoEncoding,
};
use livekit::track::TrackSource;

/// Options de publication du microphone, identiques pour Tauri et GPUI.
///
/// `dtx=false` et `red=false` reproduisent les `publishDefaults` du client JS
/// (`dtx: false`, `red: false`). Les laisser aux valeurs par défaut du SDK
/// Rust (`dtx=true`, `red=true`) fait annoncer à la piste micro un Opus
/// `usedtx=1` alors que la piste de son du partage annonce le même payload
/// type sans `usedtx` : WebRTC refuse le BUNDLE (« codec collision »,
/// INVALID_PARAMETER) et la négociation échoue. Sans `source:
/// Microphone`, les pairs JS affichent aussi le micro coupé alors que l'audio
/// circule.
pub fn mic_publish_options(max_bitrate: u64) -> TrackPublishOptions {
    TrackPublishOptions {
        source: TrackSource::Microphone,
        audio_encoding: Some(AudioEncoding { max_bitrate }),
        dtx: false,
        red: false,
        ..Default::default()
    }
}

/// Mark the local video track as Screenshare so peers classify it correctly.
/// Encoding settings below preserve screen content quality.
pub fn screenshare_publish_options(
    max_bitrate: u64,
    max_framerate: u32,
    codec: &str,
) -> TrackPublishOptions {
    // Tauri ne lance pas la sonde GPUI, mais respecte au moins le forcage
    // logiciel documenté `SION_SHARE_ENCODER=software`.
    let hardware = share_encoder_preference(std::env::var("SION_SHARE_ENCODER").ok().as_deref())
        != ShareEncoderPreference::Software;
    screenshare_publish_options_for(max_bitrate, max_framerate, codec, hardware)
}

/// Same as [`screenshare_publish_options`], with an explicit hardware/software
/// choice for H264 and AV1. The GPUI share path passes `false` when the VAAPI
/// probe refused the hardware encoder.
pub fn screenshare_publish_options_for(
    max_bitrate: u64,
    max_framerate: u32,
    codec: &str,
    hardware: bool,
) -> TrackPublishOptions {
    // Request generic hardware H264/AV1 encoding. webrtc-sys orders available
    // platform backends (NVENC, VAAPI or VideoToolbox) and falls back to software on failure.
    let (video_codec, video_encoder) = match codec {
        "h264" => (
            VideoCodec::H264,
            if hardware {
                VideoEncoderBackend::Hardware
            } else {
                VideoEncoderBackend::Software
            },
        ),
        "av1" => (
            VideoCodec::AV1,
            if hardware {
                VideoEncoderBackend::Hardware
            } else {
                VideoEncoderBackend::Software
            },
        ),
        "vp8" => (VideoCodec::VP8, VideoEncoderBackend::Auto),
        _ => (VideoCodec::VP9, VideoEncoderBackend::Auto),
    };
    // Log codec and available backends to distinguish a backend missing from
    // the binary from one rejected by the driver.
    let backends: Vec<_> = VideoEncoderBackend::list_available().into_iter().collect();
    log::info!(
        "[Sion][partage] codec={codec} backend demandé={video_encoder:?} disponibles={backends:?}"
    );

    TrackPublishOptions {
        source: TrackSource::Screenshare,
        // Disable simulcast for screen sharing. Splitting bitrate among resolutions
        // makes small text unreadable even in the high layer. One layer receives
        // the full budget; WebRTC congestion control still adapts bitrate to the network.
        simulcast: false,
        video_encoding: Some(VideoEncoding {
            max_bitrate,
            max_framerate: max_framerate as f64,
        }),
        video_codec,
        video_encoder,
        ..Default::default()
    }
}

/// `SION_SHARE_ENCODER=software|hardware` override, for support and testing.
/// Tauri ne l'appelle pas encore directement : le port GPUI l'utilise et Tauri
/// pourra lui passer le même verdict de sonde.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareEncoderPreference {
    Auto,
    Software,
    Hardware,
}

/// Reads the `SION_SHARE_ENCODER` value. Unknown or empty values mean `auto`.
#[allow(dead_code)]
pub fn share_encoder_preference(raw: Option<&str>) -> ShareEncoderPreference {
    match raw.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "software" => ShareEncoderPreference::Software,
        "hardware" => ShareEncoderPreference::Hardware,
        _ => ShareEncoderPreference::Auto,
    }
}

/// Result of the out-of-process VAAPI encode probe. `NotRun` keeps the previous
/// behaviour (attempt hardware) when the probe cannot be launched.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderProbe {
    Ok,
    Refused,
    NotRun,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShareEncoderDecision {
    pub hardware: bool,
    /// Show a non-blocking localized notice that the software encoder is used.
    pub notify: bool,
    pub reason: &'static str,
}

/// Pure decision used by the share path; tested without a GPU.
#[allow(dead_code)]
pub fn decide_share_encoder(
    preference: ShareEncoderPreference,
    probe: EncoderProbe,
) -> ShareEncoderDecision {
    match preference {
        ShareEncoderPreference::Software => ShareEncoderDecision {
            hardware: false,
            notify: false,
            reason: "SION_SHARE_ENCODER=software",
        },
        // Explicit hardware keeps the old behaviour: skip the probe, the user
        // asked for it and the encode failure will surface through WebRTC.
        ShareEncoderPreference::Hardware => ShareEncoderDecision {
            hardware: true,
            notify: false,
            reason: "SION_SHARE_ENCODER=hardware (sonde ignorée)",
        },
        ShareEncoderPreference::Auto => match probe {
            EncoderProbe::Ok => ShareEncoderDecision {
                hardware: true,
                notify: false,
                reason: "sonde VAAPI réussie",
            },
            EncoderProbe::Refused => ShareEncoderDecision {
                hardware: false,
                notify: true,
                reason: "sonde VAAPI en échec",
            },
            EncoderProbe::NotRun => ShareEncoderDecision {
                hardware: true,
                notify: false,
                reason: "sonde VAAPI non exécutée",
            },
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenShareConfig {
    pub max_width: u32,
    pub max_height: u32,
    pub framerate: u32,
    pub max_bitrate: u64,
}

/// Map menu choices to capture and encoding limits matching LiveKit JS presets.
/// Interpolate the two 5 fps combinations missing from the JS SDK.
pub fn screenshare_config(resolution: &str, framerate: u32) -> Result<ScreenShareConfig, String> {
    let (max_width, max_height) = match resolution {
        "720p" => (1280, 720),
        "1080p" => (1920, 1080),
        "1440p" => (2560, 1440),
        _ => return Err(format!("résolution de partage invalide: {resolution}")),
    };
    // Keep a roughly constant per-frame budget near 0.1 bit/pixel for screen content.
    // Low fixed caps permanently degrade text; WebRTC congestion control already
    // reduces bitrate when the network cannot sustain a higher ceiling.
    let max_bitrate = match (resolution, framerate) {
        ("720p", 5) => 1_500_000,
        ("720p", 15) => 3_000_000,
        ("720p", 30) => 5_000_000,
        ("720p", 60) => 8_000_000,
        ("1080p", 5) => 3_000_000,
        ("1080p", 15) => 6_000_000,
        ("1080p", 30) => 10_000_000,
        ("1080p", 60) => 16_000_000,
        ("1440p", 5) => 5_000_000,
        ("1440p", 15) => 10_000_000,
        ("1440p", 30) => 16_000_000,
        ("1440p", 60) => 25_000_000,
        (_, _) => return Err(format!("cadence de partage invalide: {framerate}")),
    };
    Ok(ScreenShareConfig {
        max_width,
        max_height,
        framerate,
        max_bitrate,
    })
}

/// Reduce a captured frame inside the configured bounds, preserving the source
/// aspect ratio and forcing the even dimensions I420 requires. Never upscales.
pub fn fit_screenshare_dimensions(width: u32, height: u32, config: ScreenShareConfig) -> (u32, u32) {
    if width <= config.max_width && height <= config.max_height {
        return (width & !1, height & !1);
    }
    let by_width = config.max_width as f64 / width as f64;
    let by_height = config.max_height as f64 / height as f64;
    let scale = by_width.min(by_height);
    let fitted_width = ((width as f64 * scale).floor() as u32 & !1).max(2);
    let fitted_height = ((height as f64 * scale).floor() as u32 & !1).max(2);
    (fitted_width, fitted_height)
}

/// Résout le réglage de codec (`screenShareCodec`) en codec publié.
///
/// Tauri résout « auto » dans le front (`resolveShareVideoCodec`,
/// `useMediaCapsStore.ts`) en interrogeant les capacités média échangées : le
/// meilleur codec décodable par tout le monde, h264/vp8 pour un pair muet,
/// repli `FALLBACK_SHARE_CODEC = "h264"`. Le port GPUI n'échange pas encore ces
/// capacités : `av1_confirmed` reste faux, donc « auto » et un AV1 non confirmé
/// donnent h264 matériel — le même repli que Tauri face à un pair inconnu, et
/// le défaut Rust de `voice_native_set_screensharing`.
/// (Le port GPUI l'utilise ; Tauri résout « auto » dans son front TypeScript.)
#[allow(dead_code)]
pub fn resolve_share_codec(pref: &str, av1_confirmed: bool) -> &'static str {
    match pref {
        "h264" => "h264",
        "vp9" => "vp9",
        "vp8" => "vp8",
        "av1" if av1_confirmed => "av1",
        _ => "h264",
    }
}

/// Options de publication de la caméra, identiques à Tauri
/// (`voice_engine.rs` `publish_camera`, aussi dans `v2.0.2`) : VP8 à
/// 1,5 Mbit/s, 30 im/s, simulcast actif. Le SDK Rust ne fixe ni débit ni
/// cadence par défaut (`video_encoding: None`) : sans ce bloc, la caméra est
/// publiée sans plafond. Différent du partage, où le simulcast est coupé.
pub fn camera_publish_options() -> TrackPublishOptions {
    TrackPublishOptions {
        source: TrackSource::Camera,
        video_codec: VideoCodec::VP8,
        video_encoding: Some(VideoEncoding {
            max_bitrate: 1_500_000,
            max_framerate: 30.0,
        }),
        simulcast: true,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        EncoderProbe, ShareEncoderPreference, camera_publish_options, decide_share_encoder,
        fit_screenshare_dimensions, mic_publish_options, resolve_share_codec, screenshare_config,
        screenshare_publish_options, screenshare_publish_options_for, share_encoder_preference,
    };
    use livekit::options::{VideoCodec, VideoEncoderBackend};
    use livekit::track::TrackSource;

    #[test]
    fn camera_publish_options_reprennent_tauri() {
        // Tauri (`voice_engine.rs` `publish_camera`) : VP8 explicite,
        // 1 500 000 bit/s, 30 im/s, simulcast actif. Le SDK laissé aux défauts
        // publie sans plafond de débit ni de cadence.
        let options = camera_publish_options();
        assert_eq!(options.source, TrackSource::Camera);
        assert_eq!(options.video_codec, VideoCodec::VP8);
        let encoding = options.video_encoding.expect("plafond transmis");
        assert_eq!(encoding.max_bitrate, 1_500_000);
        assert_eq!(encoding.max_framerate, 30.0);
        assert!(options.simulcast);
    }

    #[test]
    fn mic_publish_options_desactive_dtx_et_red() {
        // Le micro GPUI utilisait les défauts du SDK (dtx/red actifs) alors que
        // le son du partage publie dtx=false : même payload type 111, fmtp
        // Opus différent, donc collision de codecs dans le BUNDLE.
        let options = mic_publish_options(48_000);
        assert_eq!(options.source, TrackSource::Microphone);
        assert_eq!(options.audio_encoding.unwrap().max_bitrate, 48_000);
        assert!(!options.dtx);
        assert!(!options.red);
    }

    #[test]
    fn screenshare_publish_options_marque_la_source() {
        // Without Screenshare source, peers classify the track as a camera.
        let options = screenshare_publish_options(6_000_000, 15, "vp8");
        assert_eq!(options.source, TrackSource::Screenshare);
        // Une seule couche : le simulcast rend le petit texte illisible.
        assert!(!options.simulcast);
        let encoding = options.video_encoding.expect("encodage explicite");
        assert_eq!(encoding.max_bitrate, 6_000_000);
        assert_eq!(encoding.max_framerate, 15.0);
        assert_eq!(options.video_codec, VideoCodec::VP8);
        // Unknown codec names use the VP9 default.
        assert_eq!(
            screenshare_publish_options(1, 1, "autre").video_codec,
            VideoCodec::VP9
        );
        // H264 prefers hardware encoding.
        let h264 = screenshare_publish_options(1, 1, "h264");
        assert_eq!(h264.video_codec, VideoCodec::H264);
        assert_eq!(h264.video_encoder, VideoEncoderBackend::Hardware);
        // AV1 also requests hardware encoding; it improves efficiency
        // when the participants can decode it with hardware.
        let av1 = screenshare_publish_options(1, 1, "av1");
        assert_eq!(av1.video_codec, VideoCodec::AV1);
        assert_eq!(av1.video_encoder, VideoEncoderBackend::Hardware);
        // VP9 stays on the automatic (software-first) backend.
        let vp9 = screenshare_publish_options(1, 1, "vp9");
        assert_eq!(vp9.video_codec, VideoCodec::VP9);
        assert_eq!(vp9.video_encoder, VideoEncoderBackend::Auto);
    }

    #[test]
    fn screenshare_config_respecte_menu_et_ratio() {
        let hd = screenshare_config("1080p", 30).unwrap();
        assert_eq!(hd.max_width, 1920);
        assert_eq!(hd.max_height, 1080);
        // Keep a roughly constant per-frame bitrate budget across frame rates.
        assert_eq!(hd.max_bitrate, 10_000_000);
        assert_eq!(fit_screenshare_dimensions(2560, 1072, hd), (1920, 804));

        let qhd = screenshare_config("1440p", 60).unwrap();
        assert_eq!(fit_screenshare_dimensions(2560, 1440, qhd), (2560, 1440));
        assert_eq!(qhd.max_bitrate, 25_000_000);
        assert!(screenshare_config("4k", 30).is_err());
        assert!(screenshare_config("1080p", 24).is_err());
    }

    #[test]
    fn fit_screenshare_dimensions_arrondit_au_pair_sans_agrandir() {
        let config = screenshare_config("720p", 30).unwrap();
        // Une source plus petite est conservée, arrondie à la paire inférieure.
        assert_eq!(fit_screenshare_dimensions(1279, 719, config), (1278, 718));
        // Une source 4:3 qui tient dans le plafond garde sa forme.
        assert_eq!(fit_screenshare_dimensions(960, 720, config), (960, 720));
        // Une 4:3 trop haute est réduite par la hauteur, dimensions paires.
        assert_eq!(fit_screenshare_dimensions(1600, 1200, config), (960, 720));
    }

    #[test]
    fn resolve_share_codec_replie_comme_tauri_sans_capacites() {
        // Tauri : « auto » sans capacités connues -> FALLBACK_SHARE_CODEC.
        assert_eq!(resolve_share_codec("auto", false), "h264");
        // AV1 n'est jamais forcé sans confirmation de décodage chez tous.
        assert_eq!(resolve_share_codec("av1", false), "h264");
        assert_eq!(resolve_share_codec("av1", true), "av1");
        // Les choix explicites sûrs passent tels quels.
        assert_eq!(resolve_share_codec("h264", false), "h264");
        assert_eq!(resolve_share_codec("vp9", false), "vp9");
        assert_eq!(resolve_share_codec("vp8", false), "vp8");
        // Une valeur inconnue retombe sur le codec de repli.
        assert_eq!(resolve_share_codec("h265", false), "h264");
    }

    #[test]
    fn share_encoder_preference_lit_la_variable_et_replie_sur_auto() {
        assert_eq!(share_encoder_preference(None), ShareEncoderPreference::Auto);
        assert_eq!(
            share_encoder_preference(Some(" SOFTWARE ")),
            ShareEncoderPreference::Software
        );
        assert_eq!(
            share_encoder_preference(Some("hardware")),
            ShareEncoderPreference::Hardware
        );
        assert_eq!(
            share_encoder_preference(Some("inconnu")),
            ShareEncoderPreference::Auto
        );
    }

    #[test]
    fn decide_share_encoder_respecte_forcage_et_sonde() {
        // La variable d'environnement est un forcage lisible, prioritaire sur
        // la sonde.
        let software = decide_share_encoder(ShareEncoderPreference::Software, EncoderProbe::Ok);
        assert!(!software.hardware);
        assert!(!software.notify);
        let hardware =
            decide_share_encoder(ShareEncoderPreference::Hardware, EncoderProbe::Refused);
        assert!(hardware.hardware);
        assert!(!hardware.notify);
        // En auto, la sonde décide ; un refus replie sur le logiciel et
        // prévient l'utilisateur une seule fois.
        let ok = decide_share_encoder(ShareEncoderPreference::Auto, EncoderProbe::Ok);
        assert!(ok.hardware);
        assert!(!ok.notify);
        let refused = decide_share_encoder(ShareEncoderPreference::Auto, EncoderProbe::Refused);
        assert!(!refused.hardware);
        assert!(refused.notify);
        // Sonde impossible à lancer : on conserve le comportement d'avant.
        let not_run = decide_share_encoder(ShareEncoderPreference::Auto, EncoderProbe::NotRun);
        assert!(not_run.hardware);
        assert!(!not_run.notify);
    }

    #[test]
    fn screenshare_publish_options_for_choisit_le_backend_logiciel() {
        let force = screenshare_publish_options_for(6_000_000, 30, "h264", false);
        assert_eq!(force.video_codec, VideoCodec::H264);
        assert_eq!(force.video_encoder, VideoEncoderBackend::Software);
        let defaut = screenshare_publish_options(6_000_000, 30, "h264");
        assert_eq!(defaut.video_encoder, VideoEncoderBackend::Hardware);
    }
}
