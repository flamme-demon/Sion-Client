#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use gpui::*;
use gpui_component::Root;

// jemalloc sert les allocations Rust de ce binaire et rend leur mémoire à l'OS.
// Le code C/C++ (libwebrtc, FFmpeg, Mesa, `sion-video`) reste sur la glibc :
// voir `glibc_heap`.
#[cfg(target_os = "linux")]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

// Réglage de jemalloc lu à son démarrage. Par défaut, il prend 4 arènes par
// cœur (64 sur 16 threads) : chacune garde ses métadonnées et ses pages
// entamées. Mesuré sur le même aperçu : 29 → 23 Mo résidents, métadonnées
// 10 → 5 Mo, sans écart entre 1, 2 et 4 arènes. `_RJEM_MALLOC_CONF` passe
// après ce réglage et reste le moyen d'essayer autre chose. Chaque fil garde de
// côté les blocs qu'il vient de libérer : seulement jusqu'à 4 Ko au lieu de 32
// (28,6 → 25,1 Mo sur le même aperçu, sans écart de processeur).
#[cfg(target_os = "linux")]
#[unsafe(export_name = "_rjem_malloc_conf")]
static MALLOC_CONF: &[u8; 27] = b"narenas:4,lg_tcache_max:12\0";

mod admin;
mod assets;
mod audio_controls;
#[cfg(feature = "native-voice")]
mod audio_device;
mod backend;
mod backgrounds;
mod browser_presence;
mod browser_profiles;
mod cache;
#[cfg(feature = "native-voice")]
mod capture_egl;
#[cfg(all(test, target_os = "linux", target_env = "gnu"))]
mod cosmic_fallback;
mod call_witness;
#[cfg(feature = "native-voice")]
mod camera;
#[cfg(feature = "native-voice")]
mod camera_effects;
mod camera_effects_service;
#[cfg(feature = "native-voice")]
mod camera_import;
#[cfg(feature = "native-voice")]
mod camera_reception;
#[cfg(feature = "native-voice")]
mod camera_state;
mod config;
mod composer;
mod composer_backend;
mod chat_video;
mod clipboard_image;
#[cfg(feature = "native-voice")]
mod cues;
mod deep_links;
#[cfg(feature = "native-voice")]
#[path = "../../src-tauri/src/screenshare_options.rs"]
// Fichier partagé avec l'APK Android (inclus par `#[path]`), qui n'en prend
// que les réglages du micro et de la réception.
#[allow(dead_code)]
mod screenshare_options;
mod screen_state;
#[path = "../../src-tauri/src/link_preview_fetch.rs"]
// Fichier partagé avec Tauri : GPUI passe par
// `fetch_link_preview_allowing_private` (garde SSRF, `allow_private` réservé au
// mode aperçu debug) ; `validate_preview_url`, `fetch_link_preview` et
// `image_to_data_uri` sont les entrées Tauri (data URI pour la WebView COEP).
#[allow(dead_code)]
mod link_preview_fetch;
#[cfg(feature = "native-voice")]
mod vaapi_probe;
mod diagnostic;
#[cfg(target_os = "linux")]
mod diagnostic_linux;
mod emoji_image;
mod gifs;
#[cfg(all(target_os = "linux", target_env = "gnu"))]
mod glibc_heap;
#[cfg(target_os = "linux")]
mod gpu_memory;
#[cfg(target_os = "linux")]
mod huge_pages;
#[cfg(target_os = "linux")]
mod jemalloc_heap;
mod i18n;
mod image_cache;
mod image_crop;
mod imports;
#[cfg(feature = "local-inference")]
mod inference;
mod layout;
mod light_background;
mod links;
mod media;
#[cfg(feature = "native-voice")]
mod cursor_overlay;
#[cfg(feature = "native-voice")]
mod meme_overlay;
#[cfg(feature = "native-voice")]
mod memes;
mod model_storage;
mod notifications;
#[cfg(all(feature = "native-voice", target_os = "windows"))]
mod overlay_surface_win32;
mod qr;
#[cfg(all(target_os = "linux", feature = "native-voice"))]
mod portal_glib;
mod room_requests;
mod runtime;
mod settings_backend;
mod shortcuts;
mod sync_ext;
mod tauri_import;
#[cfg(feature = "native-voice")]
#[path = "../../src-tauri/src/speaking.rs"]
mod speaking;
#[cfg(feature = "native-voice")]
mod system_audio;
mod tools;
#[cfg(feature = "local-inference")]
mod transcription;
mod transcript_delete;
mod ui;
mod updater;
mod video_browser;
mod video_loader;
mod ytdlp;
#[cfg(test)]
mod no_external_ffmpeg;
#[cfg(all(debug_assertions, feature = "video-integration-probe"))]
#[path = "../../crates/sion-video/src/probe.rs"]
mod video_probe;
#[cfg(feature = "native-voice")]
mod video_budget;
#[cfg(feature = "native-voice")]
mod video_watchdog;
#[cfg(feature = "native-voice")]
mod video_stats;
#[cfg(feature = "native-voice")]
mod share_priority;
#[cfg(feature = "native-voice")]
mod voice;
#[cfg(feature = "native-voice")]
mod webrtc_log;

pub fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command =
        std::process::Command::new(tools::resolve(&program.as_ref().to_string_lossy()));
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

/// Métadonnées vidéo du module partagé `meme_overlay` (inclus par `#[path]`).
/// Le paramètre `_ffmpeg` garde la signature des appels Tauri ; GPUI lit par
/// `sion-video`. Le seul appelant GPUI est `meme_overlay::lire`, lui-même mort
/// dans GPUI et vivant dans Tauri : l'aide reste donc compilée pour la même
/// copie de source, et `allow(dead_code)` couvre cette seule fonction.
#[cfg(feature = "native-voice")]
#[allow(dead_code)]
fn probe_video(_ffmpeg: &str, path: &std::path::Path) -> Option<(u32, u32, f64)> {
    let info = media::info(path).ok()?;
    (info.width > 0 && info.height > 0).then_some((
        info.width,
        info.height,
        info.duration_ms as f64 / 1000.,
    ))
}

fn main() {
    #[cfg(target_os = "linux")]
    huge_pages::opt_out();
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    glibc_heap::limit_arenas();
    // Relancé par une mise à jour : attendre la fin de l'ancienne version et
    // effacer ses fichiers remplacés, avant tout autre thread.
    updater::finish_previous_update();
    #[cfg(target_os = "linux")]
    // Frame generation layers target games, not a desktop chat renderer. This
    // process-local switch is declared by LSFGVK's Vulkan layer manifest.
    // SAFETY: this is the first operation, before starting any application thread.
    unsafe {
        std::env::set_var("DISABLE_LSFGVK", "1");
    }
    // Hardware encode probe: run before any GPUI/audio/display initialization so
    // a driver abort only kills this child process. See vaapi_probe.rs.
    #[cfg(all(feature = "native-voice", target_os = "linux"))]
    if let Some(spec) = std::env::args().find_map(|argument| {
        argument
            .strip_prefix("--probe-vaapi-encode=")
            .map(str::to_owned)
    }) {
        std::process::exit(vaapi_probe::run_probe_child(&spec));
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    // Un puits unique pour tout le processus : les messages `[webrtc]` du
    // portail Wayland n'apparaissaient nulle part dans le journal GPUI, ce qui
    // rendait une capture muette indiagnosticable.
    #[cfg(feature = "native-voice")]
    webrtc_log::install();
    // Le client GPUI privilégie l'interface qui porte la route par défaut :
    // sous Linux libwebrtc ne sait pas typer les adaptateurs et peut choisir
    // un pont Docker, qui casse les envois quand il disparaît. Le client
    // Tauri n'active jamais cette politique.
    #[cfg(feature = "native-voice")]
    webrtc_sys::sion_network::ffi::set_prefer_default_route(true);
    #[cfg(not(debug_assertions))]
    if std::env::args().any(|a| a.starts_with("--check-video-")) {
        eprintln!("Les contrôles vidéo sont réservés aux compilations de développement.");
        std::process::exit(2);
    }
    #[cfg(debug_assertions)]
    if let Some(path) =
        std::env::args().find_map(|a| a.strip_prefix("--check-video-playback=").map(str::to_owned))
    {
        let plugin = std::env::args()
            .find_map(|a| a.strip_prefix("--check-video-plugin=").map(str::to_owned))
            .expect("--check-video-plugin requis");
        match video_loader::inspect(std::path::Path::new(&plugin), std::path::Path::new(&path)) {
            Ok(result) => println!("{result}"),
            Err(error) => {
                eprintln!("{error:#}");
                std::process::exit(2);
            }
        }
        return;
    }
    #[cfg(all(debug_assertions, feature = "video-integration-probe"))]
    if let Some(path) =
        std::env::args().find_map(|a| a.strip_prefix("--check-video-library=").map(str::to_owned))
    {
        let plugin = std::env::args()
            .find_map(|a| a.strip_prefix("--check-video-plugin=").map(str::to_owned));
        let result = if let Some(plugin) = plugin {
            video_loader::probe(std::path::Path::new(&plugin), std::path::Path::new(&path))
        } else {
            video_probe::run(std::path::Path::new(&path)).map(|mut value| {
                value["native_voice_linked"] = cfg!(feature = "native-voice").into();
                value["gpui"] = "0.2.2".into();
                value
            })
        };
        match result {
            Ok(report) => println!("{report}"),
            Err(error) => {
                eprintln!("{error:#}");
                std::process::exit(2);
            }
        }
        return;
    }
    #[cfg(all(debug_assertions, feature = "native-voice"))]
    if memes::check_preview() {
        return;
    }
    #[cfg(all(debug_assertions, feature = "native-voice", target_os = "linux"))]
    if std::env::args().any(|argument| argument == "--check-portal-screencast") {
        // `SION_PORTAL_PROBE_LOG=1` installe le journal GPUI complet pour
        // prouver que les lignes `[webrtc]` du portail arrivent bien dans le
        // fichier, comme dans l'application.
        if std::env::var_os("SION_PORTAL_PROBE_LOG").is_some() {
            let directory = std::env::temp_dir().join("sion-gpui-portal-probe");
            let _ = std::fs::create_dir_all(&directory);
            if let Ok(diagnostic) = diagnostic::Diagnostic::new(&directory) {
                let _ = std::sync::Arc::new(diagnostic).install();
            }
            println!("journal={}", directory.join("logs").join("sion-gpui.log").display());
        }
        let seconds = std::env::var("SION_PORTAL_PROBE_SECONDS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(5)
            .max(1);
        match voice::check_portal_screencast(std::time::Duration::from_secs(seconds)) {
            Ok(report) => {
                println!("{report}");
                let ok = report["demande_sources"].as_bool().unwrap_or(false);
                std::process::exit(if ok { 0 } else { 1 });
            }
            Err(error) => {
                eprintln!("{error:#}");
                std::process::exit(2);
            }
        }
    }
    #[cfg(all(debug_assertions, feature = "native-voice"))]
    if std::env::args().any(|argument| argument == "--check-audio-devices") {
        let preferences = config::Preferences::load(&config::directory().expect("dossier GPUI"));
        match voice::diagnose_audio(&preferences) {
            Ok(result) => println!("{result}"),
            Err(error) => {
                eprintln!("{error:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    #[cfg(all(debug_assertions, feature = "native-voice", target_os = "linux"))]
    if let Some(spec) = std::env::args().find_map(|argument| {
        argument
            .strip_prefix("--check-vaapi-encode=")
            .map(str::to_owned)
    }) {
        let Some((width, height)) = vaapi_probe::parse_probe_arg(&spec) else {
            eprintln!("taille de sonde VAAPI invalide: {spec}");
            std::process::exit(2);
        };
        let decision = vaapi_probe::decide_hardware_share(width, height);
        println!(
            "hardware={} notify={} reason={}",
            decision.hardware, decision.notify, decision.reason
        );
        std::process::exit(if decision.hardware { 0 } else { 1 });
    }
    let preview = std::env::args()
        .find_map(|argument| argument.strip_prefix("--preview=").map(str::to_owned));
    #[cfg(not(debug_assertions))]
    if preview.is_some() {
        eprintln!("Le mode aperçu est réservé aux compilations de développement.");
        std::process::exit(2);
    }
    let directory = if preview.is_some() {
        std::env::temp_dir().join(format!("sion-gpui-preview-{}", uuid::Uuid::new_v4()))
    } else {
        config::directory().expect("dossier des données GPUI")
    };
    std::fs::create_dir_all(&directory).expect("créer le dossier GPUI");
    let _profile_lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(directory.join("profile.lock"))
        .expect("verrou du profil GPUI");
    let link = deep_links::link_from_args(std::env::args());
    if _profile_lock.try_lock().is_err() {
        // Sion est déjà ouvert sur ce profil : il reçoit le lien (navigateur,
        // lanceur) ou revient simplement au premier plan.
        if !deep_links::forward(&directory, link.as_deref()) {
            eprintln!("Sion Client utilise déjà ce profil. Reviens à la fenêtre ouverte.");
        }
        return;
    }
    let mut preferences = config::Preferences::load(&directory);
    // Un profil imposé par SION_GPUI_DATA_DIR (essais, contrôles release du
    // harnais) ne prend jamais la session Tauri tout seul : la reprise reste
    // possible depuis Réglages › Avancé.
    if preview.is_none() && std::env::var_os("SION_GPUI_DATA_DIR").is_none() {
        // Premier lancement d'un profil GPUI vierge : reprend le profil Tauri
        // (réglages, fonds, session déplacée). Un marqueur empêche de rejouer
        // la reprise ; un échec ne touche jamais au profil Tauri.
        match tauri_import::premier_lancement(&directory) {
            Ok(Some(outcome)) => log::info!(
                "[Sion][reprise] profil Tauri repris : {} réglage(s), session déplacée={}",
                outcome.report.imported.len(),
                outcome.report.session_moved
            ),
            Ok(None) => {}
            Err(error) => log::warn!("[Sion][reprise] profil Tauri non repris : {error:#}"),
        }
        preferences = config::Preferences::load(&directory);
    }
    if preview.is_some() {
        preferences.global_shortcuts = false;
    }
    let (backend, receiver) =
        backend::Backend::new(directory, &preferences).expect("services de Sion");
    backend.diagnostic.install().expect("journaux locaux Sion");
    backend.start_shortcuts(&preferences);
    deep_links::listen(&backend.directory, &backend.runtime, backend.events.clone());
    // Un aperçu ou un harnais ne suit pas l'écran de la vraie session :
    // verrouiller l'écran pendant un contrôle ne doit pas figer ses fonds.
    if preview.is_none() && std::env::var_os("SION_GPUI_HEADLESS").is_none() {
        screen_state::listen(&backend.runtime, backend.events.clone());
    }
    // Un profil d'essai (aperçu, harnais, SION_GPUI_DATA_DIR) ne touche jamais
    // aux lanceurs du bureau de l'utilisateur.
    #[cfg(target_os = "linux")]
    if preview.is_none()
        && std::env::var_os("SION_GPUI_DATA_DIR").is_none()
        && std::env::var_os("SION_GPUI_HEADLESS").is_none()
    {
        if let Err(error) = deep_links::register_desktop_entry() {
            log::warn!("[Sion][liens] lanceur du bureau non écrit : {error:#}");
        }
    }
    if link.is_some() {
        // Lancé par un lien : l'interface le reçoit comme un relancement.
        let _ = backend.events.try_send(backend::Event::Activate { link });
    }
    let startup_failed = std::rc::Rc::new(std::cell::Cell::new(false));
    let window_failed = startup_failed.clone();
    // GPUI ne laisse que `SHUTDOWN_TIMEOUT` (200 ms) aux tâches de
    // `on_app_quit`, puis le processus se termine. Sous Windows, fermer la
    // salle LiveKit en prend déjà 164 : l'audio n'était pas libéré et la
    // présence Matrix restait dans l'appel, visible des autres jusqu'au
    // démarrage suivant. GPUI lance l'arrêt, `main` l'attend après la boucle.
    let exit_runtime = backend.runtime.clone();
    let pending_shutdown: std::rc::Rc<std::cell::Cell<Option<tokio::task::JoinHandle<()>>>> =
        Default::default();
    let quit_shutdown = pending_shutdown.clone();
    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            cx.text_system()
                .add_fonts(vec![
                    std::borrow::Cow::Borrowed(include_bytes!(
                        "../assets/fonts/roboto-regular.ttf"
                    )),
                    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/roboto-medium.ttf")),
                    std::borrow::Cow::Borrowed(include_bytes!(
                        "../assets/fonts/roboto-semibold.ttf"
                    )),
                    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/roboto-bold.ttf")),
                    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/roboto-italic.ttf")),
                    std::borrow::Cow::Borrowed(include_bytes!(
                        "../assets/fonts/outfit-regular.ttf"
                    )),
                    std::borrow::Cow::Borrowed(include_bytes!(
                        "../assets/fonts/outfit-semibold.ttf"
                    )),
                    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/outfit-bold.ttf")),
                    std::borrow::Cow::Borrowed(include_bytes!("../assets/fonts/sion-mono.ttf")),
                ])
                .expect("polices locales Sion");
            ui::initialize(cx);
            let shutdown = backend.clone();
            cx.on_app_quit(move |_| {
                quit_shutdown.set(Some(shutdown.shutdown()));
                async {}
            })
            .detach();
            let main_window = match cx.open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some(
                            if preview.is_some() {
                                "Sion Client — aperçu de développement"
                            } else {
                                "Sion Client"
                            }
                            .into(),
                        ),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(1440.), px(900.)),
                        cx,
                    ))),
                    app_id: Some("com.sion.gpui".into()),
                    window_min_size: Some(size(px(760.), px(560.))),
                    ..Default::default()
                },
                move |window, cx| {
                    let view = cx.new(|cx| {
                        #[allow(unused_mut)]
                        let mut view = ui::SionApp::new(backend, receiver, preferences, window, cx);
                        #[cfg(debug_assertions)]
                        if let Some(scenario) = preview {
                            view.preview(&scenario, window, cx);
                        }
                        view
                    });
                    cx.new(|cx| Root::new(view, window, cx))
                },
            ) {
                Ok(window) => window,
                Err(error) => {
                    log::error!("Impossible d’ouvrir la fenêtre Sion GPUI : {error:#}");
                    window_failed.set(true);
                    // La boucle de la plateforme n'a pas encore démarré ici.
                    cx.spawn(async move |cx| {
                        let _ = cx.update(|cx| cx.quit());
                    })
                    .detach();
                    return;
                }
            };
            let main_id = AnyWindowHandle::from(main_window).window_id();
            cx.on_window_closed(move |cx, _closed| {
                // X11 still borrows its client while delivering window close.
                // Leave that callback before asking the platform to quit.
                cx.spawn(async move |cx| {
                    let _ = cx.update(|cx| {
                        if !cx
                            .windows()
                            .iter()
                            .any(|window| window.window_id() == main_id)
                        {
                            cx.quit();
                        }
                    });
                })
                .detach();
            })
            .detach();
            cx.activate(true);
        });
    if let Some(shutdown) = pending_shutdown.take() {
        let started = std::time::Instant::now();
        if wait_for_shutdown(&exit_runtime, shutdown, SHUTDOWN_DEADLINE) {
            log::info!(
                "[Sion] fermeture terminée en {} ms",
                started.elapsed().as_millis()
            );
        } else {
            log::warn!(
                "[Sion] fermeture inachevée après {} s, sortie quand même",
                SHUTDOWN_DEADLINE.as_secs()
            );
        }
    }
    if startup_failed.get() {
        std::process::exit(1);
    }
}

/// Plafond de l'arrêt une fois la fenêtre fermée. Départ de l'appel et
/// fermeture de Matrix tiennent d'habitude en moins d'une seconde ; au-delà,
/// le serveur fait expirer la présence et le démarrage suivant la retire.
const SHUTDOWN_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

/// Attend la fin de `Backend::shutdown`, `deadline` au plus ; `false` si elle
/// tourne encore. La fenêtre a déjà disparu ; le verrou du profil reste tenu
/// jusqu'au bout, pour qu'une instance relancée n'ouvre pas la base pendant
/// sa fermeture. Le délai est créé dans le runtime : hors de lui, Tokio
/// panique faute de réacteur.
fn wait_for_shutdown(
    runtime: &runtime::Runtime,
    shutdown: tokio::task::JoinHandle<()>,
    deadline: std::time::Duration,
) -> bool {
    runtime.block_on(async move { tokio::time::timeout(deadline, shutdown).await.is_ok() })
}

#[cfg(test)]
mod shutdown_tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::Duration;

    fn runtime() -> super::runtime::Runtime {
        super::runtime::Runtime::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .unwrap(),
        )
    }

    /// `main` attend depuis son propre fil, hors du runtime, comme après la
    /// boucle GPUI.
    #[test]
    fn la_fermeture_est_attendue_jusqu_au_bout() {
        let runtime = runtime();
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        let shutdown = runtime.spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            flag.store(true, Ordering::Release);
        });
        assert!(super::wait_for_shutdown(&runtime, shutdown, Duration::from_secs(5)));
        assert!(done.load(Ordering::Acquire));
    }

    #[test]
    fn une_fermeture_bloquee_ne_retient_pas_la_sortie() {
        let runtime = runtime();
        let shutdown = runtime.spawn(std::future::pending::<()>());
        let started = std::time::Instant::now();
        assert!(!super::wait_for_shutdown(&runtime, shutdown, Duration::from_millis(100)));
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
