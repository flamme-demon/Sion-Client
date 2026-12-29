#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use gpui::*;
use gpui_component::Root;

// jemalloc serves the Rust allocations of this binary and gives their memory
// back to the system. The C/C++ code (libwebrtc, FFmpeg, Mesa, `sion-video`)
// stays on the glibc: see `glibc_heap`.
#[cfg(target_os = "linux")]
#[global_allocator]
static GLOBAL: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

// jemalloc setting read when it starts. By default, it takes 4 arenas per core
// (64 on 16 threads): each one keeps its metadata and its started pages.
// Measured on the same preview: 29 → 23 MB resident, metadata 10 → 5 MB,
// without a difference between 1, 2 and 4 arenas. `_RJEM_MALLOC_CONF` comes
// after this setting and stays the way to try something else. Each thread keeps
// aside the blocks it has just freed: only up to 4 kB instead of 32 (28.6 →
// 25.1 MB on the same preview, without a difference in processor).
#[cfg(target_os = "linux")]
#[unsafe(export_name = "_rjem_malloc_conf")]
static MALLOC_CONF: &[u8; 27] = b"narenas:4,lg_tcache_max:12\0";

mod admin;
mod assets;
mod audio_controls;
mod audio_device;
mod backend;
mod backgrounds;
mod browser_presence;
mod browser_profiles;
mod cache;
mod capture_egl;
#[cfg(all(test, target_os = "linux", target_env = "gnu"))]
mod cosmic_fallback;
mod call_witness;
mod camera;
mod camera_effects;
mod camera_effects_service;
mod camera_import;
mod camera_reception;
mod camera_state;
mod config;
mod composer;
mod composer_backend;
mod chat_video;
mod clipboard_image;
mod cues;
mod deep_links;
#[path = "../../src-tauri/src/publish_options.rs"]
mod publish_options;
mod screenshare_options;
mod screen_state;
#[path = "../../src-tauri/src/link_preview_fetch.rs"]
mod link_preview_fetch;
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
mod inference;
mod layout;
mod light_background;
mod links;
mod media;
mod cursor_overlay;
mod meme_overlay;
mod memes;
mod model_storage;
mod notifications;
#[cfg(target_os = "windows")]
mod overlay_surface_win32;
mod qr;
#[cfg(target_os = "linux")]
mod portal_glib;
mod room_requests;
mod runtime;
mod settings_backend;
mod shortcuts;
mod sync_ext;
#[cfg(any(test, debug_assertions))]
mod test_support;
mod tauri_import;
#[path = "../../src-tauri/src/speaking.rs"]
mod speaking;
mod system_audio;
mod tools;
mod transcription;
mod transcript_delete;
mod ui;
mod updater;
mod upright;
mod video_browser;
mod video_loader;
mod ytdlp;
#[cfg(test)]
mod no_external_ffmpeg;
mod video_budget;
mod video_watchdog;
mod video_stats;
mod share_priority;
mod voice;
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

fn main() {
    #[cfg(target_os = "linux")]
    huge_pages::opt_out();
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    glibc_heap::limit_arenas();
    // Started again by an update: wait for the end of the old version and erase
    // its replaced files, before any other thread.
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
    #[cfg(target_os = "linux")]
    if let Some(spec) = std::env::args().find_map(|argument| {
        argument
            .strip_prefix("--probe-vaapi-encode=")
            .map(str::to_owned)
    }) {
        std::process::exit(vaapi_probe::run_probe_child(&spec));
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    // A single sink for the whole process: without it the `[webrtc]` messages
    // of the Wayland portal appear nowhere in the GPUI log, and a silent
    // capture cannot be diagnosed.
    webrtc_log::install();
    // The GPUI client prefers the interface that carries the default route: on
    // Linux libwebrtc cannot tell the types of the adapters and may choose a
    // Docker bridge, which breaks the sendings when it disappears.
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
    #[cfg(debug_assertions)]
    if memes::check_preview() {
        return;
    }
    #[cfg(all(debug_assertions, target_os = "linux"))]
    if std::env::args().any(|argument| argument == "--check-portal-screencast") {
        // `SION_PORTAL_PROBE_LOG=1` installs the complete GPUI log to prove
        // that the `[webrtc]` lines of the portal reach the file, as in the
        // application.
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
    #[cfg(debug_assertions)]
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
    #[cfg(all(debug_assertions, target_os = "linux"))]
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
        // Sion is already open on this profile: it receives the link (browser,
        // launcher) or simply comes back to the front.
        if !deep_links::forward(&directory, link.as_deref()) {
            eprintln!("Sion Client utilise déjà ce profil. Reviens à la fenêtre ouverte.");
        }
        return;
    }
    let mut preferences = config::Preferences::load(&directory);
    // A profile imposed by SION_GPUI_DATA_DIR (tests, release checks of the
    // harness) never takes the Tauri session by itself: the import stays
    // possible from the settings.
    if preview.is_none() && std::env::var_os("SION_GPUI_DATA_DIR").is_none() {
        // First start of a new GPUI profile: takes over the Tauri profile
        // (settings, backgrounds, moved session). A marker prevents doing it
        // twice; a failure never touches the Tauri profile.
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
    // A preview or a harness does not follow the screen of the real session:
    // locking the screen during a check must not freeze its backgrounds.
    if preview.is_none() && std::env::var_os("SION_GPUI_HEADLESS").is_none() {
        screen_state::listen(&backend.runtime, backend.events.clone());
    }
    // A test profile (preview, harness, SION_GPUI_DATA_DIR) never touches the
    // desktop launchers of the user.
    #[cfg(target_os = "linux")]
    if preview.is_none()
        && std::env::var_os("SION_GPUI_DATA_DIR").is_none()
        && std::env::var_os("SION_GPUI_HEADLESS").is_none()
        && let Err(error) = deep_links::register_desktop_entry() {
            log::warn!("[Sion][liens] lanceur du bureau non écrit : {error:#}");
        }
    if link.is_some() {
        // Started by a link: the interface receives it like a restart.
        let _ = backend.events.try_send(backend::Event::Activate { link });
    }
    let startup_failed = std::rc::Rc::new(std::cell::Cell::new(false));
    let window_failed = startup_failed.clone();
    // GPUI only leaves `SHUTDOWN_TIMEOUT` (200 ms) to the `on_app_quit` tasks,
    // then the process ends. On Windows, closing the LiveKit room already takes
    // 164: the audio would not be released and the Matrix presence would stay
    // in the call, visible to the others until the next start. GPUI starts the
    // shutdown, `main` waits for it after the loop.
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
                    // The platform loop has not started yet here.
                    cx.spawn(async move |cx| {
                        cx.update(|cx| cx.quit());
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
                    cx.update(|cx| {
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

/// Limit of the shutdown once the window is closed. Leaving the call and
/// closing Matrix usually take less than a second; beyond this, the server lets
/// the presence expire and the next start removes it.
const SHUTDOWN_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

/// Waits for the end of `Backend::shutdown`, `deadline` at most; `false` when
/// it is still running. The window has already gone; the profile lock is held
/// to the end, so that a restarted instance does not open the database while it
/// is closing. The delay is created in the runtime: outside it, Tokio panics
/// for lack of a reactor.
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

    /// `main` waits from its own thread, outside the runtime, as after the GPUI
    /// loop.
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
