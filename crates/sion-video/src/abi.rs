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
    /// Interleaved signed 16-bit PCM, stereo, 48 kHz. Borrowed until return.
    pub data: *const i16,
    pub samples: usize,
    pub timestamp_ms: u64,
}

pub type Cancel = unsafe extern "C" fn(*mut c_void) -> i32;
pub type CheckFn = unsafe extern "C" fn(*mut u8, usize) -> i32;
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
