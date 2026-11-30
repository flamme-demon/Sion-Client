//! Native smoke test for the versioned media module.
//!
//! Usage: `smoke <module> <video fixture> [output directory]`
//!
//! Loads `sion_video.dll` (Windows) or `libsion_video.so` (Linux) the same way
//! `video_loader.rs` does, then calls the versioned entry points the
//! application relies on: `check_v1`, `info_v1`, `play_v1` (first frame only),
//! `encoders_v1` and `cameras_v1`. With an output directory it also encodes a
//! short AV1 clip and a short H.264/OpenH264 clip, then re-reads the AV1 output
//! through `info_v1` + `play_v1` so decoding AV1 is proven, not assumed.
//!
//! The binary deliberately does not link `sion-video`: it exercises the same
//! dynamic boundary the GPUI client uses. On Windows, load flags make the
//! loader find the seven FFmpeg DLLs sitting next to the module.
#![allow(dead_code)]
use std::ffi::{CString, c_void};
use std::path::{Path, PathBuf};

#[path = "../src/abi.rs"]
mod abi;

fn error_text(buffer: &[u8]) -> String {
    let size = buffer.iter().position(|byte| *byte == 0).unwrap_or(buffer.len());
    String::from_utf8_lossy(&buffer[..size]).into_owned()
}

fn c_path(path: &Path) -> CString {
    CString::new(path.to_str().expect("UTF-8 path")).expect("no NUL in path")
}

unsafe extern "C" fn stop_after_first(
    user: *mut c_void,
    frame: *const abi::VideoFrame,
) -> i32 {
    unsafe {
        let counter = &mut *(user as *mut (u32, String));
        counter.0 += 1;
        if !frame.is_null() && counter.0 == 1 {
            let frame = &*frame;
            counter.1 = format!(
                "width={} height={} stride={} length={} timestamp_ms={}",
                frame.width, frame.height, frame.stride, frame.length, frame.timestamp_ms
            );
        }
    }
    0
}

unsafe extern "C" fn never_cancel(_: *mut c_void) -> i32 {
    0
}

unsafe extern "C" fn ignore_progress(_: *mut c_void, _: u64, _: u64) {}

struct Module {
    _library: libloading::Library,
    check: abi::CheckFn,
    info: abi::InfoFn,
    play: abi::VideoFn,
    encoders: abi::EncodersFn,
    encode: abi::EncodeFn,
    cameras: abi::CamerasFn,
    versions: abi::VersionsFn,
}

fn open(path: &Path) -> libloading::Library {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    assert!(path.is_file(), "module not found: {}", path.display());
    #[cfg(target_os = "windows")]
    {
        const FLAGS: u32 = libloading::os::windows::LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR
            | libloading::os::windows::LOAD_LIBRARY_SEARCH_DEFAULT_DIRS;
        unsafe { libloading::os::windows::Library::load_with_flags(&path, FLAGS) }
            .unwrap_or_else(|error| panic!("load {}: {error}", path.display()))
            .into()
    }
    #[cfg(not(target_os = "windows"))]
    {
        unsafe { libloading::Library::new(&path) }
            .unwrap_or_else(|error| panic!("load {}: {error}", path.display()))
    }
}

fn default_module() -> PathBuf {
    let exe = std::env::current_exe().expect("current exe");
    let directory = exe.parent().expect("exe directory");
    #[cfg(target_os = "windows")]
    {
        let beside = directory.join("sion_video.dll");
        if beside.is_file() {
            return beside;
        }
        directory.join("sion-gpui-libs").join("sion_video.dll")
    }
    #[cfg(not(target_os = "windows"))]
    {
        directory.join("sion-gpui-libs").join("libsion_video.so")
    }
}

fn call_info(module: &Module, fixture: &Path) -> abi::Info {
    let path = c_path(fixture);
    let mut info = abi::Info::default();
    let mut error = [0u8; 1024];
    let code = unsafe {
        (module.info)(
            path.as_ptr(),
            &mut info,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    println!(
        "[smoke] info {}: code={code} duration_ms={} width={} height={} audio={} err={:?}",
        fixture.display(),
        info.duration_ms,
        info.width,
        info.height,
        info.audio,
        error_text(&error)
    );
    assert_eq!(code, 0, "info failed: {}", error_text(&error));
    info
}

fn call_play(module: &Module, fixture: &Path) {
    let path = c_path(fixture);
    let options = abi::Options {
        offset_ms: 0,
        max_width: 1920,
        max_height: 1080,
        fps: 0,
        blur: 0,
        looping: 0,
    };
    let mut state = (0u32, String::new());
    let mut error = [0u8; 1024];
    let code = unsafe {
        (module.play)(
            path.as_ptr(),
            &options,
            stop_after_first,
            never_cancel,
            &mut state as *mut _ as *mut c_void,
            error.as_mut_ptr(),
            error.len(),
        )
    };
    println!(
        "[smoke] play {}: code={code} frames={} first=({}) err={:?}",
        fixture.display(),
        state.0,
        state.1,
        error_text(&error)
    );
    assert_eq!(code, 0, "play failed: {}", error_text(&error));
    assert_eq!(state.0, 1, "play delivered no frame");
}

fn call_encoders(module: &Module) {
    let mut json = vec![0u8; 64 * 1024];
    let mut error = [0u8; 1024];
    let code = unsafe {
        (module.encoders)(
            json.as_mut_ptr(),
            json.len(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    let text = error_text(&json);
    println!("[smoke] encoders: code={code} err={:?}", error_text(&error));
    println!("[smoke] encoders-json: {text}");
    assert_eq!(code, 0, "encoders failed: {}", error_text(&error));
    let parsed: serde_json::Value = serde_json::from_str(&text).expect("encoders JSON");
    assert!(
        parsed["video"]
            .as_array()
            .is_some_and(|list| !list.is_empty()),
        "no video encoder listed: {text}"
    );
}

fn call_cameras(module: &Module) {
    let mut json = vec![0u8; 64 * 1024];
    let mut error = [0u8; 1024];
    let code = unsafe {
        (module.cameras)(
            json.as_mut_ptr(),
            json.len(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    let text = error_text(&json);
    println!("[smoke] cameras: code={code} err={:?}", error_text(&error));
    println!("[smoke] cameras-json: {text}");
    assert_eq!(code, 0, "cameras failed: {}", error_text(&error));
    assert!(
        serde_json::from_str::<serde_json::Value>(&text)
            .expect("cameras JSON")
            .is_array(),
        "cameras is not a JSON array: {text}"
    );
}

fn call_encode(
    module: &Module,
    fixture: &Path,
    output: &Path,
    codec: &str,
    max_side: u32,
    duration_ms: u64,
) -> u64 {
    let input = c_path(fixture);
    let target = c_path(output);
    let codec_text = CString::new(codec).expect("codec");
    let audio = CString::new("").expect("empty audio");
    let mut error = [0u8; 1024];
    let code = unsafe {
        (module.encode)(
            input.as_ptr(),
            target.as_ptr(),
            codec_text.as_ptr(),
            300,
            max_side,
            30,
            0,
            duration_ms,
            audio.as_ptr(),
            0,
            ignore_progress,
            std::ptr::null_mut(),
            never_cancel,
            std::ptr::null_mut(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    let bytes = std::fs::metadata(output).map(|meta| meta.len()).unwrap_or(0);
    println!(
        "[smoke] encode {codec:?} -> {}: code={code} bytes={bytes} err={:?}",
        output.display(),
        error_text(&error)
    );
    assert_eq!(code, 0, "encode {codec} failed: {}", error_text(&error));
    assert!(bytes > 0, "encode {codec} produced no file");
    bytes
}

fn main() {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    let module_path = arguments
        .first()
        .map(PathBuf::from)
        .unwrap_or_else(default_module);
    let fixture = arguments.get(1).map(PathBuf::from);
    let output_directory = arguments.get(2).map(PathBuf::from);

    println!("[smoke] module={}", module_path.display());
    let library = open(&module_path);
    let module = unsafe {
        Module {
            check: *library.get(b"sion_video_check_v1\0").expect("check_v1"),
            info: *library.get(b"sion_video_info_v1\0").expect("info_v1"),
            play: *library.get(b"sion_video_play_v1\0").expect("play_v1"),
            encoders: *library
                .get(b"sion_video_encoders_v1\0")
                .expect("encoders_v1"),
            encode: *library.get(b"sion_video_encode_v1\0").expect("encode_v1"),
            cameras: *library
                .get(b"sion_video_cameras_v1\0")
                .expect("cameras_v1"),
            versions: *library
                .get(b"sion_video_versions_v1\0")
                .expect("versions_v1"),
            _library: library,
        }
    };

    let mut error = [0u8; 1024];
    let code = unsafe { (module.check)(error.as_mut_ptr(), error.len()) };
    println!("[smoke] check: code={code} err={:?}", error_text(&error));
    assert_eq!(code, 0, "check failed: {}", error_text(&error));

    let mut versions = [0u8; 4096];
    let code = unsafe {
        (module.versions)(
            versions.as_mut_ptr(),
            versions.len(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    println!(
        "[smoke] versions: code={code} json={} err={:?}",
        error_text(&versions),
        error_text(&error)
    );
    assert_eq!(code, 0, "versions failed: {}", error_text(&error));

    if let Some(fixture) = fixture.as_deref() {
        call_info(&module, fixture);
        call_play(&module, fixture);
    }
    call_encoders(&module);
    call_cameras(&module);

    if let (Some(fixture), Some(directory)) = (fixture.as_deref(), output_directory.as_deref()) {
        std::fs::create_dir_all(directory).expect("output directory");
        let av1 = directory.join("smoke-av1.mp4");
        let h264 = directory.join("smoke-h264.mp4");
        let av1_bytes = call_encode(&module, fixture, &av1, "libsvtav1", 320, 750);
        assert!(av1_bytes > 0);
        call_info(&module, &av1);
        call_play(&module, &av1);
        call_encode(&module, fixture, &h264, "libopenh264", 320, 750);
        call_info(&module, &h264);
        call_play(&module, &h264);
    }
    println!("[smoke] OK");
}
