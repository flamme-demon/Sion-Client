//! Camera listing and capture for the versioned C ABI.
//!
//! Replaces the external `ffmpeg` camera pipeline without changing what the
//! caller receives:
//!
//! * Linux listing keeps the sysfs + `VIDIOC_QUERYCAP` enumeration used by the
//!   Tauri client: a UVC webcam exposes a metadata node next to its capture
//!   node and `avdevice_list_input_sources` returns both, so the module filters
//!   on the capture capability bits instead. The camera is never opened for the
//!   list.
//! * Windows listing goes through `avdevice_list_input_sources` on the `dshow`
//!   input device (the friendly name as label, the device name as id), keeping
//!   video sources only: dshow reports microphones in the same listing.
//! * `capture` opens the `v4l2` (Linux) or `dshow` (Windows) input device with
//!   the caller's device-side options, decodes, letterboxes into 1280×720 at
//!   30 fps with `fps/scale/pad/format=yuv420p`, and hands one contiguous I420
//!   frame per callback. The geometry is shared through `abi.rs`
//!   (`CAMERA_WIDTH`/`CAMERA_HEIGHT`/`CAMERA_FPS`).
//!
//! Cancellation is a caller flag polled before every blocking read; a
//! disconnected camera makes the read fail and the function returns a short
//! error, never a panic (`lib.rs` wraps the call in `catch_unwind`).
use crate::abi::*;
use anyhow::{Context, Result};
use ffmpeg_next as ffmpeg;
use std::ffi::c_void;
#[cfg(target_os = "windows")]
use std::ffi::CStr;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraDevice {
    pub id: String,
    pub label: String,
    pub front: bool,
}

impl CameraDevice {
    pub fn into_json(self) -> serde_json::Value {
        serde_json::json!({ "id": self.id, "label": self.label, "front": self.front })
    }
}

/// Device-side capture options, taken from the options JSON. All keys are
/// optional: defaults are the device's own mode.
#[derive(Default, Debug, PartialEq, Eq)]
struct Options {
    input_format: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    fps: Option<String>,
}

impl Options {
    fn from_json(bytes: &[u8]) -> Result<Self> {
        if bytes.is_empty() {
            return Ok(Self::default());
        }
        let value: serde_json::Value =
            serde_json::from_slice(bytes).context("Invalid camera options JSON")?;
        anyhow::ensure!(value.is_object(), "Camera options must be a JSON object");
        let text = |key: &str| -> Result<Option<String>> {
            let Some(value) = value.get(key) else {
                return Ok(None);
            };
            let text = value
                .as_str()
                .with_context(|| format!("Camera option {key} must be a string"))?;
            anyhow::ensure!(
                !text.is_empty() && text.len() <= 64,
                "Camera option {key} is out of bounds"
            );
            anyhow::ensure!(
                text.bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'.'),
                "Camera option {key} contains unsupported characters"
            );
            Ok(Some(text.to_owned()))
        };
        let number = |key: &str| -> Result<Option<u32>> {
            let Some(value) = value.get(key) else {
                return Ok(None);
            };
            let number = value
                .as_u64()
                .with_context(|| format!("Camera option {key} must be a positive integer"))?;
            Ok(Some(u32::try_from(number).context("Camera option out of range")?))
        };
        let fps = match value.get("fps") {
            Some(fps) => {
                let number = fps
                    .as_f64()
                    .context("Camera option fps must be a number")?;
                anyhow::ensure!(
                    (1.0..=120.0).contains(&number),
                    "Camera fps is out of bounds"
                );
                Some(format!("{number}"))
            }
            None => None,
        };
        let options = Self {
            input_format: text("input_format")?,
            width: number("width")?,
            height: number("height")?,
            fps,
        };
        match (options.width, options.height) {
            (Some(width), Some(height)) => anyhow::ensure!(
                (2..=8192).contains(&width) && (2..=8192).contains(&height),
                "Camera dimensions are out of bounds"
            ),
            (None, None) => {}
            _ => anyhow::bail!("Camera width and height must be provided together"),
        }
        Ok(options)
    }
}

/// `V4L2_CAP_VIDEO_CAPTURE` (0x1) or `V4L2_CAP_VIDEO_CAPTURE_MPLANE` (0x1000)
/// set in the effective capability bits: the exact filter the Tauri client
/// applies so the metadata node of a UVC webcam is skipped.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_capture_node(caps: u32, device_caps: u32) -> bool {
    let bits = if caps & 0x8000_0000 != 0 {
        device_caps
    } else {
        caps
    };
    bits & (1 | 0x1000) != 0
}

#[cfg(target_os = "linux")]
pub fn list() -> Result<Vec<CameraDevice>> {
    use std::os::fd::AsRawFd;
    #[repr(C)]
    struct Caps {
        driver: [u8; 16],
        card: [u8; 32],
        bus: [u8; 32],
        version: u32,
        caps: u32,
        device_caps: u32,
        reserved: [u32; 3],
    }
    unsafe extern "C" {
        fn ioctl(fd: std::os::raw::c_int, request: std::os::raw::c_ulong, ...)
            -> std::os::raw::c_int;
    }
    let mut result = Vec::new();
    let Ok(entries) = std::fs::read_dir("/sys/class/video4linux") else {
        return Ok(result);
    };
    for entry in entries.flatten() {
        let id = format!("/dev/{}", entry.file_name().to_string_lossy());
        let Ok(file) = std::fs::File::open(&id) else {
            continue;
        };
        let mut caps = Caps {
            driver: [0; 16],
            card: [0; 32],
            bus: [0; 32],
            version: 0,
            caps: 0,
            device_caps: 0,
            reserved: [0; 3],
        };
        // VIDIOC_QUERYCAP reads metadata only and never starts a stream.
        // SAFETY: `caps` is the #[repr(C)] V4L2 structure for this request and
        // the descriptor stays open during the call.
        if unsafe { ioctl(file.as_raw_fd(), 0x8068_5600, &mut caps) } < 0 {
            continue;
        }
        if !is_capture_node(caps.caps, caps.device_caps) {
            continue;
        }
        let label = std::fs::read_to_string(entry.path().join("name"))
            .unwrap_or_else(|_| id.clone())
            .trim()
            .to_owned();
        result.push(CameraDevice {
            id,
            label,
            front: false,
        });
    }
    result.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(result)
}

#[cfg(target_os = "windows")]
pub fn list() -> Result<Vec<CameraDevice>> {
    crate::decode::initialize()?;
    ffmpeg::device::register_all();
    let name = std::ffi::CString::new("dshow")?;
    let device = unsafe { ffmpeg::ffi::av_find_input_format(name.as_ptr()) };
    anyhow::ensure!(
        !device.is_null(),
        "The dshow input device is unavailable in this FFmpeg build"
    );
    let mut list: *mut ffmpeg::ffi::AVDeviceInfoList = std::ptr::null_mut();
    // SAFETY: the input format comes from av_find_input_format, the list is
    // allocated by FFmpeg and freed below before returning.
    let code = unsafe {
        ffmpeg::ffi::avdevice_list_input_sources(
            device,
            std::ptr::null(),
            std::ptr::null_mut(),
            &mut list,
        )
    };
    // dshow répond AVERROR(EIO) quand aucun périphérique vidéo n'existe
    // (« Could not enumerate video devices (or none found) ») : une machine
    // sans webcam a une liste vide, pas une erreur.
    // AVERROR(EIO) : EIO vaut 5 dans le CRT Windows comme en POSIX.
    if code == -5 {
        if !list.is_null() {
            // SAFETY: liste allouée par FFmpeg, libérée une seule fois.
            unsafe { ffmpeg::ffi::avdevice_free_list_devices(&mut list) };
        }
        return Ok(Vec::new());
    }
    anyhow::ensure!(
        code >= 0 && !list.is_null(),
        "Could not list camera sources ({code})"
    );
    let mut result = Vec::new();
    // SAFETY: FFmpeg filled `list` with `nb_devices` owned AVDeviceInfo
    // pointers, valid until avdevice_free_list_devices.
    unsafe {
        for index in 0..(*list).nb_devices.max(0) as usize {
            let info = *(*list).devices.add(index);
            if info.is_null() || (*info).device_name.is_null() {
                continue;
            }
            let id = CStr::from_ptr((*info).device_name)
                .to_string_lossy()
                .into_owned();
            let label = if (*info).device_description.is_null() {
                String::new()
            } else {
                CStr::from_ptr((*info).device_description)
                    .to_string_lossy()
                    .into_owned()
            };
            if id.is_empty() {
                continue;
            }
            // dshow lists capture *and* playback endpoints in the same call:
            // Wine's C920 entry came with six microphones, and this FFmpeg
            // build reports no media types. Fall back to the DirectShow device
            // category encoded in dshow's `@device_cm_{GUID}\name` id — video
            // capture is CLSID_VideoInputDeviceCategory, audio capture is not.
            const VIDEO_CATEGORY: &str = "860bb310-5d01-11d0-bd3b-00a0c911ce86";
            let video = if (*info).nb_media_types > 0 {
                (0..(*info).nb_media_types as usize).any(|index| {
                    *(*info).media_types.add(index)
                        == ffmpeg::ffi::AVMediaType::AVMEDIA_TYPE_VIDEO
                })
            } else if id.to_ascii_lowercase().starts_with("@device_cm_{") {
                id.to_ascii_lowercase().contains(VIDEO_CATEGORY)
            } else {
                true
            };
            if !video {
                continue;
            }
            let label = if label.trim().is_empty() {
                id.clone()
            } else {
                label
            };
            result.push(CameraDevice {
                id,
                label,
                front: false,
            });
        }
        ffmpeg::ffi::avdevice_free_list_devices(&mut list);
    }
    // Keep a deterministic order: FFmpeg's enumeration order is driver
    // dependent and the caller stores the id, never the index.
    result.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.id.cmp(&b.id)));
    Ok(result)
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn list() -> Result<Vec<CameraDevice>> {
    anyhow::bail!("Camera enumeration is not implemented on this platform")
}

fn input_format() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "dshow"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "v4l2"
    }
}

fn device_url(device: &str) -> String {
    #[cfg(target_os = "windows")]
    {
        if device.starts_with("video=") {
            device.to_owned()
        } else {
            format!("video={device}")
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        device.to_owned()
    }
}

fn camera_graph(frame: &ffmpeg::Frame, time_base: ffmpeg::Rational) -> Result<ffmpeg::filter::Graph> {
    let mut graph = ffmpeg::filter::Graph::new();
    // The former command line let `ffmpeg` use several filter threads; the
    // build policy caps that at four cores.
    let threads = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1)
        .clamp(1, 4) as i32;
    // SAFETY: initialize() checked every ABI before this point; the graph is
    // owned locally and no FFmpeg structure escapes this call.
    unsafe {
        (*graph.as_mut_ptr()).nb_threads = threads;
    }
    let raw = unsafe { &*frame.as_ptr() };
    anyhow::ensure!(
        raw.width > 0 && raw.height > 0 && raw.width <= 8192 && raw.height <= 8192,
        "Camera frame dimensions are out of bounds"
    );
    let args = format!(
        "video_size={}x{}:pix_fmt={}:time_base={}/{}:pixel_aspect=1/1",
        raw.width,
        raw.height,
        raw.format,
        time_base.numerator(),
        time_base.denominator()
    );
    // Same filter chain and same order as the former command line:
    // `scale=1280:720:force_original_aspect_ratio=decrease,pad=…,fps=30`
    // followed by the yuv420p conversion `-pix_fmt yuv420p` performed after
    // the cadence filter. `fps` first would run the scale on duplicated
    // frames too (the C920 drops to ~15 fps in low light).
    let spec = format!(
        "scale={}:{}:force_original_aspect_ratio=decrease,pad={}:{}:(ow-iw)/2:(oh-ih)/2,fps=fps={},format=yuv420p",
        CAMERA_WIDTH, CAMERA_HEIGHT, CAMERA_WIDTH, CAMERA_HEIGHT, CAMERA_FPS
    );
    graph
        .add(
            &ffmpeg::filter::find("buffer").context("Camera buffer filter unavailable")?,
            "in",
            &args,
        )
        .context("Create camera input filter")?;
    graph
        .add(
            &ffmpeg::filter::find("buffersink").context("Camera sink filter unavailable")?,
            "out",
            "",
        )
        .context("Create camera output filter")?;
    graph
        .output("in", 0)?
        .input("out", 0)?
        .parse(&spec)
        .context("Parse camera filter graph")?;
    graph.validate().context("Configure camera filter graph")?;
    Ok(graph)
}

/// Copies one plane, dropping the row padding FFmpeg keeps for alignment.
fn copy_plane(
    out: &mut [u8],
    offset: usize,
    data: &[u8],
    stride: usize,
    width: usize,
    height: usize,
) -> Result<()> {
    anyhow::ensure!(
        stride >= width && data.len() >= stride * height,
        "Invalid camera plane layout"
    );
    anyhow::ensure!(
        offset + width * height <= out.len(),
        "Camera frame buffer is too small"
    );
    for row in 0..height {
        out[offset + row * width..offset + (row + 1) * width]
            .copy_from_slice(&data[row * stride..row * stride + width]);
    }
    Ok(())
}

fn copy_i420(frame: &ffmpeg::Frame, out: &mut Vec<u8>) -> Result<(u32, u32)> {
    // SAFETY: `frame` is the private owning frame filled by the sink; its
    // planes stay alive until it is dropped (after the callback returns).
    let raw = unsafe { &*frame.as_ptr() };
    anyhow::ensure!(
        raw.format == ffmpeg::ffi::AVPixelFormat::AV_PIX_FMT_YUV420P as i32,
        "Camera filter did not produce yuv420p"
    );
    let width = raw.width as usize;
    let height = raw.height as usize;
    anyhow::ensure!(
        width >= 2 && height >= 2 && width % 2 == 0 && height % 2 == 0,
        "Invalid I420 camera frame dimensions"
    );
    let chroma_width = width / 2;
    let chroma_height = height / 2;
    let luma = width * height;
    let chroma = chroma_width * chroma_height;
    // Reuse the buffer across frames: growing it once avoids zero-filling
    // 1.4 MB before every copy.
    out.resize(luma + 2 * chroma, 0);
    for (index, plane_width, plane_height, offset) in [
        (0usize, width, height, 0usize),
        (1, chroma_width, chroma_height, luma),
        (2, chroma_width, chroma_height, luma + chroma),
    ] {
        let stride = raw.linesize[index] as usize;
        // SAFETY: a plane is only read after the yuv420p check above; FFmpeg
        // guarantees `linesize * plane_height` readable bytes for each plane.
        let data = unsafe {
            std::slice::from_raw_parts(raw.data[index], stride * plane_height)
        };
        let target = &mut out[offset..offset + plane_width * plane_height];
        if stride == plane_width {
            // Always true for the filter sink here: one memcpy per plane.
            target.copy_from_slice(&data[..plane_width * plane_height]);
        } else {
            copy_plane(
                &mut out[offset..offset + plane_width * plane_height],
                0,
                data,
                stride,
                plane_width,
                plane_height,
            )?;
        }
    }
    Ok((width as u32, height as u32))
}

fn drain(
    graph: &mut ffmpeg::filter::Graph,
    callback: CameraCallback,
    user: *mut c_void,
    buffer: &mut Vec<u8>,
) -> Result<bool> {
    let mut frame = unsafe { ffmpeg::Frame::empty() };
    loop {
        match graph.get("out").unwrap().sink().frame(&mut frame) {
            Err(ffmpeg::Error::Eof) => return Ok(true),
            Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                return Ok(true);
            }
            Err(error) => return Err(anyhow::Error::from(error).context("Receive camera frame")),
            Ok(()) => {}
        }
        let time_base = graph.get("out").unwrap().sink().time_base();
        let (width, height) = copy_i420(&frame, buffer)?;
        anyhow::ensure!(
            width == CAMERA_WIDTH && height == CAMERA_HEIGHT,
            "Camera filter produced an unexpected size"
        );
        let timestamp_ms = (frame.pts().unwrap_or(0) as f64 * f64::from(time_base) * 1000.)
            .round()
            .max(0.) as u64;
        let view = CameraFrame {
            data: buffer.as_ptr(),
            length: buffer.len(),
            width,
            height,
            timestamp_ms,
        };
        // SAFETY: the callback contract is synchronous and the buffer stays
        // alive until it returns; a zero return stops the capture.
        if unsafe { callback(user, &view) } == 0 {
            return Ok(false);
        }
    }
}

pub fn capture(
    device: &str,
    options: &[u8],
    callback: CameraCallback,
    callback_user: *mut c_void,
    cancel: Cancel,
    cancel_user: *mut c_void,
) -> Result<()> {
    anyhow::ensure!(!device.trim().is_empty(), "Missing camera device");
    let options = Options::from_json(options)?;
    crate::decode::initialize()?;
    ffmpeg::device::register_all();
    let name = std::ffi::CString::new(input_format())?;
    // SAFETY: the name is a NUL-terminated static string; the returned input
    // format is owned by libavdevice and stays valid for the process.
    let raw_format = unsafe { ffmpeg::ffi::av_find_input_format(name.as_ptr()) } as *mut ffmpeg::ffi::AVInputFormat;
    anyhow::ensure!(
        !raw_format.is_null(),
        "The {} camera input device is unavailable",
        input_format()
    );
    // SAFETY: the pointer comes from av_find_input_format and is only borrowed.
    let format = ffmpeg::Format::Input(unsafe { ffmpeg::format::Input::wrap(raw_format) });
    let mut dictionary = ffmpeg::Dictionary::new();
    #[cfg(target_os = "linux")]
    if let Some(input_format) = &options.input_format {
        dictionary.set("input_format", input_format);
    }
    if let (Some(width), Some(height)) = (options.width, options.height) {
        dictionary.set("video_size", &format!("{width}x{height}"));
    }
    if let Some(fps) = &options.fps {
        dictionary.set("framerate", fps);
    }
    let url = device_url(device);
    let mut input = match ffmpeg::format::open_with(&url, &format, dictionary)
        .with_context(|| format!("Open camera {device}"))?
    {
        ffmpeg::format::Context::Input(input) => input,
        // open_with on an input format can only produce an input context.
        _ => anyhow::bail!("Camera input was not opened"),
    };
    let stream = input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .context("Camera has no video stream")?;
    let index = stream.index();
    let time_base = stream.time_base();
    let mut context = ffmpeg::codec::context::Context::from_parameters(stream.parameters())?;
    // Camera capture is the only job of its process: let libavcodec use the
    // same automatic slice threading `ffmpeg` did for the MJPEG stream.
    context.set_threading(ffmpeg::codec::threading::Config {
        kind: ffmpeg::codec::threading::Type::Slice,
        count: 0,
        ..Default::default()
    });
    let codec = ffmpeg::decoder::find(context.id()).context("Camera codec unavailable")?;
    let mut decoder = context.decoder().open_as(codec).context("Open camera decoder")?;
    let mut graph = None;
    let mut buffer = Vec::new();
    let mut frame = unsafe { ffmpeg::Frame::empty() };
    let mut receive = |decoder: &mut ffmpeg::decoder::Opened| -> Result<bool> {
        loop {
            match decoder.receive_frame(&mut frame) {
                Err(ffmpeg::Error::Eof) => return Ok(true),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                    return Ok(true);
                }
                Err(error) => {
                    return Err(anyhow::Error::from(error).context("Decode camera frame"));
                }
                Ok(()) => {}
            }
            if graph.is_none() {
                graph = Some(camera_graph(&frame, time_base)?);
            }
            graph
                .as_mut()
                .unwrap()
                .get("in")
                .unwrap()
                .source()
                .add(&frame)
                .context("Feed camera filter graph")?;
            if !drain(graph.as_mut().unwrap(), callback, callback_user, &mut buffer)? {
                return Ok(false);
            }
        }
    };
    loop {
        if unsafe { cancel(cancel_user) } != 0 {
            return Ok(());
        }
        let mut packet = ffmpeg::Packet::empty();
        match packet.read(&mut input) {
            Err(ffmpeg::Error::Eof) => break,
            Err(error) => {
                return Err(anyhow::Error::from(error).context(format!("Read camera {device}")));
            }
            Ok(()) => {}
        }
        if packet.stream() != index {
            continue;
        }
        decoder
            .send_packet(&packet)
            .context("Send camera packet")?;
        if !receive(&mut decoder)? {
            return Ok(());
        }
    }
    decoder.send_eof().context("Finish camera decoder")?;
    if !receive(&mut decoder)? {
        return Ok(());
    }
    if let Some(graph) = &mut graph {
        graph
            .get("in")
            .unwrap()
            .source()
            .flush()
            .context("Finish camera filters")?;
        drain(graph, callback, callback_user, &mut buffer)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    unsafe extern "C" fn never_cancel(_: *mut c_void) -> i32 {
        0
    }
    unsafe extern "C" fn count(_: *mut c_void, _: *const CameraFrame) -> i32 {
        1
    }

    #[test]
    fn capture_nodes_skip_the_uvc_metadata_node() {
        // A C920 exposes a capture node (VIDEO_CAPTURE | STREAMING |
        // DEVICE_CAPS) and a metadata node (META_CAPTURE only).
        assert!(is_capture_node(0x84a0_0001, 0x84a0_0001));
        assert!(is_capture_node(0x84a0_0001, 0x84a0_1001));
        // DEVICE_CAPS wins over the global caps bits.
        assert!(!is_capture_node(0x8000_0001, 0x0080_0000));
        assert!(!is_capture_node(0x0080_0000, 0x0080_0000));
    }

    #[test]
    fn camera_graph_scales_then_centres_a_synthetic_frame() {
        // Hardware-independent: no /dev/video, just the production
        // `camera_graph` on a synthetic frame. It is the check that catches a
        // filter list missing from the FFmpeg build actually shipped:
        // `build-ffmpeg-lite.sh` omitted `pad`, and the real preview failed on
        // `Parse camera filter graph: Invalid argument` with
        // `No option name near '1280:720:(ow-iw)/2:(oh-ih)/2'`.
        crate::decode::initialize().unwrap();
        // 640x480 (4:3) into 1280x720 (16:9): `decrease` gives 960x720 and
        // `pad` leaves a 160 px black bar on each side.
        let synthetic = || {
            let mut frame =
                ffmpeg::frame::Video::new(ffmpeg::format::Pixel::YUV420P, 640, 480);
            for byte in frame.data_mut(0).iter_mut() {
                *byte = 235;
            }
            for byte in frame.data_mut(1).iter_mut() {
                *byte = 128;
            }
            for byte in frame.data_mut(2).iter_mut() {
                *byte = 128;
            }
            frame
        };
        let mut graph = camera_graph(&synthetic(), ffmpeg::Rational::new(1, 30))
            .expect("camera filter graph");
        {
            let mut input_context = graph.get("in").expect("camera input");
            let mut input = input_context.source();
            // A source frame is consumed by one `add`, so push a fresh one and
            // let `fps` see two timestamps before it emits the first picture.
            for index in 0..2 {
                let mut frame = synthetic();
                frame.set_pts(Some(index));
                input
                    .add(&frame)
                    .unwrap_or_else(|error| panic!("push camera frame: {error}"));
            }
        }
        let mut produced = unsafe { ffmpeg::Frame::empty() };
        graph
            .get("out")
            .expect("camera output")
            .sink()
            .frame(&mut produced)
            .expect("pull camera frame");
        // SAFETY: `produced` owns the frame the sink just refilled; its planes
        // stay readable until it is dropped.
        let raw = unsafe { &*produced.as_ptr() };
        assert_eq!(
            (raw.width, raw.height),
            (CAMERA_WIDTH as i32, CAMERA_HEIGHT as i32)
        );
        assert_eq!(
            raw.format,
            ffmpeg::ffi::AVPixelFormat::AV_PIX_FMT_YUV420P as i32
        );
        // `fps` keeps the 1/30 input cadence, so the first frame is still 0.
        assert_eq!(produced.pts(), Some(0));
        let stride = raw.linesize[0] as usize;
        // SAFETY: FFmpeg guarantees `linesize * height` readable luma bytes.
        let luma =
            unsafe { std::slice::from_raw_parts(raw.data[0], stride * raw.height as usize) };
        let row = raw.height as usize / 2;
        let luma_at = |x: usize| luma[row * stride + x];
        // Bars at exactly 160/1120 px; sample away from the resampled edge.
        assert!(luma_at(150) <= 30, "left bar lit: {}", luma_at(150));
        assert!(luma_at(170) >= 180, "content missing at 170: {}", luma_at(170));
        assert!(luma_at(640) >= 180, "content missing at centre");
        assert!(luma_at(1110) >= 180, "content missing at 1110");
        assert!(luma_at(1130) <= 30, "right bar lit: {}", luma_at(1130));
    }

    #[test]
    fn i420_copy_drops_row_padding() {
        // 4×2 luma with a 6-byte stride, 2×1 chroma planes with 4-byte strides.
        let y: Vec<u8> = (0..12).collect();
        let u: Vec<u8> = (100..108).collect();
        let v: Vec<u8> = (200..208).collect();
        let mut out = vec![0u8; 4 * 2 * 3 / 2];
        copy_plane(&mut out, 0, &y, 6, 4, 2).unwrap();
        copy_plane(&mut out, 8, &u, 4, 2, 1).unwrap();
        copy_plane(&mut out, 10, &v, 4, 2, 1).unwrap();
        assert_eq!(out, vec![0, 1, 2, 3, 6, 7, 8, 9, 100, 101, 200, 201]);
        assert_eq!(copy_plane(&mut out, 0, &y, 3, 4, 2).unwrap_err().to_string(), "Invalid camera plane layout");
    }

    #[test]
    fn options_are_bounded_and_type_checked() {
        let parsed = Options::from_json(
            br#"{"input_format":"mjpeg","width":1280,"height":720,"fps":29.97}"#,
        )
        .unwrap();
        assert_eq!(parsed.input_format.as_deref(), Some("mjpeg"));
        assert_eq!((parsed.width, parsed.height), (Some(1280), Some(720)));
        assert_eq!(parsed.fps.as_deref(), Some("29.97"));
        assert!(Options::from_json(br#"{"width":1280}"#).is_err());
        assert!(Options::from_json(br#"{"fps":0}"#).is_err());
        assert!(Options::from_json(br#"{"input_format":"mjpeg;rm"}"#).is_err());
        assert!(Options::from_json(b"[]").is_err());
        assert_eq!(Options::from_json(b"").unwrap(), Options::default());
    }

    #[test]
    fn a_missing_device_is_an_error_not_a_panic() {
        let error = capture(
            "/dev/video99",
            b"",
            count,
            std::ptr::null_mut(),
            never_cancel,
            std::ptr::null_mut(),
        )
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(!message.is_empty());
        assert!(message.chars().count() < 400, "{message}");
        assert!(!Path::new("/dev/video99").exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_listing_only_returns_capture_nodes() {
        let devices = list().unwrap();
        for device in &devices {
            assert!(device.id.starts_with("/dev/video"), "{device:?}");
            assert!(!device.label.trim().is_empty(), "{device:?}");
        }
        let mut ids: Vec<_> = devices.iter().map(|device| device.id.clone()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), devices.len(), "{devices:?}");
    }
}
