//! Profiling trace of the dragging, reserved to the development build.
//!
//! Enabled by `SION_GPUI_FRAME_TRACE=<path>`: the durations of the sections of
//! the render and the rectangles of the card are written to `<path>.render`,
//! one write per frame. Without the variable, only a few `Instant::now` calls
//! remain (no write, no formatting).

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

    /// Adds a line to the buffer of the current frame (written by `flush`).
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

/// Times a section: the duration is recorded at the `drop`.
#[cfg(debug_assertions)]
pub(super) fn span(label: &'static str) -> Span {
    Span::new(label)
}

/// Free line, timestamped, in the render trace.
#[cfg(debug_assertions)]
pub(super) fn log(label: &str, detail: &str) {
    record(label, detail);
}

/// Writes the buffer of the frame. To call once, at the end of the render.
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

