//! Locally loaded decoder. Only this C ABI crosses the LiveKit/FFmpeg boundary.
use anyhow::{Context, Result};
use std::{
    ffi::{CString, c_void},
    path::Path,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};
#[path = "../../crates/sion-video/src/abi.rs"]
pub mod abi;

fn open(path: &Path) -> Result<libloading::Library> {
    let path = path.canonicalize()?;
    anyhow::ensure!(path.is_file(), "Video library not found");
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: local Sion module, with a versioned C ABI. GNU RTLD_DEEPBIND
    // (dlfcn.h: 0x8) prevents static LiveKit av_* symbols interposing on FFmpeg.
    let library = unsafe {
        libloading::os::unix::Library::open(
            Some(&path),
            libloading::os::unix::RTLD_NOW | libloading::os::unix::RTLD_LOCAL | 0x8,
        )?
        .into()
    };
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    let library = unsafe { libloading::Library::new(&path)? };
    Ok(library)
}

pub struct Decoder {
    // Retain the library until all synchronous calls and callbacks have ended.
    _library: libloading::Library,
    info_fn: abi::InfoFn,
    video_fn: abi::VideoFn,
    video_vfr_fn: Option<abi::VideoFn>,
    audio_fn: abi::AudioFn,
}

fn check(code: i32, error: &[u8]) -> Result<()> {
    if code == 0 {
        return Ok(());
    }
    let size = error.iter().position(|b| *b == 0).unwrap_or(error.len());
    anyhow::bail!("Native media: {}", String::from_utf8_lossy(&error[..size]));
}
fn local_path(path: &Path) -> Result<CString> {
    let path = path.canonicalize()?;
    anyhow::ensure!(path.is_file(), "A local regular file is required");
    Ok(CString::new(
        path.to_str().context("Media path is not UTF-8")?,
    )?)
}

pub struct Video<'a> {
    pub bytes: &'a [u8],
    pub stride: usize,
    pub width: u32,
    pub height: u32,
    pub timestamp_ms: u64,
}
struct Callback<'a, F> {
    stopped: &'a AtomicBool,
    function: F,
    invalid: bool,
}
unsafe extern "C" fn cancel<F>(user: *mut c_void) -> i32 {
    let context = unsafe { &*(user.cast::<Callback<'_, F>>()) };
    i32::from(context.invalid || context.stopped.load(Ordering::Acquire))
}
unsafe extern "C" fn video_callback<F: FnMut(Video<'_>) -> bool>(
    user: *mut c_void,
    frame: *const abi::VideoFrame,
) -> i32 {
    let context = unsafe { &mut *(user.cast::<Callback<'_, F>>()) };
    let frame = unsafe { &*frame };
    let length = frame.stride.checked_mul(frame.height as usize);
    if frame.data.is_null()
        || frame.width == 0
        || frame.height == 0
        || frame.width > 4096
        || frame.height > 4096
        || frame.stride < frame.width as usize * 4
        || length.is_none_or(|length| length > frame.length)
    {
        context.invalid = true;
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(frame.data, length.unwrap()) };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        (context.function)(Video {
            bytes,
            stride: frame.stride,
            width: frame.width,
            height: frame.height,
            timestamp_ms: frame.timestamp_ms,
        })
    })) {
        Ok(value) => i32::from(value),
        Err(_) => {
            context.invalid = true;
            0
        }
    }
}
unsafe extern "C" fn audio_callback<F: FnMut(&[i16], u64) -> bool>(
    user: *mut c_void,
    frame: *const abi::AudioFrame,
) -> i32 {
    let context = unsafe { &mut *(user.cast::<Callback<'_, F>>()) };
    let frame = unsafe { &*frame };
    if frame.data.is_null() || frame.samples > 1_048_576 || frame.samples % 2 != 0 {
        context.invalid = true;
        return 0;
    }
    let samples = unsafe { std::slice::from_raw_parts(frame.data, frame.samples) };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        (context.function)(samples, frame.timestamp_ms)
    })) {
        Ok(value) => i32::from(value),
        Err(_) => {
            context.invalid = true;
            0
        }
    }
}

impl Decoder {
    pub fn load(path: &Path) -> Result<Self> {
        let library = open(path)?;
        // SAFETY: prefixed, versioned Sion ABI. No Rust objects cross this boundary.
        let (check_fn, info_fn, video_fn, audio_fn) = unsafe {
            (
                *library.get::<abi::CheckFn>(b"sion_video_check_v1\0")?,
                *library.get::<abi::InfoFn>(b"sion_video_info_v1\0")?,
                *library.get::<abi::VideoFn>(b"sion_video_play_v1\0")?,
                *library.get::<abi::AudioFn>(b"sion_audio_play_v1\0")?,
            )
        };
        let mut error = [0; 2048];
        check(unsafe { check_fn(error.as_mut_ptr(), error.len()) }, &error)?;
        let video_vfr_fn = unsafe {
            library
                .get::<abi::VideoFn>(b"sion_video_play_vfr_v1\0")
                .ok()
                .map(|symbol| *symbol)
        };
        Ok(Self {
            _library: library,
            info_fn,
            video_fn,
            video_vfr_fn,
            audio_fn,
        })
    }
    pub fn info(&self, path: &Path) -> Result<abi::Info> {
        let path = local_path(path)?;
        let mut info = abi::Info::default();
        let mut error = [0; 2048];
        check(
            unsafe { (self.info_fn)(path.as_ptr(), &mut info, error.as_mut_ptr(), error.len()) },
            &error,
        )?;
        Ok(info)
    }
    pub fn video<F: FnMut(Video<'_>) -> bool>(
        &self,
        path: &Path,
        options: abi::Options,
        stopped: &AtomicBool,
        function: F,
    ) -> Result<()> {
        let video_fn = if options.fps == 0 {
            self.video_vfr_fn
                .context("Native module does not support original cadence")?
        } else {
            self.video_fn
        };
        let path = local_path(path)?;
        let mut context = Callback {
            stopped,
            function,
            invalid: false,
        };
        let mut error = [0; 2048];
        let result = unsafe {
            video_fn(
                path.as_ptr(),
                &options,
                video_callback::<F>,
                cancel::<F>,
                (&mut context as *mut Callback<'_, F>).cast(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        anyhow::ensure!(!context.invalid, "Invalid video callback response");
        if stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        check(result, &error)
    }
    pub fn audio<F: FnMut(&[i16], u64) -> bool>(
        &self,
        path: &Path,
        offset: u64,
        stopped: &AtomicBool,
        function: F,
    ) -> Result<()> {
        let path = local_path(path)?;
        let mut context = Callback {
            stopped,
            function,
            invalid: false,
        };
        let mut error = [0; 2048];
        let result = unsafe {
            (self.audio_fn)(
                path.as_ptr(),
                offset,
                audio_callback::<F>,
                cancel::<F>,
                (&mut context as *mut Callback<'_, F>).cast(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        anyhow::ensure!(!context.invalid, "Invalid audio callback response");
        if stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        check(result, &error)
    }
    pub fn supports_vfr(&self) -> bool {
        self.video_vfr_fn.is_some()
    }
}

pub fn available() -> Option<Arc<Decoder>> {
    if std::env::var("SION_GPUI_VIDEO_BACKEND").as_deref() == Ok("process") {
        return None;
    }
    static DECODER: LazyLock<Option<Arc<Decoder>>> = LazyLock::new(|| {
        // Other platforms keep the existing backend until exercised there.
        if !cfg!(all(target_os = "linux", target_env = "gnu")) {
            return None;
        }
        let root = std::env::current_exe().ok()?.parent()?.to_owned();
        let path = root.join("sion-gpui-libs/libsion_video.so");
        if !path.is_file() {
            return None;
        }
        match Decoder::load(&path) {
            Ok(decoder) => {
                log::info!("Lecture média intégrée activée");
                Some(Arc::new(decoder))
            }
            Err(error) => {
                log::warn!("Module vidéo indisponible, lecteur externe conservé : {error:#}");
                None
            }
        }
    });
    DECODER.clone()
}

#[cfg(all(debug_assertions, feature = "video-integration-probe"))]
pub fn probe(library_path: &Path, fixture: &Path) -> Result<serde_json::Value> {
    use std::ffi::c_char;
    let library_path = library_path.canonicalize()?;
    let library = open(&library_path)?;
    let path = local_path(fixture)?;
    type Probe = unsafe extern "C" fn(*const c_char, *mut u8, usize) -> isize;
    let function: libloading::Symbol<Probe> = unsafe { library.get(b"sion_video_probe_v1\0")? };
    let mut output = vec![0u8; 65536];
    let size = unsafe { function(path.as_ptr(), output.as_mut_ptr(), output.len()) };
    anyhow::ensure!(
        size > 0 && size as usize <= output.len(),
        "Invalid video module response: {size}"
    );
    let mut result: serde_json::Value = serde_json::from_slice(&output[..size as usize])?;
    result["native_voice_linked"] = cfg!(feature = "native-voice").into();
    result["gpui"] = "0.2.2".into();
    result["isolated_library"] = library_path.display().to_string().into();
    Ok(result)
}

/// Decode fixtures without a window/profile/device. The host still links the
/// actual native voice engine, so this exercises the symbol-isolation boundary.
#[cfg(debug_assertions)]
pub fn inspect(library: &Path, fixture: &Path) -> Result<serde_json::Value> {
    let arguments = std::env::args().collect::<Vec<_>>();
    let number = |name: &str, default: u64| -> Result<u64> {
        arguments
            .iter()
            .find_map(|a| a.strip_prefix(name))
            .map(|v| v.parse().map_err(anyhow::Error::from))
            .unwrap_or(Ok(default))
    };
    let decoder = Decoder::load(library)?;
    let info = decoder.info(fixture)?;
    let options = abi::Options {
        offset_ms: number("--video-offset-ms=", 0)?,
        max_width: number("--video-width=", 1024)? as u32,
        max_height: number("--video-height=", 576)? as u32,
        fps: number("--video-fps=", 12)? as u32,
        blur: u32::from(arguments.iter().any(|a| a == "--video-blur")),
        looping: u32::from(arguments.iter().any(|a| a == "--video-loop")),
    };
    let limit = number("--video-frames=", 120)?.max(1) as usize;
    let stopped = AtomicBool::new(false);
    let mut frames = Vec::new();
    let started = std::time::Instant::now();
    if info.width > 0 {
        decoder.video(fixture, options, &stopped, |frame| {
            let mut hash = 0xcbf29ce484222325u64;
            for row in frame.bytes.chunks(frame.stride).take(frame.height as usize) {
                for byte in &row[..frame.width as usize * 4] { hash=(hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3); }
            }
            frames.push(serde_json::json!({"hash":format!("{hash:016x}"),"pts":frame.timestamp_ms,"width":frame.width,"height":frame.height}));
            frames.len() < limit
        })?;
    }
    let video_ms = started.elapsed().as_secs_f64() * 1000.;
    let mut audio_samples = 0usize;
    let mut audio_hash = 0xcbf29ce484222325u64;
    if info.audio != 0 && arguments.iter().any(|a| a == "--video-audio") {
        decoder.audio(fixture, options.offset_ms, &stopped, |samples, _| {
            audio_samples += samples.len();
            for sample in samples {
                for byte in sample.to_le_bytes() {
                    audio_hash = (audio_hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
                }
            }
            audio_samples < 48000 * 2 * 30
        })?;
    }
    Ok(
        serde_json::json!({"native_voice_linked":cfg!(feature="native-voice"),"gpui":"0.2.2","info":{"width":info.width,"height":info.height,"audio":info.audio!=0,"duration_ms":info.duration_ms},"frames":frames,"video_ms":video_ms,"audio_samples":audio_samples,"audio_hash":format!("{audio_hash:016x}")}),
    )
}
