//! Boucle GLib dédiée au portail xdg ScreenCast.
//!
//! libwebrtc attache chaque appel et abonnement D-Bus au contexte GLib
//! *thread-default* du fil qui le pose. Le proxy initial est créé sous un
//! contexte privé (patch `glib-main-loop` de `vendor/libwebrtc`), mais les
//! étapes suivantes — réponse `SelectSources`, abonnement `Request.Response`,
//! `Start`, `OpenPipeWireRemote` — sont posées depuis un rappel de signal,
//! où aucun thread-default n'est actif. GLib retombe alors sur le contexte
//! **global par défaut**.
//!
//! Tauri fonctionne parce que GTK itère ce contexte global. GPUI n'a aucune
//! boucle GLib : la seconde moitié du portail n'est jamais dispatchée, le
//! sélecteur d'écran reste sans réponse et aucune image n'arrive. On itère
//! donc le contexte par défaut sur un fil dédié, démarré au premier partage
//! et conservé pour la vie du processus (une boucle GLib inactive ne coûte
//! rien). Aucun autre composant GPUI n'utilise GLib — ashpd/zbus couvrent les
//! raccourcis globaux et le sélecteur de fichiers — donc aucune autre boucle
//! ne se dispute ce contexte.

use std::sync::OnceLock;

static BOUCLE: OnceLock<glib::MainLoop> = OnceLock::new();

/// Démarre la boucle du contexte GLib par défaut si ce n'est pas déjà fait.
/// À appeler avant `DesktopCapturer::new` : si le bus de session est créé sur
/// le contexte global, la boucle doit déjà l'itérer.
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
