use gpui::*;
use gpui_component::Root;
mod admin;
mod assets;
mod audio_controls;
mod backend;
mod backgrounds;
mod cache;
#[cfg(feature = "native-voice")]
#[path = "../../src-tauri/src/camera_capture.rs"]
mod camera_capture;
#[cfg(feature = "native-voice")]
mod camera_effects;
mod config;
mod composer;
mod composer_backend;
mod chat_video;
#[cfg(feature = "native-voice")]
mod cues;
mod diagnostic;
#[cfg(target_os = "linux")]
#[path = "../../src-tauri/src/diagnostic_linux.rs"]
mod diagnostic_linux;
mod emoji_image;
mod gifs;
#[cfg(target_os = "linux")]
mod gpu_memory;
mod i18n;
mod image_cache;
mod imports;
#[cfg(feature = "local-inference")]
mod inference;
mod layout;
mod links;
mod media;
#[cfg(feature = "native-voice")]
#[path = "../../src-tauri/src/meme_overlay.rs"]
mod meme_overlay;
#[cfg(feature = "native-voice")]
mod memes;
mod model_storage;
mod notifications;
#[cfg(all(feature = "native-voice", target_os = "windows"))]
#[path = "../../src-tauri/src/overlay_surface_win32.rs"]
mod overlay_surface_win32;
mod qr;
mod room_requests;
mod runtime;
mod settings_backend;
mod shortcuts;
#[cfg(feature = "native-voice")]
#[path = "../../src-tauri/src/speaking.rs"]
mod speaking;
#[cfg(feature = "native-voice")]
#[path = "../../src-tauri/src/system_audio.rs"]
mod system_audio;
mod tools;
#[cfg(feature = "local-inference")]
mod transcription;
mod ui;
mod video_loader;
#[cfg(all(debug_assertions, feature = "video-integration-probe"))]
#[path = "../../crates/sion-video/src/probe.rs"]
mod video_probe;
#[cfg(feature = "native-voice")]
#[allow(dead_code)]
#[path = "../../src-tauri/src/video_timing.rs"]
mod video_timing;
#[cfg(feature = "native-voice")]
mod voice;
#[cfg(feature = "native-voice")]
mod voice_native {
    pub fn camera_failed(token: u64) {
        crate::voice::camera_failed(token);
    }
}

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

#[cfg(feature = "native-voice")]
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
    // Frame generation layers target games, not a desktop chat renderer. This
    // process-local switch is declared by LSFGVK's Vulkan layer manifest.
    // SAFETY: this is the first operation, before starting any application thread.
    unsafe {
        std::env::set_var("DISABLE_LSFGVK", "1");
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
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
    if _profile_lock.try_lock().is_err() {
        eprintln!("Sion GPUI utilise déjà ce profil. Reviens à la fenêtre ouverte.");
        return;
    }
    let mut preferences = config::Preferences::load(&directory);
    if preview.is_some() {
        preferences.global_shortcuts = false;
    }
    let (backend, receiver) =
        backend::Backend::new(directory, &preferences).expect("services de Sion");
    backend.diagnostic.install().expect("journaux locaux Sion");
    Application::new()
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
            let main_window = cx
                .open_window(
                    WindowOptions {
                        titlebar: Some(TitlebarOptions {
                            title: Some(
                                if preview.is_some() {
                                    "Sion GPUI — aperçu de développement"
                                } else {
                                    "Sion GPUI"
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
                            let mut view =
                                ui::SionApp::new(backend, receiver, preferences, window, cx);
                            #[cfg(debug_assertions)]
                            if let Some(scenario) = preview {
                                view.preview(&scenario, window, cx);
                            }
                            view
                        });
                        cx.new(|cx| Root::new(view, window, cx))
                    },
                )
                .expect("ouvrir la fenêtre Sion GPUI");
            let main_id = AnyWindowHandle::from(main_window).window_id();
            cx.on_window_closed(move |cx| {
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
            cx.on_app_quit(move |_| {
                let task = shutdown.shutdown();
                async move {
                    let _ = task.await;
                }
            })
            .detach();
        });
}
