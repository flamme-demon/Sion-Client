//! GLib loop dedicated to the xdg ScreenCast portal.
//!
//! libwebrtc attaches each D-Bus call and subscription to the *thread-default*
//! GLib context of the thread that makes it. The initial proxy is created under
//! a private context (`glib-main-loop` patch of `vendor/libwebrtc`), but the
//! next steps (`SelectSources` answer, `Request.Response` subscription,
//! `Start`, `OpenPipeWireRemote`) are made from a signal callback, where no
//! thread default is active. GLib then falls back to the **global default**
//! context.
//!
//! GPUI has no GLib loop: without one, the second half of the portal is never
//! dispatched, the screen picker gets no answer and no picture arrives. The
//! default context is therefore iterated on a dedicated thread, started at the
//! first share and kept for the life of the process (an idle GLib loop costs
//! nothing). No other GPUI component uses GLib (ashpd/zbus cover the global
//! shortcuts and the file picker), so no other loop competes for this context.

use std::sync::OnceLock;

static BOUCLE: OnceLock<glib::MainLoop> = OnceLock::new();

/// Starts the loop of the default GLib context if it is not running yet. To
/// call before `DesktopCapturer::new`: when the session bus is created on the
/// global context, the loop must already iterate it.
pub fn ensure() {
    BOUCLE.get_or_init(|| {
        let contexte = glib::MainContext::default();
        let boucle = glib::MainLoop::new(Some(&contexte), false);
        let fil = boucle.clone();
        match std::thread::Builder::new()
            .name("sion-gpui-portail-glib".into())
            .spawn(move || {
                log::info!(
                    "[Sion][capture] boucle GLib par défaut démarrée pour le portail Wayland"
                );
                fil.run();
                log::info!("[Sion][capture] boucle GLib par défaut terminée");
            }) {
            Ok(_) => {}
            Err(error) => log::error!("[Sion][capture] fil GLib du portail: {error}"),
        }
        boucle
    });
}
