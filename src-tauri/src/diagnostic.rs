//! Diagnostic local, activé dans les réglages avancés. La capture d'un crash
//! natif Windows est confiée à WER : le processus peut avoir son tas corrompu.
use std::sync::atomic::{AtomicBool, Ordering};

static ACTIF: AtomicBool = AtomicBool::new(false);

pub fn actif() -> bool {
    ACTIF.load(Ordering::Relaxed)
}

fn module_sion(cible: &str) -> bool {
    ["app_lib", "sion_matrix"].iter().any(|prefixe| {
        cible == *prefixe
            || cible
                .strip_prefix(prefixe)
                .is_some_and(|suite| suite.starts_with("::"))
    })
}

pub fn filtrer(meta: &log::Metadata<'_>) -> bool {
    meta.level() <= log::Level::Info
        || (actif() && module_sion(meta.target()) && meta.level() <= log::Level::Debug)
}

/// Un échec d'eval JavaScript est journalisé par tauri_runtime_wry. Lui
/// renvoyer son erreur dans la même webview crée une boucle sans fin.
pub fn vers_console(meta: &log::Metadata<'_>) -> bool {
    module_sion(meta.target()) && (cfg!(debug_assertions) || meta.level() <= log::Level::Warn)
}


