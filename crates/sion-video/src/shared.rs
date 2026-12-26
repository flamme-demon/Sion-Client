//! Helpers shared by the audio, decode, encode, meme and remux entry points.
use crate::abi::*;
use anyhow::{Context, Result};
use ffmpeg_next as ffmpeg;
use std::{
    ffi::c_void,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub(crate) unsafe extern "C" fn never_cancel(_: *mut c_void) -> i32 {
    0
}

pub(crate) unsafe extern "C" fn never_progress(_: *mut c_void, _: u64, _: u64) {}

/// C callers may leave the callback null: never cancelled then.
pub(crate) fn cancel_or_never(cancel: Cancel) -> Cancel {
    if (cancel as usize) == 0 {
        never_cancel
    } else {
        cancel
    }
}

/// C callers may leave the callback null: nobody is told then.
pub(crate) fn progress_or_silent(progress: Progress) -> Progress {
    if (progress as usize) == 0 {
        never_progress
    } else {
        progress
    }
}

pub(crate) fn stopped(cancel: Cancel, user: *mut c_void) -> bool {
    unsafe { cancel(user) != 0 }
}

/// Timestamp of the first instant of a file, in microseconds (0 when unknown).
pub(crate) fn input_start(input: &ffmpeg::format::context::Input) -> i64 {
    // SAFETY: the input context is open for this synchronous call.
    let value = unsafe { (*input.as_ptr()).start_time };
    if value == ffmpeg::ffi::AV_NOPTS_VALUE {
        0
    } else {
        value
    }
}

/// Next packet of a file, all streams together. `None` at its end.
pub(crate) fn read_packet(
    input: &mut ffmpeg::format::context::Input,
) -> Result<Option<ffmpeg::Packet>> {
    let mut packet = ffmpeg::Packet::empty();
    match packet.read(input) {
        Ok(()) => Ok(Some(packet)),
        Err(ffmpeg::Error::Eof) => Ok(None),
        Err(error) => Err(anyhow::Error::from(error).context("Read packet")),
    }
}

/// Takes one decoded frame. `false` when the decoder needs another packet or
/// has nothing left.
pub(crate) fn receive(
    decoder: &mut ffmpeg::decoder::Opened,
    frame: &mut ffmpeg::Frame,
) -> Result<bool> {
    match decoder.receive_frame(frame) {
        Ok(()) => Ok(true),
        Err(ffmpeg::Error::Eof) => Ok(false),
        Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => Ok(false),
        Err(error) => Err(anyhow::Error::from(error).context("Receive decoded frame")),
    }
}

/// What a decoding step leaves to do.
pub(crate) enum Step {
    More,
    /// The end of the requested range was reached.
    Done,
    Cancelled,
}

/// The source must not be overwritten by its own conversion.
pub(crate) fn distinct(input: &Path, output: &Path) -> Result<()> {
    if let (Ok(source), Ok(target)) = (fs::canonicalize(input), fs::canonicalize(output)) {
        anyhow::ensure!(source != target, "Input and output must differ");
    }
    Ok(())
}

fn sibling_temporary(output: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = output
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("media");
    output.with_file_name(format!(
        ".{name}.{}.{}.part",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Writes next to `output`, then renames it: a failed or cancelled call never
/// leaves a partial visible file. `write` returns `false` when it was cancelled,
/// which is not an error. The published file is readable by its owner only.
pub(crate) fn publish(
    output: &Path,
    cancel: Cancel,
    user: *mut c_void,
    write: impl FnOnce(&Path) -> Result<bool>,
) -> Result<()> {
    let temporary = sibling_temporary(output);
    let completed = match write(&temporary) {
        // Opening or reading a local input also polls the cancel callback: an
        // interrupt error is a clean cancellation, not a user failure.
        Err(_) if stopped(cancel, user) => Ok(false),
        other => other,
    };
    if !matches!(completed, Ok(true)) {
        let _ = fs::remove_file(&temporary);
        return completed.map(|_| ());
    }
    fs::rename(&temporary, output).with_context(|| {
        format!("Publish media {} -> {}", temporary.display(), output.display())
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(output, fs::Permissions::from_mode(0o600))
            .context("Restrict media permissions")?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    /// Unique scratch directory, removed at the end of the test.
    pub(crate) struct Scratch(PathBuf);

    impl Scratch {
        pub(crate) fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "sion-video-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Appends each block of samples to the `Vec<i16>` behind `user`.
    pub(crate) unsafe extern "C" fn collect(user: *mut c_void, frame: *const AudioFrame) -> i32 {
        let (samples, frame) = unsafe { (&mut *user.cast::<Vec<i16>>(), &*frame) };
        let data = unsafe { std::slice::from_raw_parts(frame.data, frame.samples) };
        samples.extend_from_slice(data);
        1
    }

    pub(crate) fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }
}
