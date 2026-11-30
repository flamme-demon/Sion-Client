//! Loaded locally with deep symbol binding on Linux: libwebrtc embeds an older
//! incompatible FFmpeg. Never link this crate into the application executable.
use std::{
    ffi::{CStr, c_char},
    path::Path,
};

pub mod abi;
mod audio;
mod camera;
mod decode;
mod encode;
mod meme;
mod remux;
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

unsafe fn local_target<'a>(path: *const c_char) -> anyhow::Result<&'a Path> {
    anyhow::ensure!(!path.is_null(), "Missing output path");
    let path = Path::new(unsafe { CStr::from_ptr(path) }.to_str()?);
    anyhow::ensure!(!path.as_os_str().is_empty(), "Missing output path");
    Ok(path)
}

unsafe fn local_text<'a>(value: *const c_char) -> anyhow::Result<&'a str> {
    anyhow::ensure!(!value.is_null(), "Missing text argument");
    Ok(unsafe { CStr::from_ptr(value) }.to_str()?)
}

unsafe fn local_optional<'a>(path: *const c_char) -> anyhow::Result<Option<&'a Path>> {
    if path.is_null() {
        return Ok(None);
    }
    Ok(Some(unsafe { local_path(path)? }))
}

/// # Safety
/// `error` must hold `capacity` writable bytes (or be null with capacity zero).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sion_video_check_v1(error: *mut u8, capacity: usize) -> i32 {
    boundary(error, capacity, decode::initialize)
}

/// Versions of the FFmpeg libraries this module really linked, as JSON
/// `{"avcodec":"63.1.102","avformat":…,"avdevice":…}`. The application reads
/// them through this entry point because Windows `GetProcAddress` cannot see a
/// dependency's exports through the module handle (ELF `dlsym` can).
/// # Safety
/// `json` must hold `capacity` writable bytes; `error` likewise (or be null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sion_video_versions_v1(
    json: *mut u8,
    capacity: usize,
    error: *mut u8,
    capacity_error: usize,
) -> i32 {
    boundary(error, capacity_error, || {
        anyhow::ensure!(
            !json.is_null() && capacity > 1,
            "Missing version buffer"
        );
        let text = |value: u32| format!("{}.{}.{}", value >> 16, (value >> 8) & 0xff, value & 0xff);
        // SAFETY: these FFmpeg accessors take no arguments and only return the
        // compile-time version of the library this module linked.
        let (avcodec, avformat, avdevice) = unsafe {
            (
                ffmpeg_next::ffi::avcodec_version(),
                ffmpeg_next::ffi::avformat_version(),
                ffmpeg_next::ffi::avdevice_version(),
            )
        };
        let bytes = serde_json::to_vec(&serde_json::json!({
            "avcodec": text(avcodec),
            "avformat": text(avformat),
            "avdevice": text(avdevice),
        }))?;
        anyhow::ensure!(
            bytes.len() + 1 <= capacity,
            "Version buffer too small"
        );
        // SAFETY: the C ABI requires a writable caller-owned buffer.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), json, bytes.len());
            *json.add(bytes.len()) = 0;
        }
        Ok(())
    })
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

/// Bounded PCM decode for interface sounds and cues. `max_ms` is mandatory;
/// `channels` is 1 or 2 and `rate` the requested output rate (48 kHz for the
/// application's sounds). Samples are borrowed for the callback's duration.
/// # Safety
/// Pointers stay valid throughout the synchronous call; the callback must not
/// unwind and may borrow each PCM buffer only until it returns. Zero stops.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sion_audio_decode_v1(
    path: *const c_char,
    offset_ms: u64,
    max_ms: u32,
    channels: u32,
    rate: u32,
    callback: abi::AudioCallback,
    cancel: abi::Cancel,
    user: *mut std::ffi::c_void,
    error: *mut u8,
    capacity: usize,
) -> i32 {
    boundary(error, capacity, || {
        audio::decode(
            unsafe { local_path(path)? },
            offset_ms,
            max_ms,
            channels,
            rate,
            callback,
            cancel,
            user,
        )
    })
}

/// Cut and encode the best audio stream to Ogg/Opus (48 kHz). `codec` is
/// `"opus"`; `duration_ms == 0` encodes until EOF. The visible output is only
/// published after a complete trailer (temporary file + rename).
/// # Safety
/// Paths and text are NUL terminated; the cancel callback may be invoked from
/// the synchronous call and must not unwind.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sion_audio_encode_v1(
    input: *const c_char,
    output: *const c_char,
    codec: *const c_char,
    bitrate_kbps: u32,
    start_ms: u64,
    duration_ms: u64,
    cancel: abi::Cancel,
    user: *mut std::ffi::c_void,
    error: *mut u8,
    capacity: usize,
) -> i32 {
    boundary(error, capacity, || {
        let codec = unsafe { local_text(codec)? };
        audio::encode(
            unsafe { local_path(input)? },
            unsafe { local_target(output)? },
            codec,
            bitrate_kbps,
            start_ms,
            duration_ms,
            cancel,
            user,
        )
    })
}

/// Stream-copy remux with an optional cut, writing `container` ("mp4" or
/// "mkv"). `audio` is nullable: when absent, the video file's own audio track
/// is copied. An MP4 target re-encodes a non-AAC audio track to AAC so the
/// result stays readable by the clients that already accept Tauri's MP4.
/// The visible output is only published after a complete trailer.
/// # Safety
/// Paths and text are NUL terminated; progress/cancel callbacks run during this
/// synchronous call and must not unwind.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn sion_video_remux_v1(
    video: *const c_char,
    audio: *const c_char,
    start_ms: u64,
    end_ms: u64,
    container: *const c_char,
    output: *const c_char,
    progress: abi::Progress,
    progress_user: *mut std::ffi::c_void,
    cancel: abi::Cancel,
    cancel_user: *mut std::ffi::c_void,
    error: *mut u8,
    capacity: usize,
) -> i32 {
    boundary(error, capacity, || {
        remux::remux(
            unsafe { local_path(video)? },
            unsafe { local_optional(audio)? },
            start_ms,
            end_ms,
            unsafe { local_text(container)? },
            unsafe { local_target(output)? },
            progress,
            progress_user,
            cancel,
            cancel_user,
        )
    })
}

/// Encoders this module can actually open here, as JSON: `video` and `audio`
/// entries carry `name`, `codec`, `usable` and the open error when refused.
/// Replaces `ffmpeg -encoders` plus its trial encode.
/// # Safety
/// `json` must hold `capacity` writable bytes; `error` likewise (or be null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sion_video_encoders_v1(
    json: *mut u8,
    capacity: usize,
    error: *mut u8,
    capacity_error: usize,
) -> i32 {
    boundary(error, capacity_error, || {
        anyhow::ensure!(
            !json.is_null() && capacity > 1,
            "Missing encoder list buffer"
        );
        let bytes = serde_json::to_vec(&encode::encoders()?)?;
        anyhow::ensure!(
            bytes.len() + 1 <= capacity,
            "Encoder list buffer too small"
        );
        // SAFETY: the C ABI requires a writable caller-owned buffer.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), json, bytes.len());
            *json.add(bytes.len()) = 0;
        }
        Ok(())
    })
}

/// Bounded software conversion: decode, scale to `max_side`, cap at `max_fps`,
/// encode `video_codec` at `bitrate_kbps` with `audio_codec` and cut
/// `start_ms`/`duration_ms` (0 = to the end). The container follows the output
/// extension. Progress is reported in microseconds; the visible file appears
/// only after a complete trailer.
/// # Safety
/// Paths and text are NUL terminated; progress/cancel callbacks run during this
/// synchronous call and must not unwind.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn sion_video_encode_v1(
    input: *const c_char,
    output: *const c_char,
    video_codec: *const c_char,
    bitrate_kbps: u32,
    max_side: u32,
    max_fps: u32,
    start_ms: u64,
    duration_ms: u64,
    audio_codec: *const c_char,
    audio_kbps: u32,
    progress: abi::Progress,
    progress_user: *mut std::ffi::c_void,
    cancel: abi::Cancel,
    cancel_user: *mut std::ffi::c_void,
    error: *mut u8,
    capacity: usize,
) -> i32 {
    boundary(error, capacity, || {
        let audio_codec = if audio_codec.is_null() {
            ""
        } else {
            unsafe { local_text(audio_codec)? }
        };
        encode::encode(
            unsafe { local_path(input)? },
            unsafe { local_target(output)? },
            unsafe { local_text(video_codec)? },
            bitrate_kbps,
            max_side,
            max_fps,
            start_ms,
            duration_ms,
            audio_codec,
            audio_kbps,
            progress,
            progress_user,
            cancel,
            cancel_user,
        )
    })
}

/// Cameras this module can capture from, as JSON `[{id,label,front}]`.
/// Linux keeps the sysfs + `VIDIOC_QUERYCAP` filter of the Tauri client (a UVC
/// webcam exposes a metadata node next to its capture node); Windows lists
/// dshow sources through `avdevice_list_input_sources`. Listing never opens
/// the camera.
/// # Safety
/// `json` must hold `capacity` writable bytes; `error` likewise (or be null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sion_video_cameras_v1(
    json: *mut u8,
    capacity: usize,
    error: *mut u8,
    capacity_error: usize,
) -> i32 {
    boundary(error, capacity_error, || {
        anyhow::ensure!(
            !json.is_null() && capacity > 1,
            "Missing camera list buffer"
        );
        let devices: Vec<serde_json::Value> = camera::list()?
            .into_iter()
            .map(camera::CameraDevice::into_json)
            .collect();
        let bytes = serde_json::to_vec(&devices)?;
        anyhow::ensure!(
            bytes.len() + 1 <= capacity,
            "Camera list buffer too small"
        );
        // SAFETY: the C ABI requires a writable caller-owned buffer.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), json, bytes.len());
            *json.add(bytes.len()) = 0;
        }
        Ok(())
    })
}

/// Live camera capture through libavdevice (`v4l2` on Linux, `dshow` on
/// Windows): decode, letterbox into 1280×720 at 30 fps and hand one
/// contiguous I420 frame per callback. `options` is JSON (`input_format`,
/// `width`, `height`, `fps` for the device mode); every key is optional.
/// `cancel` is polled before each blocking read. A zero callback return stops
/// the capture; a disconnected camera returns a short error.
/// # Safety
/// `device`/`options` are NUL terminated; the callback may borrow each frame
/// only until it returns and must not unwind during this synchronous call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sion_video_camera_v1(
    device: *const c_char,
    options: *const c_char,
    callback: abi::CameraCallback,
    callback_user: *mut std::ffi::c_void,
    cancel: abi::Cancel,
    cancel_user: *mut std::ffi::c_void,
    error: *mut u8,
    capacity: usize,
) -> i32 {
    boundary(error, capacity, || {
        let options = if options.is_null() {
            &[][..]
        } else {
            unsafe { CStr::from_ptr(options) }.to_bytes()
        };
        camera::capture(
            unsafe { local_text(device)? },
            options,
            callback,
            callback_user,
            cancel,
            cancel_user,
        )
    })
}

/// Prepare a meme inside the module: bounded GIF with binary alpha, or a
/// bounded MP4 through the software H.264/MPEG-4 passes, plus a WebP/JPEG
/// thumbnail. `options` is JSON (`start_ms`, `duration_ms`, `max_side`,
/// `max_bytes`, `max_duration_ms`); the caller keeps the product policy. The
/// result JSON has the exact fields of the former `PreparedMeme` and is only
/// written once every output is valid and published.
/// # Safety
/// Paths and text are NUL terminated; `json`/`error` point to writable
/// caller-owned storage. Progress and cancel callbacks run during this
/// synchronous call and must not unwind.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn sion_video_meme_v1(
    input: *const c_char,
    directory: *const c_char,
    options: *const c_char,
    json: *mut u8,
    capacity: usize,
    progress: abi::Progress,
    progress_user: *mut std::ffi::c_void,
    cancel: abi::Cancel,
    cancel_user: *mut std::ffi::c_void,
    error: *mut u8,
    capacity_error: usize,
) -> i32 {
    boundary(error, capacity_error, || {
        anyhow::ensure!(
            !json.is_null() && capacity > 1,
            "Missing meme result buffer"
        );
        let options = if options.is_null() {
            &[][..]
        } else {
            unsafe { CStr::from_ptr(options) }.to_bytes()
        };
        let prepared = meme::prepare(
            unsafe { local_path(input)? },
            unsafe { local_path(directory)? },
            meme::Limits::from_json(options)?,
            progress,
            progress_user,
            cancel,
            cancel_user,
        )?;
        let bytes = serde_json::to_vec(&prepared.into_json())?;
        anyhow::ensure!(
            bytes.len() + 1 <= capacity,
            "Meme result buffer too small"
        );
        // SAFETY: the C ABI requires a writable caller-owned buffer.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), json, bytes.len());
            *json.add(bytes.len()) = 0;
        }
        Ok(())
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
