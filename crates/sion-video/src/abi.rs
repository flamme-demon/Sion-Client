//! Versioned C ABI shared as source, without linking FFmpeg into the host.
use std::ffi::{c_char, c_void};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Info {
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub audio: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Options {
    pub offset_ms: u64,
    pub max_width: u32,
    pub max_height: u32,
    pub fps: u32,
    /// Radius (sigma) of the Gaussian blur, in pixels of the rendered picture;
    /// 0: sharp.
    pub blur: u32,
    pub looping: u32,
}

#[repr(C)]
pub struct VideoFrame {
    pub data: *const u8,
    pub length: usize,
    pub stride: usize,
    pub width: u32,
    pub height: u32,
    pub timestamp_ms: u64,
}

#[repr(C)]
pub struct AudioFrame {
    /// Interleaved signed 16-bit PCM. The channel count and rate are fixed by
    /// the entry point: stereo 48 kHz for `sion_audio_play_v1`, the requested
    /// values for `sion_audio_decode_v1`. Borrowed until return.
    pub data: *const i16,
    /// Total interleaved samples (frames × channels), not frames.
    pub samples: usize,
    pub timestamp_ms: u64,
}

pub type Cancel = unsafe extern "C" fn(*mut c_void) -> i32;
pub type Progress = unsafe extern "C" fn(*mut c_void, u64, u64);
pub type CheckFn = unsafe extern "C" fn(*mut u8, usize) -> i32;
/// FFmpeg library versions actually linked, as JSON
/// `{"avcodec":"63.1.102","avformat":…,"avdevice":…}`. Needed because Windows
/// `GetProcAddress` does not search a module's dependencies, unlike `dlsym`.
pub type VersionsFn = unsafe extern "C" fn(*mut u8, usize, *mut u8, usize) -> i32;
pub type VideoCallback = unsafe extern "C" fn(*mut c_void, *const VideoFrame) -> i32;
pub type AudioCallback = unsafe extern "C" fn(*mut c_void, *const AudioFrame) -> i32;
pub type InfoFn = unsafe extern "C" fn(*const c_char, *mut Info, *mut u8, usize) -> i32;
pub type VideoFn = unsafe extern "C" fn(
    *const c_char,
    *const Options,
    VideoCallback,
    Cancel,
    *mut c_void,
    *mut u8,
    usize,
) -> i32;
pub type AudioFn = unsafe extern "C" fn(
    *const c_char,
    u64,
    AudioCallback,
    Cancel,
    *mut c_void,
    *mut u8,
    usize,
) -> i32;

/// Bounded PCM decode: path, offset_ms, max_ms, channels (1 or 2), rate.
pub type AudioDecodeFn = unsafe extern "C" fn(
    *const c_char,
    u64,
    u32,
    u32,
    u32,
    AudioCallback,
    Cancel,
    *mut c_void,
    *mut u8,
    usize,
) -> i32;

/// Ogg/Opus encode with a cut: input, output, codec, bitrate, start, duration.
pub type AudioEncodeFn = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    u32,
    u64,
    u64,
    Cancel,
    *mut c_void,
    *mut u8,
    usize,
) -> i32;

/// Stream-copy remux with an optional cut: video, audio (nullable), start_ms,
/// end_ms (0 = EOF), container ("mp4" or "mkv"), output, progress, cancel.
pub type RemuxFn = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    u64,
    u64,
    *const c_char,
    *const c_char,
    Progress,
    *mut c_void,
    Cancel,
    *mut c_void,
    *mut u8,
    usize,
) -> i32;

/// Encoder list as JSON in the caller's buffer (NUL terminated when it fits).
pub type EncodersFn = unsafe extern "C" fn(*mut u8, usize, *mut u8, usize) -> i32;

/// Bounded conversion: input, output, video codec, video kbps, max side, max
/// fps, start_ms, duration_ms, audio codec (nullable/empty = silent), audio
/// kbps, progress, progress user, cancel, cancel user, error, capacity.
pub type EncodeFn = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    u32,
    u32,
    u32,
    u64,
    u64,
    *const c_char,
    u32,
    Progress,
    *mut c_void,
    Cancel,
    *mut c_void,
    *mut u8,
    usize,
) -> i32;

/// Product limits of the meme policy, shared as source so the caller and the
/// module cannot drift apart. Passed in the options JSON; the module never
/// applies them on its own.
pub const MEME_MAX_BYTES: u64 = 3 * 1024 * 1024;
pub const MEME_MAX_DURATION_MS: u64 = 10_000;
pub const MEME_MAX_SIDE: u32 = 480;

/// Meme preparation: input path, output directory, options JSON, result JSON
/// in the caller's buffer (NUL terminated when it fits), progress, cancel,
/// error. The result carries the same fields as the former `PreparedMeme`:
/// `video`, `mime`, `apercu`, `apercu_mime`, `largeur`, `hauteur`, `duree_ms`
/// and `taille`.
pub type MemeFn = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    *mut u8,
    usize,
    Progress,
    *mut c_void,
    Cancel,
    *mut c_void,
    *mut u8,
    usize,
) -> i32;

/// Camera capture geometry, shared as source so the caller knows the exact
/// frame it receives. The module letterboxes the device image into this size.
pub const CAMERA_WIDTH: u32 = 1280;
pub const CAMERA_HEIGHT: u32 = 720;
pub const CAMERA_FPS: u32 = 30;

/// One contiguous I420 frame: `length == width * height * 3 / 2`, the Y plane
/// followed by the half-resolution U and V planes. Borrowed until the callback
/// returns.
#[repr(C)]
pub struct CameraFrame {
    pub data: *const u8,
    pub length: usize,
    pub width: u32,
    pub height: u32,
    pub timestamp_ms: u64,
}

pub type CameraCallback = unsafe extern "C" fn(*mut c_void, *const CameraFrame) -> i32;

/// Camera list as JSON `[{id,label,front}]` in the caller's buffer.
pub type CamerasFn = unsafe extern "C" fn(*mut u8, usize, *mut u8, usize) -> i32;

/// Live camera capture: device id, options JSON (`input_format`, `width`,
/// `height`, `fps` for the device side), frame callback, cancel, error.
pub type CameraFn = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    CameraCallback,
    *mut c_void,
    Cancel,
    *mut c_void,
    *mut u8,
    usize,
) -> i32;
