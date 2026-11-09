//! Loaded locally with deep symbol binding on Linux: libwebrtc embeds an older
//! incompatible FFmpeg. Never link this crate into the application executable.
use std::{
    ffi::{CStr, c_char},
    path::Path,
};

pub mod abi;
mod decode;
#[cfg(debug_assertions)]
mod probe;

fn boundary(error: *mut u8, capacity: usize, action: impl FnOnce() -> anyhow::Result<()>) -> i32 {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(action))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("Native decoder panic")));
    match result {
        Ok(()) => 0,
        Err(message) => {
            if !error.is_null() && capacity > 0 {
                let message = format!("{message:#}");
                let size = message.len().min(capacity - 1);
                // SAFETY: the C ABI requires a writable caller-owned error buffer.
                unsafe {
                    std::ptr::copy_nonoverlapping(message.as_ptr(), error, size);
                    *error.add(size) = 0;
                }
            }
            -1
        }
    }
}

// All exports use borrowed pointers only during this synchronous call. Callers
// own buffers, paths and callback contexts; Rust allocations stay in this module.
unsafe fn local_path<'a>(path: *const c_char) -> anyhow::Result<&'a Path> {
    anyhow::ensure!(!path.is_null(), "Missing local path");
    Ok(Path::new(unsafe { CStr::from_ptr(path) }.to_str()?))
}

/// # Safety
/// `error` must hold `capacity` writable bytes (or be null with capacity zero).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sion_video_check_v1(error: *mut u8, capacity: usize) -> i32 {
    boundary(error, capacity, decode::initialize)
}

/// # Safety
/// Path is NUL terminated; info/error point to writable caller-owned storage.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sion_video_info_v1(
    path: *const c_char,
    info: *mut abi::Info,
    error: *mut u8,
    capacity: usize,
) -> i32 {
    boundary(error, capacity, || {
        anyhow::ensure!(!info.is_null(), "Missing info output");
        let value = decode::info(unsafe { local_path(path)? })?;
        unsafe {
            info.write(value);
        }
        Ok(())
    })
}

/// # Safety
/// Pointers stay valid throughout the synchronous call. Callbacks must not
/// unwind and may borrow each frame only until they return. A zero return stops.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sion_video_play_v1(
    path: *const c_char,
    options: *const abi::Options,
    callback: abi::VideoCallback,
    cancel: abi::Cancel,
    user: *mut std::ffi::c_void,
    error: *mut u8,
    capacity: usize,
) -> i32 {
    boundary(error, capacity, || {
        anyhow::ensure!(!options.is_null(), "Missing output options");
        decode::video(
            unsafe { local_path(path)? },
            unsafe { *options },
            callback,
            cancel,
            user,
        )
    })
}

/// # Safety
/// Same lifetime/callback contract as `sion_video_play_v1`; PCM is borrowed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sion_audio_play_v1(
    path: *const c_char,
    offset_ms: u64,
    callback: abi::AudioCallback,
    cancel: abi::Cancel,
    user: *mut std::ffi::c_void,
    error: *mut u8,
    capacity: usize,
) -> i32 {
    boundary(error, capacity, || {
        decode::audio(
            unsafe { local_path(path)? },
            offset_ms,
            callback,
            cancel,
            user,
        )
    })
}

/// Original frame cadence, used for short overlays without duplicating a GIF's
/// low-rate frames, with at most 2x upscale for the overlay's display box.
/// Optional entry point so older modules fall back cleanly.
/// # Safety
/// Same synchronous borrowed-buffer contract as `sion_video_play_v1`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sion_video_play_vfr_v1(
    path: *const c_char,
    options: *const abi::Options,
    callback: abi::VideoCallback,
    cancel: abi::Cancel,
    user: *mut std::ffi::c_void,
    error: *mut u8,
    capacity: usize,
) -> i32 {
    boundary(error, capacity, || {
        anyhow::ensure!(!options.is_null(), "Missing output options");
        let mut options = unsafe { *options };
        options.fps = 0;
        decode::video(
            unsafe { local_path(path)? },
            options,
            callback,
            cancel,
            user,
        )
    })
}

/// Caller owns both buffers. No Rust object or allocation crosses the boundary.
/// Returns the required byte count, or -1 for invalid arguments / internal panic.
///
/// # Safety
/// `path` must be NUL terminated; `output` must hold `capacity` writable bytes.
#[unsafe(no_mangle)]
#[cfg(debug_assertions)]
pub unsafe extern "C" fn sion_video_probe_v1(
    path: *const c_char,
    output: *mut u8,
    capacity: usize,
) -> isize {
    if path.is_null() || output.is_null() || capacity == 0 {
        return -1;
    }
    std::panic::catch_unwind(|| {
        // SAFETY: caller guarantees a valid C string, used only during this call.
        let path = unsafe { CStr::from_ptr(path) }
            .to_str()
            .map_err(anyhow::Error::from)?;
        let result = match probe::run(Path::new(path)) {
            Ok(value) => value,
            Err(error) => serde_json::json!({"compatible":false,"error":format!("{error:#}")}),
        };
        let bytes = serde_json::to_vec(&result)?;
        if bytes.len() <= capacity {
            // SAFETY: bounded by the caller's writable buffer; buffers are disjoint.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len());
            }
        }
        Ok::<_, anyhow::Error>(bytes.len() as isize)
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}
