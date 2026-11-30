//! Trace de profilage du glisser, réservée au build de développement.
//!
//! Activée par `SION_GPUI_FRAME_TRACE=<chemin>` : les durées de sections du
//! rendu et les rectangles de la carte sont écrits dans `<chemin>.render`,
//! une écriture par frame. Sans la variable, seuls quelques appels
//! `Instant::now` restent (aucune écriture, aucun formatage).

#[cfg(debug_assertions)]
mod imp {
    use std::cell::RefCell;
    use std::fs::File;
    use std::io::Write;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    thread_local! {
        static FILE: RefCell<Option<File>> = RefCell::new(None);
        static BUFFER: RefCell<String> = RefCell::new(String::new());
    }

    pub(in crate::ui) fn enabled() -> bool {
        std::env::var_os("SION_GPUI_FRAME_TRACE").is_some()
    }

    fn now_micros() -> u128 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_micros())
            .unwrap_or(0)
    }

    /// Ajoute une ligne au tampon de la frame courante (écrit par `flush`).
    pub(in crate::ui) fn record(label: &str, detail: &str) {
        if !enabled() {
            return;
        }
        let line = format!("{} {} {}\n", now_micros(), label, detail);
        BUFFER.with(|buffer| buffer.borrow_mut().push_str(&line));
    }

    pub(in crate::ui) fn flush() {
        if !enabled() {
            return;
        }
        BUFFER.with(|buffer| {
            let mut buffer = buffer.borrow_mut();
            if buffer.is_empty() {
                return;
            }
            FILE.with(|file| {
                let mut slot = file.borrow_mut();
                if slot.is_none() {
                    let path = format!(
                        "{}.render",
                        std::env::var("SION_GPUI_FRAME_TRACE").unwrap_or_default()
                    );
                    *slot = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path)
                        .ok();
                }
                if let Some(file) = slot.as_mut() {
                    let _ = file.write_all(buffer.as_bytes());
                }
            });
            buffer.clear();
        });
    }

    pub(in crate::ui) struct Span {
        label: &'static str,
        start: Instant,
        enabled: bool,
    }

    impl Span {
        pub(in crate::ui) fn new(label: &'static str) -> Self {
            Self {
                label,
                start: Instant::now(),
                enabled: enabled(),
            }
        }
    }

    impl Drop for Span {
        fn drop(&mut self) {
            if self.enabled {
                record(self.label, &format!("{}", self.start.elapsed().as_micros()));
            }
        }
    }
}

#[cfg(debug_assertions)]
pub(super) use imp::{Span, flush, record};

/// Chronomètre une section : la durée est consignée au `drop`.
#[cfg(debug_assertions)]
pub(super) fn span(label: &'static str) -> Span {
    Span::new(label)
}

/// Ligne libre, horodatée, dans la trace de rendu.
#[cfg(debug_assertions)]
pub(super) fn log(label: &str, detail: &str) {
    record(label, detail);
}

/// Écrit le tampon de la frame. À appeler une fois, à la fin du rendu.
#[cfg(debug_assertions)]
pub(super) fn end_frame() {
    flush();
}

#[cfg(not(debug_assertions))]
pub(super) struct Span;

#[cfg(not(debug_assertions))]
pub(super) fn span(_: &'static str) -> Span {
    Span
}

#[cfg(not(debug_assertions))]
pub(super) fn log(_: &str, _: &str) {}

#[cfg(not(debug_assertions))]
pub(super) fn end_frame() {}

#[cfg(not(debug_assertions))]
pub(super) fn enabled() -> bool {
    false
}
