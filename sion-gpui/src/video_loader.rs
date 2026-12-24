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

#[cfg(target_os = "windows")]
const MODULE_FILE: &str = "sion_video.dll";
#[cfg(not(target_os = "windows"))]
const MODULE_FILE: &str = "libsion_video.so";

/// Windows resolves a DLL's own imports through the standard search order,
/// which starts at the executable's directory — never the loaded module's
/// directory. `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR` makes the loader also search
/// the folder of `sion_video.dll` itself (that is where a portable install may
/// keep it, beside the ASR DLLs); `LOAD_LIBRARY_SEARCH_DEFAULT_DIRS` keeps the
/// application and System32 directories reachable. FFmpeg itself is static in
/// the module since the "FFmpeg intégré" lot: no `av*.dll` is needed here.
#[cfg(target_os = "windows")]
const LOAD_LIBRARY_FLAGS: u32 = libloading::os::windows::LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR
    | libloading::os::windows::LOAD_LIBRARY_SEARCH_DEFAULT_DIRS;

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
    #[cfg(target_os = "windows")]
    // SAFETY: local Sion module, with a versioned C ABI. Its imports are the
    // FFmpeg DLLs shipped next to it, never a system-wide FFmpeg; Windows has
    // no ELF symbol interposition, so the host's static av_* need no deepbind.
    let library = unsafe {
        libloading::os::windows::Library::load_with_flags(&path, LOAD_LIBRARY_FLAGS)?.into()
    };
    #[cfg(not(any(
        target_os = "windows",
        all(target_os = "linux", target_env = "gnu")
    )))]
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
    audio_decode_fn: Option<abi::AudioDecodeFn>,
    audio_encode_fn: Option<abi::AudioEncodeFn>,
    remux_fn: Option<abi::RemuxFn>,
    encoders_fn: Option<abi::EncodersFn>,
    encode_fn: Option<abi::EncodeFn>,
    meme_fn: Option<abi::MemeFn>,
    cameras_fn: Option<abi::CamerasFn>,
    camera_fn: Option<abi::CameraFn>,
    versions_fn: Option<abi::VersionsFn>,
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

/// Output files need not exist yet, but the parent directory must, and the
/// module receives an absolute path so its sibling temporary file lands next
/// to the final target.
fn local_path_for_write(path: &Path) -> Result<CString> {
    let name = path
        .file_name()
        .context("Output path missing a file name")?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = parent.canonicalize()?;
    anyhow::ensure!(parent.is_dir(), "Output directory missing");
    Ok(CString::new(
        parent
            .join(name)
            .to_str()
            .context("Output path is not UTF-8")?,
    )?)
}

/// Output directory for the module's generated files (meme + thumbnail).
fn local_directory(path: &Path) -> Result<CString> {
    let path = path.canonicalize()?;
    anyhow::ensure!(path.is_dir(), "Output directory missing");
    Ok(CString::new(
        path.to_str().context("Output directory is not UTF-8")?,
    )?)
}

fn never_used(_: &[i16], _: u64) -> bool {
    true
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
    channels: usize,
}
struct RemuxCallback<'a> {
    stopped: &'a AtomicBool,
    progress: Box<dyn FnMut(u64, u64) + 'a>,
    invalid: bool,
}
/// Camera frames are contiguous I420: no stride, the three planes follow each
/// other. The callback borrows the buffer only until it returns.
pub struct Camera<'a> {
    pub bytes: &'a [u8],
    /// Size and timestamp describe the frame for callers that need them; the
    /// GPUI capture only consumes the I420 bytes.
    #[allow(dead_code)]
    pub width: u32,
    #[allow(dead_code)]
    pub height: u32,
    #[allow(dead_code)]
    pub timestamp_ms: u64,
}
struct CameraCallbackCtx<'a, F> {
    stopped: &'a AtomicBool,
    function: F,
    invalid: bool,
}
unsafe extern "C" fn camera_cancel<F>(user: *mut c_void) -> i32 {
    let context = unsafe { &*(user.cast::<CameraCallbackCtx<'_, F>>()) };
    i32::from(context.invalid || context.stopped.load(Ordering::Acquire))
}
unsafe extern "C" fn camera_callback<F: FnMut(Camera<'_>) -> bool>(
    user: *mut c_void,
    frame: *const abi::CameraFrame,
) -> i32 {
    let context = unsafe { &mut *(user.cast::<CameraCallbackCtx<'_, F>>()) };
    let frame = unsafe { &*frame };
    let expected = (frame.width as usize)
        .checked_mul(frame.height as usize)
        .and_then(|luma| luma.checked_mul(3).map(|bytes| bytes / 2));
    if frame.data.is_null()
        || frame.width < 2
        || frame.height < 2
        || frame.width % 2 != 0
        || frame.height % 2 != 0
        || frame.width > 4096
        || frame.height > 4096
        || expected != Some(frame.length)
    {
        context.invalid = true;
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(frame.data, frame.length) };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        (context.function)(Camera {
            bytes,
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
unsafe extern "C" fn remux_cancel(user: *mut c_void) -> i32 {
    let context = unsafe { &*(user.cast::<RemuxCallback<'_>>()) };
    i32::from(context.stopped.load(Ordering::Acquire))
}
unsafe extern "C" fn remux_progress(user: *mut c_void, done: u64, total: u64) {
    let context = unsafe { &mut *(user.cast::<RemuxCallback<'_>>()) };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        (context.progress)(done, total)
    })) {
        Ok(()) => {}
        Err(_) => context.invalid = true,
    }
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
    if frame.data.is_null() || frame.samples > 1_048_576 || frame.samples % context.channels != 0 {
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
        // Optional entry points: a module older than this build must degrade
        // with an explicit message instead of failing to load.
        let audio_decode_fn = unsafe {
            library
                .get::<abi::AudioDecodeFn>(b"sion_audio_decode_v1\0")
                .ok()
                .map(|symbol| *symbol)
        };
        let audio_encode_fn = unsafe {
            library
                .get::<abi::AudioEncodeFn>(b"sion_audio_encode_v1\0")
                .ok()
                .map(|symbol| *symbol)
        };
        let remux_fn = unsafe {
            library
                .get::<abi::RemuxFn>(b"sion_video_remux_v1\0")
                .ok()
                .map(|symbol| *symbol)
        };
        let encoders_fn = unsafe {
            library
                .get::<abi::EncodersFn>(b"sion_video_encoders_v1\0")
                .ok()
                .map(|symbol| *symbol)
        };
        let encode_fn = unsafe {
            library
                .get::<abi::EncodeFn>(b"sion_video_encode_v1\0")
                .ok()
                .map(|symbol| *symbol)
        };
        let meme_fn = unsafe {
            library
                .get::<abi::MemeFn>(b"sion_video_meme_v1\0")
                .ok()
                .map(|symbol| *symbol)
        };
        let cameras_fn = unsafe {
            library
                .get::<abi::CamerasFn>(b"sion_video_cameras_v1\0")
                .ok()
                .map(|symbol| *symbol)
        };
        let camera_fn = unsafe {
            library
                .get::<abi::CameraFn>(b"sion_video_camera_v1\0")
                .ok()
                .map(|symbol| *symbol)
        };
        let versions_fn = unsafe {
            library
                .get::<abi::VersionsFn>(b"sion_video_versions_v1\0")
                .ok()
                .map(|symbol| *symbol)
        };
        Ok(Self {
            _library: library,
            info_fn,
            video_fn,
            video_vfr_fn,
            audio_fn,
            audio_decode_fn,
            audio_encode_fn,
            remux_fn,
            encoders_fn,
            encode_fn,
            meme_fn,
            cameras_fn,
            camera_fn,
            versions_fn,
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
            channels: 2,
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
            channels: 2,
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
    /// Bounded PCM decode: `max_ms` is mandatory, `channels` is 1 or 2 and
    /// `rate` is the requested output rate (48 kHz for application sounds).
    pub fn decode_audio<F: FnMut(&[i16], u64) -> bool>(
        &self,
        path: &Path,
        offset_ms: u64,
        max_ms: u32,
        channels: u32,
        rate: u32,
        stopped: &AtomicBool,
        function: F,
    ) -> Result<()> {
        let decode = self
            .audio_decode_fn
            .context("Native module does not support bounded audio decoding")?;
        anyhow::ensure!(channels == 1 || channels == 2, "Unsupported channel count");
        let path = local_path(path)?;
        let mut context = Callback {
            stopped,
            function,
            invalid: false,
            channels: channels as usize,
        };
        let mut error = [0; 2048];
        let result = unsafe {
            decode(
                path.as_ptr(),
                offset_ms,
                max_ms,
                channels,
                rate,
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
    /// Cut and encode the audio stream to Ogg/Opus. The module writes a
    /// sibling temporary file and renames it only after a complete trailer.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_audio(
        &self,
        input: &Path,
        output: &Path,
        codec: &str,
        bitrate_kbps: u32,
        start_ms: u64,
        duration_ms: u64,
        stopped: &AtomicBool,
    ) -> Result<()> {
        let encode = self
            .audio_encode_fn
            .context("Native module does not support audio encoding")?;
        let input = local_path(input)?;
        let output = local_path_for_write(output)?;
        let codec = CString::new(codec)?;
        // The encode ABI has no callback; the cancel pointer carries the same
        // `Callback` context as the decode entry points.
        let mut context: Callback<'_, fn(&[i16], u64) -> bool> = Callback {
            stopped,
            function: never_used,
            invalid: false,
            channels: 2,
        };
        let mut error = [0; 2048];
        let result = unsafe {
            encode(
                input.as_ptr(),
                output.as_ptr(),
                codec.as_ptr(),
                bitrate_kbps,
                start_ms,
                duration_ms,
                cancel::<fn(&[i16], u64) -> bool>,
                (&mut context as *mut Callback<'_, fn(&[i16], u64) -> bool>).cast(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        anyhow::ensure!(!context.invalid, "Invalid audio cancel response");
        if stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        check(result, &error)
    }
    /// Stream-copy remux with an optional cut and progress. MP4 re-encodes a
    /// non-AAC audio track to AAC; MKV copies it. The module publishes the
    /// output through a sibling temporary file and a rename.
    #[allow(clippy::too_many_arguments)]
    pub fn remux(
        &self,
        video: &Path,
        audio: Option<&Path>,
        start_ms: u64,
        end_ms: u64,
        container: &str,
        output: &Path,
        stopped: &AtomicBool,
        progress: impl FnMut(u64, u64),
    ) -> Result<()> {
        let remux = self
            .remux_fn
            .context("Native module does not support media remuxing")?;
        let video = local_path(video)?;
        let audio = audio.map(local_path).transpose()?;
        let container = CString::new(container)?;
        let output = local_path_for_write(output)?;
        let mut context = RemuxCallback {
            stopped,
            progress: Box::new(progress),
            invalid: false,
        };
        let mut error = [0; 2048];
        let result = unsafe {
            remux(
                video.as_ptr(),
                audio
                    .as_ref()
                    .map_or(std::ptr::null(), |path| path.as_ptr()),
                start_ms,
                end_ms,
                container.as_ptr(),
                output.as_ptr(),
                remux_progress,
                (&mut context as *mut RemuxCallback<'_>).cast(),
                remux_cancel,
                (&mut context as *mut RemuxCallback<'_>).cast(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        anyhow::ensure!(!context.invalid, "Invalid remux callback response");
        if stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        check(result, &error)
    }
    /// Encoders the loaded module can actually open here, as JSON with a
    /// `usable` flag per entry. Replaces the former external `ffmpeg -encoders`
    /// probe and its trial runs.
    pub fn encoders(&self) -> Result<serde_json::Value> {
        let encoders = self
            .encoders_fn
            .context("Native module does not list video encoders")?;
        let mut buffer = vec![0u8; 16 * 1024];
        let mut error = [0; 2048];
        let result = unsafe {
            encoders(
                buffer.as_mut_ptr(),
                buffer.len(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        check(result, &error)?;
        let size = buffer
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(buffer.len());
        Ok(serde_json::from_slice(&buffer[..size])?)
    }
    /// FFmpeg versions the module actually loaded, read from the libraries
    /// themselves (not from what the build machine had). `sion_video_check_v1`
    /// refuses a module whose runtime major versions differ from its SDK, so
    /// these numbers describe the only FFmpeg the client uses. ELF `dlsym` on
    /// the module handle also searches its dependencies; Windows
    /// `GetProcAddress` does not, so `sion_video_versions_v1` is the fallback.
    fn linked_versions(&self) -> serde_json::Value {
        let read = |name: &[u8]| -> Option<String> {
            // SAFETY: every FFmpeg library exports `unsigned av*_version(void)`.
            // `get` resolves it in the module's own dependency scope and the
            // retained handle keeps those libraries alive for the call.
            let function = unsafe {
                self._library
                    .get::<unsafe extern "C" fn() -> u32>(name)
                    .ok()?
            };
            let value = unsafe { function() };
            Some(format!(
                "{}.{}.{}",
                value >> 16,
                (value >> 8) & 0xff,
                value & 0xff
            ))
        };
        let mut versions = serde_json::json!({
            "avcodec": read(b"avcodec_version\0"),
            "avformat": read(b"avformat_version\0"),
            "avdevice": read(b"avdevice_version\0"),
        });
        if versions["avcodec"].is_null()
            && versions["avformat"].is_null()
            && versions["avdevice"].is_null()
            && let Some(module_versions) = self.module_versions()
        {
            versions = module_versions;
        }
        versions
    }

    fn module_versions(&self) -> Option<serde_json::Value> {
        let function = self.versions_fn?;
        let mut json = [0u8; 4096];
        let mut error = [0u8; 2048];
        let code = unsafe { function(json.as_mut_ptr(), json.len(), error.as_mut_ptr(), error.len()) };
        if code != 0 {
            return None;
        }
        let size = json.iter().position(|byte| *byte == 0).unwrap_or(json.len());
        serde_json::from_slice(&json[..size]).ok()
    }

    /// Read-only view of the FFmpeg versions the module really linked.
    pub fn libraries(&self) -> serde_json::Value {
        self.linked_versions()
    }
    /// Bounded software conversion with a cut and progress, in the module.
    /// `max_side`/`max_fps` of zero keep the source size and cadence; the
    /// container follows `output`'s extension. The module publishes the file
    /// through a sibling temporary file and a rename.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &self,
        input: &Path,
        output: &Path,
        video_codec: &str,
        bitrate_kbps: u32,
        max_side: u32,
        max_fps: u32,
        start_ms: u64,
        duration_ms: u64,
        audio_codec: &str,
        audio_kbps: u32,
        stopped: &AtomicBool,
        progress: impl FnMut(u64, u64),
    ) -> Result<()> {
        let encode = self
            .encode_fn
            .context("Native module does not support video conversion")?;
        let input = local_path(input)?;
        let output = local_path_for_write(output)?;
        let video_codec = CString::new(video_codec)?;
        let audio_codec = CString::new(audio_codec)?;
        let mut context = RemuxCallback {
            stopped,
            progress: Box::new(progress),
            invalid: false,
        };
        let mut error = [0; 2048];
        let result = unsafe {
            encode(
                input.as_ptr(),
                output.as_ptr(),
                video_codec.as_ptr(),
                bitrate_kbps,
                max_side,
                max_fps,
                start_ms,
                duration_ms,
                audio_codec.as_ptr(),
                audio_kbps,
                remux_progress,
                (&mut context as *mut RemuxCallback<'_>).cast(),
                remux_cancel,
                (&mut context as *mut RemuxCallback<'_>).cast(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        anyhow::ensure!(!context.invalid, "Invalid conversion callback response");
        if stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        check(result, &error)
    }
    /// Cameras the module can capture from, as `[{id,label,front}]`. Linux
    /// keeps the sysfs + `VIDIOC_QUERYCAP` filter (the UVC metadata node is
    /// skipped); Windows lists dshow sources. Listing never opens the camera.
    pub fn cameras(&self) -> Result<serde_json::Value> {
        let cameras = self
            .cameras_fn
            .context("Native module does not list cameras")?;
        let mut buffer = vec![0u8; 64 * 1024];
        let mut error = [0u8; 2048];
        let result = unsafe {
            cameras(
                buffer.as_mut_ptr(),
                buffer.len(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        check(result, &error)?;
        let size = buffer
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(buffer.len());
        anyhow::ensure!(size > 0, "Empty camera list");
        Ok(serde_json::from_slice(&buffer[..size])?)
    }

    /// Live capture: the module opens the device (v4l2/dshow), decodes and
    /// letterboxes into 1280×720 at 30 fps, and calls `function` with one
    /// contiguous I420 frame at a time until it returns false or `stopped` is
    /// set. A disconnected camera surfaces as a short error.
    pub fn camera<F: FnMut(Camera<'_>) -> bool>(
        &self,
        device: &str,
        options: &serde_json::Value,
        stopped: &AtomicBool,
        function: F,
    ) -> Result<()> {
        let camera = self
            .camera_fn
            .context("Native module does not capture cameras")?;
        let device = CString::new(device)?;
        let options = CString::new(options.to_string())?;
        let mut context = CameraCallbackCtx {
            stopped,
            function,
            invalid: false,
        };
        let mut error = [0u8; 2048];
        let result = unsafe {
            camera(
                device.as_ptr(),
                options.as_ptr(),
                camera_callback::<F>,
                (&mut context as *mut CameraCallbackCtx<'_, F>).cast(),
                camera_cancel::<F>,
                (&mut context as *mut CameraCallbackCtx<'_, F>).cast(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        anyhow::ensure!(!context.invalid, "Invalid camera callback response");
        if stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        check(result, &error)
    }
    pub fn supports_vfr(&self) -> bool {
        self.video_vfr_fn.is_some()
    }

    /// Prepares a meme inside the module: bounded GIF with binary alpha or a
    /// bounded MP4, plus a WebP/JPEG thumbnail. `options` carries the caller's
    /// policy (`start_ms`, `duration_ms`, `max_side`, `max_bytes`,
    /// `max_duration_ms`); the returned JSON keeps the former `PreparedMeme`
    /// contract. A cancellation surfaces as an error with no output.
    #[allow(clippy::too_many_arguments)]
    pub fn meme(
        &self,
        input: &Path,
        directory: &Path,
        options: &serde_json::Value,
        stopped: &AtomicBool,
        progress: impl FnMut(u64, u64),
    ) -> Result<serde_json::Value> {
        let meme = self
            .meme_fn
            .context("Native module does not prepare memes")?;
        let input = local_path(input)?;
        let directory = local_directory(directory)?;
        let options = CString::new(options.to_string())?;
        let mut context = RemuxCallback {
            stopped,
            progress: Box::new(progress),
            invalid: false,
        };
        let mut buffer = vec![0u8; 64 * 1024];
        let mut error = [0; 2048];
        let result = unsafe {
            meme(
                input.as_ptr(),
                directory.as_ptr(),
                options.as_ptr(),
                buffer.as_mut_ptr(),
                buffer.len(),
                remux_progress,
                (&mut context as *mut RemuxCallback<'_>).cast(),
                remux_cancel,
                (&mut context as *mut RemuxCallback<'_>).cast(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        anyhow::ensure!(!context.invalid, "Invalid meme callback response");
        if stopped.load(Ordering::Acquire) {
            anyhow::bail!("Génération annulée");
        }
        check(result, &error)?;
        let size = buffer
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(buffer.len());
        anyhow::ensure!(size > 0, "Empty meme response");
        Ok(serde_json::from_slice(&buffer[..size])?)
    }
}

pub fn available() -> Option<Arc<Decoder>> {
    static DECODER: LazyLock<Option<Arc<Decoder>>> = LazyLock::new(|| {
        // There is no external-decoder fallback: other platforms surface the
        // explicit `native_video_module_required` error until ported.
        if !supported() {
            return None;
        }
        let root = std::env::current_exe().ok()?.parent()?.to_owned();
        let path = module_path(&root);
        if !path.is_file() {
            return None;
        }
        match Decoder::load(&path) {
            Ok(decoder) => {
                log::info!("Lecture média intégrée activée");
                Some(Arc::new(decoder))
            }
            Err(error) => {
                log::warn!("Module vidéo indisponible : lecture média impossible ({error:#})");
                None
            }
        }
    });
    DECODER.clone()
}

fn supported() -> bool {
    cfg!(all(target_os = "linux", target_env = "gnu")) || cfg!(target_os = "windows")
}

#[cfg(not(test))]
fn module_path(root: &std::path::Path) -> std::path::PathBuf {
    // The package puts the static module in sion-gpui-libs: it comes first.
    // A portable Windows install may keep it beside the executable instead,
    // but a leftover `sion_video.dll` there (an old MSVC build linked to
    // FFmpeg DLLs, in a cargo `target/release`) must never shadow the
    // packaged one: it failed with "module not found" (os error 126).
    let packaged = root.join("sion-gpui-libs").join(MODULE_FILE);
    #[cfg(target_os = "windows")]
    if !packaged.is_file() {
        let beside = root.join(MODULE_FILE);
        if beside.is_file() {
            return beside;
        }
    }
    packaged
}

#[cfg(test)]
fn module_path(root: &std::path::Path) -> std::path::PathBuf {
    // `run-gpui.sh` builds the module next to the application binary
    // (`target/debug/sion-gpui-libs`). The test binary lives below it:
    // `target/debug/deps` with the classic cargo layout, or
    // `target/debug/build/sion-gpui/<hash>/out` since cargo 1.100. Tests must
    // load the same native module as the app, never an external program.
    let local = root.join("sion-gpui-libs").join(MODULE_FILE);
    root.ancestors()
        .take(5)
        .map(|dir| dir.join("sion-gpui-libs").join(MODULE_FILE))
        .find(|path| path.is_file())
        .unwrap_or(local)
}

/// Read-only state of the built-in media module, for the Settings page and the
/// diagnostic inventory: the same `sion_video_check_v1` gate as playback, the
/// FFmpeg versions it links, and the encoders it can actually open. There is
/// no path to configure and no external program involved.
///
/// Cached: the module and its encoder set cannot change while the process
/// runs, and probing every policy encoder costs an encoder open each.
pub fn status() -> serde_json::Value {
    static STATUS: LazyLock<serde_json::Value> = LazyLock::new(module_status);
    STATUS.clone()
}

fn module_status() -> serde_json::Value {
    let path = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(module_path))
        .unwrap_or_default();
    let display = path.display().to_string();
    let Some(decoder) = available() else {
        let error = if !supported() {
            "The native media module is built for Linux GNU and Windows only".to_owned()
        } else if !path.is_file() {
            format!("Module file not found: {display}")
        } else {
            Decoder::load(&path)
                .err()
                .map(|error| format!("{error:#}"))
                .unwrap_or_else(|| "Native module unavailable".into())
        };
        return serde_json::json!({"path":display,"ok":false,"error":error});
    };
    let encoders = decoder
        .encoders()
        .unwrap_or_else(|error| serde_json::json!({"error":format!("{error:#}")}));
    serde_json::json!({
        "path": display,
        "ok": true,
        "error": null,
        "libraries": decoder.libraries(),
        "video": encoders["video"].clone(),
        "audio": encoders["audio"].clone(),
        "hardware": encoders["hardware"].clone(),
        "encoders_error": encoders["error"].clone(),
    })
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
        blur: if arguments.iter().any(|a| a == "--video-blur") { 12 } else { 0 },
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

#[cfg(test)]
mod audio_tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn wav(path: &Path, rate: u32, channels: u16, seconds: f64) {
        let frames = (f64::from(rate) * seconds).round() as usize;
        let data = (frames * usize::from(channels) * 2) as u32;
        let mut bytes = Vec::with_capacity(44 + data as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&channels.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
        bytes.extend_from_slice(&(channels * 2).to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data.to_le_bytes());
        for index in 0..frames {
            let time = index as f64 / f64::from(rate);
            for amplitude in [0.5f64, 0.25].into_iter().take(usize::from(channels)) {
                let value =
                    (amplitude * (2. * std::f64::consts::PI * 440. * time).sin() * 32767.) as i16;
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn bounded_pcm_and_opus_use_the_native_module_only() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("tone.wav");
        // 2 s, 44.1 kHz stereo: exercises resampling, not a pass-through.
        wav(&source, 44_100, 2, 2.);
        let module = available().expect("le module vidéo natif doit être construit pour ce test");
        let stopped = AtomicBool::new(false);
        let mut stereo = Vec::new();
        module
            .decode_audio(&source, 0, 1_000, 2, 48_000, &stopped, |samples, _| {
                stereo.extend_from_slice(samples);
                true
            })
            .unwrap();
        assert!(
            stereo.len().abs_diff(96_000) <= 48,
            "PCM stéréo borné : {} échantillons",
            stereo.len()
        );
        let mut mono = Vec::new();
        module
            .decode_audio(&source, 0, 500, 1, 48_000, &stopped, |samples, _| {
                mono.extend_from_slice(samples);
                true
            })
            .unwrap();
        assert!(
            mono.len().abs_diff(24_000) <= 48,
            "PCM mono borné : {} échantillons",
            mono.len()
        );
        let target = directory.path().join("tone.ogg");
        module
            .encode_audio(&source, &target, "opus", 64, 0, 1_000, &stopped)
            .unwrap();
        let bytes = std::fs::read(&target).unwrap();
        assert_eq!(&bytes[..4], b"OggS");
        let info = module.info(&target).unwrap();
        assert_eq!(info.audio, 1);
        assert!(
            info.duration_ms.abs_diff(1_007) <= 50,
            "durée Opus : {} ms",
            info.duration_ms
        );
    }
}

#[cfg(test)]
mod encode_tests {
    use super::*;

    fn fixtures() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/sion-video/tests/fixtures")
    }

    #[test]
    fn conversion_lists_usable_encoders_and_encodes_through_the_native_module() {
        let module = available().expect("le module vidéo natif doit être construit pour ce test");
        let listing = module.encoders().unwrap();
        let usable = |kind: &str| {
            listing[kind]
                .as_array()
                .unwrap()
                .iter()
                .filter(|entry| entry["usable"] == true)
                .filter_map(|entry| entry["name"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let video = usable("video");
        assert!(video.contains(&"libsvtav1".to_owned()), "{listing}");
        assert!(usable("audio").contains(&"aac".to_owned()), "{listing}");
        assert_eq!(listing["hardware"]["supported"], false);

        let directory = tempfile::tempdir().unwrap();
        let stopped = AtomicBool::new(false);
        let target = directory.path().join("converted.mp4");
        let mut progress = Vec::new();
        module
            .encode(
                &fixtures().join("fixture-av-320x240.mp4"),
                &target,
                "libsvtav1",
                500,
                160,
                12,
                0,
                0,
                "aac",
                64,
                &stopped,
                |done, total| progress.push((done, total)),
            )
            .unwrap();
        let info = module.info(&target).unwrap();
        assert_eq!((info.width, info.height), (160, 120));
        assert_eq!(info.audio, 1);
        assert!(
            info.duration_ms.abs_diff(2_000) <= 100,
            "durée convertie : {} ms",
            info.duration_ms
        );
        assert!(
            progress.iter().any(|(_, total)| *total == 2_000_000),
            "progression : {progress:?}"
        );
        // The output really plays through the same module.
        let mut frames = 0u32;
        module
            .video(
                &target,
                abi::Options {
                    offset_ms: 0,
                    max_width: 160,
                    max_height: 120,
                    fps: 12,
                    blur: 0,
                    looping: 0,
                },
                &stopped,
                |_| {
                    frames += 1;
                    frames < 6
                },
            )
            .unwrap();
        assert_eq!(frames, 6);
    }
}

#[cfg(test)]
mod remux_tests {
    use super::*;

    fn fixtures() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/sion-video/tests/fixtures")
    }

    #[test]
    fn remux_joins_and_cuts_through_the_native_module() {
        let module = available().expect("le module vidéo natif doit être construit pour ce test");
        let fixtures = fixtures();
        let directory = tempfile::tempdir().unwrap();
        let stopped = AtomicBool::new(false);
        let joined = directory.path().join("joined.mkv");
        module
            .remux(
                &fixtures.join("fixture-video-h264.mp4"),
                Some(&fixtures.join("fixture-audio-aac.m4a")),
                0,
                0,
                "mkv",
                &joined,
                &stopped,
                |_, _| {},
            )
            .unwrap();
        let info = module.info(&joined).unwrap();
        assert_eq!((info.width, info.height), (320, 180));
        assert_eq!(info.audio, 1);
        assert!(info.duration_ms.abs_diff(6_000) <= 100);

        let cut = directory.path().join("cut.mp4");
        let mut progress = Vec::new();
        module
            .remux(
                &fixtures.join("fixture-video-h264-short-gop.mp4"),
                Some(&fixtures.join("fixture-audio-aac.m4a")),
                1_500,
                4_000,
                "mp4",
                &cut,
                &stopped,
                |done, total| progress.push((done, total)),
            )
            .unwrap();
        let info = module.info(&cut).unwrap();
        assert_eq!(info.audio, 1);
        assert!(
            info.duration_ms.abs_diff(2_500) <= 100,
            "durée découpée : {} ms",
            info.duration_ms
        );
        assert!(
            progress.iter().any(|(_, total)| *total == 2_500_000),
            "progression : {progress:?}"
        );
        assert!(progress.last().is_some_and(|(done, _)| *done == 2_500_000));
    }
}

#[cfg(test)]
mod camera_tests {
    use super::*;

    #[test]
    fn camera_listing_and_the_missing_device_error_go_through_the_native_module() {
        assert_eq!(
            (abi::CAMERA_WIDTH, abi::CAMERA_HEIGHT, abi::CAMERA_FPS),
            (1280, 720, 30)
        );
        let module = available().expect("le module vidéo natif doit être construit pour ce test");
        let listing = module.cameras().unwrap();
        let devices = listing
            .as_array()
            .unwrap_or_else(|| panic!("liste de caméras non tableau : {listing}"));
        for device in devices {
            assert!(
                device["id"].as_str().is_some_and(|id| !id.is_empty()),
                "{device}"
            );
            assert!(
                device["label"]
                    .as_str()
                    .is_some_and(|label| !label.is_empty()),
                "{device}"
            );
            assert!(device["front"].is_boolean(), "{device}");
        }
        // The camera must never be opened for the list: on a machine without
        // a webcam the list is legitimately empty.
        if let Some(id) = std::env::var_os("SION_CAMERA_TEST_DEVICE") {
            assert!(
                devices
                    .iter()
                    .any(|device| device["id"].as_str() == Some(id.to_str().unwrap_or_default())),
                "caméra {id:?} absente de {listing}"
            );
        }
        #[cfg(target_os = "linux")]
        {
            let stopped = AtomicBool::new(false);
            let error = module
                .camera("/dev/video99", &serde_json::json!({}), &stopped, |_| true)
                .unwrap_err();
            let message = error.to_string();
            assert!(!message.is_empty());
            assert!(message.chars().count() < 400, "{message}");
        }
    }
}

#[cfg(test)]
mod meme_tests {
    use super::*;

    fn fixtures() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/sion-video/tests/fixtures")
    }

    #[test]
    fn transparent_gif_and_bounded_video_prepare_through_the_native_module() {
        let module = available().expect("le module vidéo natif doit être construit pour ce test");
        let directory = tempfile::tempdir().unwrap();
        let stopped = AtomicBool::new(false);
        // Transparent GIF: binary alpha kept, animation kept, GIF preferred.
        let gif = module
            .meme(
                &fixtures().join("meme-transparent.gif"),
                directory.path(),
                &serde_json::json!({
                    "start_ms": 0,
                    "duration_ms": 1_000,
                    "max_side": abi::MEME_MAX_SIDE,
                    "max_bytes": abi::MEME_MAX_BYTES,
                    "max_duration_ms": abi::MEME_MAX_DURATION_MS,
                }),
                &stopped,
                |_, _| {},
            )
            .unwrap();
        assert_eq!(gif["mime"], "image/gif");
        assert!(gif["duree_ms"].as_u64().unwrap() >= 900);
        assert!(Path::new(gif["video"].as_str().unwrap()).is_file());
        assert_eq!(gif["apercu_mime"], "image/webp");
        assert!(Path::new(gif["apercu"].as_str().unwrap()).is_file());
        // The prepared GIF really plays through the same module: the corner
        // stays transparent and the opaque patch stays opaque.
        let mut alpha = Vec::new();
        module
            .video(
                Path::new(gif["video"].as_str().unwrap()),
                abi::Options {
                    offset_ms: 0,
                    max_width: 64,
                    max_height: 64,
                    fps: 0,
                    blur: 0,
                    looping: 0,
                },
                &stopped,
                |frame| {
                    if alpha.is_empty() {
                        alpha.push(frame.bytes[3]);
                        alpha.push(frame.bytes[(15 * 64 + 15) * 4 + 3]);
                    }
                    false
                },
            )
            .unwrap();
        assert_eq!(alpha, vec![0, 255], "alpha du GIF préparé");

        // Video source: clamped to 10 s, bounded to 480 px and 3 MiB, with a
        // thumbnail, and the source range is honoured.
        let video = module
            .meme(
                &fixtures().join("meme-12s.mkv"),
                directory.path(),
                &serde_json::json!({ "start_ms": 1_000, "duration_ms": 60_000 }),
                &stopped,
                |_, _| {},
            )
            .unwrap();
        assert_eq!(video["mime"], "video/mp4");
        assert_eq!(
            (video["largeur"].as_u64(), video["hauteur"].as_u64()),
            (Some(480), Some(270))
        );
        assert!((9_500..=10_100).contains(&video["duree_ms"].as_u64().unwrap()));
        assert!(video["taille"].as_u64().unwrap() <= abi::MEME_MAX_BYTES);
        assert!(Path::new(video["apercu"].as_str().unwrap()).is_file());
        let mut frames = 0u32;
        module
            .video(
                Path::new(video["video"].as_str().unwrap()),
                abi::Options {
                    offset_ms: 0,
                    max_width: 160,
                    max_height: 120,
                    fps: 12,
                    blur: 0,
                    looping: 0,
                },
                &stopped,
                |_| {
                    frames += 1;
                    frames < 6
                },
            )
            .unwrap();
        assert_eq!(frames, 6);
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;

    /// The Settings card reads the module itself: `check_v1` state, the FFmpeg
    /// versions actually linked, and usable encoders. It must describe the
    /// loaded module, never a program.
    #[test]
    fn module_status_reports_the_loaded_libraries_and_encoders() {
        let status = status();
        assert_eq!(status["ok"], true, "{status}");
        assert!(
            status["path"]
                .as_str()
                .is_some_and(|p| p.ends_with(MODULE_FILE)),
            "{status}"
        );
        for library in ["avcodec", "avformat", "avdevice"] {
            let version = status["libraries"][library].as_str().unwrap_or_default();
            let parts = version.split('.').collect::<Vec<_>>();
            assert_eq!(parts.len(), 3, "{library}: {status}");
            assert!(
                parts.iter().all(|part| part.parse::<u32>().is_ok()),
                "{library}: {status}"
            );
        }
        let usable = ["video", "audio"]
            .iter()
            .flat_map(|kind| status[kind].as_array().into_iter().flatten())
            .filter(|entry| entry["usable"] == true)
            .count();
        assert!(usable > 0, "{status}");
    }
}
