//! Local diagnostic, enabled in the advanced settings.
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

/// tauri_runtime_wry logs a failed JavaScript eval. Sending its error to the
/// same webview creates an endless loop.
pub fn vers_console(meta: &log::Metadata<'_>) -> bool {
    module_sion(meta.target()) && (cfg!(debug_assertions) || meta.level() <= log::Level::Warn)
}


