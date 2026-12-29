//! Screen that nobody can be looking at, to stop what only serves the eye: the
//! animated background.
//!
//! GPUI already tells whether the window is presented (`Window::is_visible`):
//! on Wayland, it no longer is once minimised or on another virtual desktop
//! (`suspended` state of xdg-shell); on X11, once removed from the screen; on
//! Windows, only when minimised. This module fills in the rest:
//!
//! - locked or powered-off screen, which the compositor does not turn into a
//!   hidden window: [`listen`] sends [`Event::ScreenAway`];
//! - on Windows, window on another virtual desktop: Windows hides it
//!   ("cloaked") without removing its `WS_VISIBLE`, so GPUI believes it is
//!   presented. [`window_cloaked`] asks the window manager.
//!
//! Linux: `org.freedesktop.ScreenSaver` (KDE, Xfce, Cinnamon…), otherwise
//! `org.gnome.ScreenSaver`, `ActiveChanged` signal. A missing service is never
//! started: its name must have an owner on the bus. A screen turned off without
//! a lock is announced on no bus (KDE 6.8: neither PowerDevil nor KWin); the
//! default setting of KDE locks before turning off.
//!
//! Windows: a hidden window on its own thread receives the session lock
//! (`WM_WTSSESSION_CHANGE`) and the state of the screen
//! (`GUID_CONSOLE_DISPLAY_STATE`); no polling.
use crate::backend::Event;

/// Starts following the screen. Sends [`Event::ScreenAway`] at each change, and
/// a first time when the screen is already locked at startup (Linux).
pub fn listen(runtime: &tokio::runtime::Runtime, events: async_channel::Sender<Event>) {
    #[cfg(target_os = "linux")]
    runtime.spawn(async move {
        if let Err(error) = linux::watch(events).await {
            log::info!("[Sion][écran] verrouillage non suivi : {error:#}");
        }
    });
    #[cfg(windows)]
    {
        let _ = runtime;
        windows_state::start(events);
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = (runtime, events);
}

/// Window hidden by Windows because it is on another virtual desktop
/// (`DWMWA_CLOAKED`). Always `false` elsewhere: Wayland and X11 go through the
/// visibility of GPUI.
#[cfg(windows)]
pub fn window_cloaked(window: &impl raw_window_handle::HasWindowHandle) -> bool {
    use raw_window_handle::RawWindowHandle;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    let Ok(handle) = window.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return false;
    };
    let mut cloaked = 0u32;
    // SAFETY: the window lives as long as `window` is borrowed, and the buffer
    // has the announced size.
    unsafe {
        DwmGetWindowAttribute(
            HWND(handle.hwnd.get() as *mut core::ffi::c_void),
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
        && cloaked != 0
}

#[cfg(not(windows))]
pub fn window_cloaked<W>(_window: &W) -> bool {
    false
}

#[cfg(windows)]
mod windows_state {
    use super::Event;
    use std::sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    };
    use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
    use windows::Win32::System::RemoteDesktop::{
        NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DispatchMessageW,
        GetMessageW, MSG, PBT_POWERSETTINGCHANGE, RegisterClassExW, TranslateMessage,
        WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
        WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
    };
    use windows::core::{GUID, w};

    /// `GUID_CONSOLE_DISPLAY_STATE`: 0 off, 1 on, 2 dimmed. Copied here so as
    /// not to pull in the whole `Win32_System_SystemServices` feature.
    const DISPLAY_STATE: GUID = GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);

    struct Shared {
        events: async_channel::Sender<Event>,
        locked: AtomicBool,
        display_off: AtomicBool,
        away: AtomicBool,
    }

    static SHARED: OnceLock<Shared> = OnceLock::new();

    pub fn start(events: async_channel::Sender<Event>) {
        let shared = Shared {
            events,
            locked: AtomicBool::new(false),
            display_off: AtomicBool::new(false),
            away: AtomicBool::new(false),
        };
        if SHARED.set(shared).is_err() {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("sion-screen-state".into())
            .spawn(|| {
                if let Err(error) = run() {
                    log::info!("[Sion][écran] verrouillage et extinction non suivis : {error}");
                }
            });
        if let Err(error) = spawned {
            log::info!("[Sion][écran] fil de suivi non lancé : {error}");
        }
    }

    fn run() -> windows::core::Result<()> {
        // SAFETY: Win32 calls without a pointer borrowed beyond their duration.
        unsafe {
            let module = GetModuleHandleW(None)?;
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(procedure),
                hInstance: HINSTANCE(module.0),
                lpszClassName: w!("SION_SCREEN_STATE"),
                ..Default::default()
            };
            if RegisterClassExW(&class) == 0 {
                return Err(windows::core::Error::from_thread());
            }
            // Top-level window never shown, rather than a "message only"
            // window, which does not receive the broadcasts.
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("SION_SCREEN_STATE"),
                w!("Sion screen state"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(HINSTANCE(module.0)),
                None,
            )?;
            WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION)?;
            // The current state of the screen arrives right after the
            // subscription.
            RegisterPowerSettingNotification(
                HANDLE(hwnd.0),
                &DISPLAY_STATE,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )?;
            log::info!("[Sion][écran] verrouillage et extinction suivis");
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        Ok(())
    }

    unsafe extern "system" fn procedure(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if let Some(shared) = SHARED.get() {
            match message {
                WM_WTSSESSION_CHANGE => match wparam.0 as u32 {
                    WTS_SESSION_LOCK => publish(shared, &shared.locked, true),
                    WTS_SESSION_UNLOCK => publish(shared, &shared.locked, false),
                    _ => {}
                },
                WM_POWERBROADCAST if wparam.0 as u32 == PBT_POWERSETTINGCHANGE => {
                    // SAFETY: Windows passes a POWERBROADCAST_SETTING followed
                    // by `DataLength` bytes; read through a raw pointer,
                    // without a reference limited to the declared `Data: [u8;
                    // 1]` array.
                    let state = unsafe {
                        let base = lparam.0 as *const u8;
                        let setting = base.cast::<POWERBROADCAST_SETTING>();
                        let guid = (&raw const (*setting).PowerSetting).read_unaligned();
                        let length = (&raw const (*setting).DataLength).read_unaligned();
                        (guid == DISPLAY_STATE && length >= 4).then(|| {
                            base.add(std::mem::offset_of!(POWERBROADCAST_SETTING, Data))
                                .cast::<u32>()
                                .read_unaligned()
                        })
                    };
                    // Dimmed (2) stays visible: only 0 counts as off.
                    if let Some(state) = state {
                        publish(shared, &shared.display_off, state == 0);
                    }
                    return LRESULT(1);
                }
                _ => {}
            }
        }
        // SAFETY: passes on the arguments received from Windows.
        unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
    }

    fn publish(shared: &Shared, flag: &AtomicBool, value: bool) {
        flag.store(value, Ordering::Release);
        let away = shared.locked.load(Ordering::Acquire) || shared.display_off.load(Ordering::Acquire);
        if shared.away.swap(away, Ordering::AcqRel) != away {
            log::info!(
                "[Sion][écran] {}",
                if away { "verrouillé ou éteint" } else { "de nouveau actif" }
            );
            let _ = shared.events.send_blocking(Event::ScreenAway(away));
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::Event;
    use futures_util::StreamExt;

    /// Service, path and interface, in the order in which they are tried.
    const SERVICES: [(&str, &str, &str); 2] = [
        (
            "org.freedesktop.ScreenSaver",
            "/org/freedesktop/ScreenSaver",
            "org.freedesktop.ScreenSaver",
        ),
        ("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver", "org.gnome.ScreenSaver"),
    ];

    pub async fn watch(events: async_channel::Sender<Event>) -> anyhow::Result<()> {
        watch_on(&zbus::Connection::session().await?, events).await
    }

    pub(super) async fn watch_on(
        connection: &zbus::Connection,
        events: async_channel::Sender<Event>,
    ) -> anyhow::Result<()> {
        let bus = zbus::fdo::DBusProxy::new(connection).await?;
        for (service, path, interface) in SERVICES {
            let name = zbus::names::BusName::try_from(service)?;
            if !bus.name_has_owner(name).await.unwrap_or(false) {
                continue;
            }
            let proxy = zbus::Proxy::new(connection, service, path, interface).await?;
            // Subscription before the reading: a lock between the two is not
            // lost.
            let changes = proxy.receive_signal("ActiveChanged").await?;
            let initial: bool = proxy.call("GetActive", &()).await.unwrap_or(false);
            log::info!("[Sion][écran] verrouillage suivi : {service}");
            let changes = changes
                .filter_map(|message| async move { message.body().deserialize::<bool>().ok() });
            forward(initial, changes, events).await;
            return Ok(());
        }
        log::info!("[Sion][écran] aucun service de verrouillage sur le bus de session");
        Ok(())
    }

    /// Passes on the initial state when it is locked, then each real change.
    /// Stops when the interface closes its channel or the service leaves the
    /// bus.
    async fn forward(
        initial: bool,
        changes: impl futures_util::Stream<Item = bool>,
        events: async_channel::Sender<Event>,
    ) {
        let mut locked = false;
        let changes = futures_util::stream::iter(initial.then_some(true)).chain(changes);
        let mut changes = std::pin::pin!(changes);
        loop {
            let next = tokio::select! {
                next = changes.next() => next,
                _ = events.closed() => None,
            };
            let Some(active) = next else { break };
            if active == locked {
                continue;
            }
            locked = active;
            if events.send(Event::ScreenAway(locked)).await.is_err() {
                break;
            }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::Event;
    use std::{io::BufRead, time::Duration};
    use zbus::object_server::SignalEmitter;

    const PATH: &str = "/org/freedesktop/ScreenSaver";

    struct FakeScreenSaver;

    #[zbus::interface(name = "org.freedesktop.ScreenSaver")]
    impl FakeScreenSaver {
        fn get_active(&self) -> bool {
            true
        }
        #[zbus(signal)]
        async fn active_changed(emitter: &SignalEmitter<'_>, active: bool) -> zbus::Result<()>;
    }

    /// Private session bus: the real bus of the user is never touched.
    struct PrivateBus(std::process::Child, String);

    impl PrivateBus {
        fn start() -> Self {
            let mut child = std::process::Command::new("dbus-daemon")
                .args(["--session", "--print-address", "--nofork", "--nopidfile"])
                .stdout(std::process::Stdio::piped())
                .spawn()
                .expect("dbus-daemon doit être installé pour ce test");
            let mut address = String::new();
            std::io::BufReader::new(child.stdout.take().unwrap())
                .read_line(&mut address)
                .unwrap();
            Self(child, address.trim().to_owned())
        }
    }

    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    async fn next(receiver: &async_channel::Receiver<Event>) -> Option<bool> {
        match tokio::time::timeout(Duration::from_secs(5), receiver.recv()).await {
            Ok(Ok(Event::ScreenAway(locked))) => Some(locked),
            Ok(Ok(_)) => panic!("événement inattendu"),
            _ => None,
        }
    }

    #[tokio::test]
    async fn screen_lock_follows_active_changed_without_repeats() {
        let bus = PrivateBus::start();
        let server = zbus::connection::Builder::address(bus.1.as_str())
            .unwrap()
            .name("org.freedesktop.ScreenSaver")
            .unwrap()
            .serve_at(PATH, FakeScreenSaver)
            .unwrap()
            .build()
            .await
            .unwrap();
        let client = zbus::connection::Builder::address(bus.1.as_str())
            .unwrap()
            .build()
            .await
            .unwrap();
        let (events, receiver) = async_channel::bounded(8);
        let watcher = tokio::spawn(async move { super::linux::watch_on(&client, events).await });
        assert_eq!(next(&receiver).await, Some(true), "écran déjà verrouillé au démarrage");
        let emitter = SignalEmitter::new(&server, PATH).unwrap();
        for active in [false, false, true] {
            FakeScreenSaver::active_changed(&emitter, active).await.unwrap();
        }
        assert_eq!(next(&receiver).await, Some(false), "déverrouillage");
        assert_eq!(
            next(&receiver).await,
            Some(true),
            "un second « déverrouillé » ne doit rien envoyer"
        );
        drop(receiver);
        FakeScreenSaver::active_changed(&emitter, false).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), watcher)
            .await
            .expect("l'écoute s'arrête quand l'interface est fermée")
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn no_screen_saver_service_sends_nothing() {
        let bus = PrivateBus::start();
        let client = zbus::connection::Builder::address(bus.1.as_str())
            .unwrap()
            .build()
            .await
            .unwrap();
        let (events, receiver) = async_channel::bounded(8);
        super::linux::watch_on(&client, events).await.unwrap();
        assert!(receiver.try_recv().is_err());
    }
}
