//! Meme preparation for the versioned C ABI.
//!
//! Reproduces `sion-inference::meme_prepare` without launching any process:
//!
//! 1. probe the source and clamp the range (300 ms .. `max_duration_ms`, start
//!    before the end), exactly like the shared Tauri helper;
//! 2. when the source is a GIF, rebuild an animated GIF through
//!    `palettegen=reserve_transparent=1:stats_mode=diff` and
//!    `paletteuse=dither=bayer:alpha_threshold=128` bounded to 360 px, keeping
//!    the source cadence (a 5 fps GIF stays animated at 5 fps) and binary
//!    alpha. If `libavfilter` lacks the palette filters, a documented fixed
//!    quantiser (6×6×6 cube, index 0 transparent) is used instead;
//! 3. otherwise run the video passes of the former command line, in order:
//!    `libopenh264` 1800 kbit/s at 480 px then 900 kbit/s at 360 px, and
//!    `mpeg4` 1200 kbit/s at 480 px then 600 kbit/s at 360 px. `libx264` is
//!    absent from the LGPL build (and refused by the shared encoder entry
//!    point), and AV1 is not part of the meme policy; a pass is skipped when
//!    its encoder cannot be opened here (the distribution build has no
//!    `libx264`, and this machine's system FFmpeg has no `libopenh264`). The
//!    mpeg4 passes encode a bitrate instead of the former `-q:v 6/12`
//!    quantiser because `sion_video_encode_v1` is bitrate-driven; the byte
//!    budget is enforced after each pass either way;
//! 4. take the first pass under `max_bytes`, then write a still WebP
//!    thumbnail (`libwebp`, quality 55, at most 220 px wide) with a JPEG
//!    fallback (`mjpeg`, the former `-q:v 4`);
//! 5. validate dimensions (≤ `max_side`), duration (≤ `max_duration_ms` +
//!    100 ms) and size (≤ `max_bytes`), and render the exact JSON contract of
//!    `PreparedMeme`: `video`, `mime`, `apercu`, `apercu_mime`, `largeur`,
//!    `hauteur`, `duree_ms`, `taille`.
//!
//! Outputs are created with mode 0600 next to the caller's directory and
//! removed on failure or cancellation: a partial file is never handed back.
use crate::abi::*;
use anyhow::{Context, Result};
use ffmpeg_next as ffmpeg;
use ffmpeg_next::Rational;
use ffmpeg_next::Rescale;
use std::{
    ffi::{CStr, c_void},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Product limits, shared with the caller through `abi.rs`. They are only
/// defaults here: the caller passes the policy in the options JSON.
pub const MAX_DURATION_MS: u64 = MEME_MAX_DURATION_MS;
pub const MAX_BYTES: u64 = MEME_MAX_BYTES;
pub const MAX_SIDE: u32 = MEME_MAX_SIDE;

const GIF_SIDE: u32 = 360;
const THUMB_WIDTH: u32 = 220;
const GIF_TIME_BASE: Rational = Rational(1, 100);

pub struct PreparedMeme {
    pub video: String,
    pub mime: String,
    pub apercu: Option<String>,
    pub apercu_mime: Option<String>,
    pub largeur: u32,
    pub hauteur: u32,
    pub duree_ms: u64,
    pub taille: u64,
}

impl PreparedMeme {
    /// Exactly the fields the shared `PreparedMeme` serialises, so the caller's
    /// import UI keeps its contract.
    pub fn into_json(self) -> serde_json::Value {
        serde_json::json!({
            "video": self.video,
            "mime": self.mime,
            "apercu": self.apercu,
            "apercu_mime": self.apercu_mime,
            "largeur": self.largeur,
            "hauteur": self.hauteur,
            "duree_ms": self.duree_ms,
            "taille": self.taille,
        })
    }
}

/// Meme policy handed by the caller as JSON. Missing keys keep the product
/// defaults; every value is bounded before it reaches an encoder.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub start_ms: u64,
    pub duration_ms: u64,
    pub max_side: u32,
    pub max_bytes: u64,
    pub max_duration_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            start_ms: 0,
            duration_ms: 0,
            max_side: MAX_SIDE,
            max_bytes: MAX_BYTES,
            max_duration_ms: MAX_DURATION_MS,
        }
    }
}

impl Limits {
    /// Parses `{"start_ms":…,"duration_ms":…,"max_side":…,"max_bytes":…,
    /// "max_duration_ms":…}`. An empty document means "product defaults".
    pub fn from_json(bytes: &[u8]) -> Result<Self> {
        let value: serde_json::Value = if bytes.iter().all(u8::is_ascii_whitespace) {
            serde_json::Value::Null
        } else {
            serde_json::from_slice(bytes).context("Invalid meme options JSON")?
        };
        let number = |key: &str| {
            if value.is_null() {
                None
            } else {
                value.get(key).and_then(serde_json::Value::as_u64)
            }
        };
        let defaults = Self::default();
        let limits = Self {
            start_ms: number("start_ms").unwrap_or(defaults.start_ms),
            duration_ms: number("duration_ms").unwrap_or(defaults.duration_ms),
            max_side: u32::try_from(number("max_side").unwrap_or(u64::from(defaults.max_side)))
                .unwrap_or(u32::MAX),
            max_bytes: number("max_bytes").unwrap_or(defaults.max_bytes),
            max_duration_ms: number("max_duration_ms").unwrap_or(defaults.max_duration_ms),
        };
        anyhow::ensure!(
            limits.start_ms <= 24 * 60 * 60 * 1000,
            "Invalid meme start time"
        );
        anyhow::ensure!(
            limits.duration_ms <= 24 * 60 * 60 * 1000,
            "Invalid meme duration"
        );
        anyhow::ensure!((16..=4096).contains(&limits.max_side), "Invalid side limit");
        anyhow::ensure!(
            (64 * 1024..=64 * 1024 * 1024).contains(&limits.max_bytes),
            "Invalid size limit"
        );
        anyhow::ensure!(
            (100..=600_000).contains(&limits.max_duration_ms),
            "Invalid duration limit"
        );
        Ok(limits)
    }
}

unsafe extern "C" fn never_cancel(_: *mut c_void) -> i32 {
    0
}

unsafe extern "C" fn never_progress(_: *mut c_void, _: u64, _: u64) {}

fn stopped(cancel: Cancel, user: *mut c_void) -> bool {
    unsafe { cancel(user) != 0 }
}

/// Removes every output that was not retained for the caller.
struct Outputs {
    files: Vec<PathBuf>,
    retained: Vec<PathBuf>,
}

impl Drop for Outputs {
    fn drop(&mut self) {
        for path in &self.files {
            if !self.retained.contains(path) {
                let _ = fs::remove_file(path);
            }
        }
    }
}

fn create_private(path: &Path) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map(|_| ()).map_err(Into::into)
}

fn weight(path: &Path) -> u64 {
    path.metadata().map(|meta| meta.len()).unwrap_or(u64::MAX)
}

/// Longest side bounded by `side`, even dimensions, never upscaled. Mirrors
/// `scale=w='min(side,iw)':h='min(side,ih)':force_original_aspect_ratio=
/// decrease:force_divisible_by=2` for the GIF pass.
fn bounded(width: u32, height: u32, side: u32) -> (u32, u32) {
    let scale = (f64::from(side) / f64::from(width))
        .min(f64::from(side) / f64::from(height))
        .min(1.);
    let even = |value: f64| ((value / 2.).floor() as u32 * 2).max(2);
    (
        even(f64::from(width) * scale),
        even(f64::from(height) * scale),
    )
}

fn input_base(input: &ffmpeg::format::context::Input) -> i64 {
    // SAFETY: the input context is open for this synchronous call.
    let value = unsafe { (*input.as_ptr()).start_time };
    if value == ffmpeg::ffi::AV_NOPTS_VALUE {
        0
    } else {
        value
    }
}

fn pix_fmt_name(format: ffmpeg::format::Pixel) -> Result<&'static str> {
    // SAFETY: the pixel format comes from a decoded frame; the returned name is
    // a static C string owned by libavutil.
    let name =
        unsafe { ffmpeg::ffi::av_get_pix_fmt_name(ffmpeg::ffi::AVPixelFormat::from(format)) };
    anyhow::ensure!(!name.is_null(), "Unknown pixel format");
    Ok(unsafe { CStr::from_ptr(name) }.to_str()?)
}

/// Whether `libavfilter` carries the palette pair the Tauri helper used.
fn palette_filters() -> bool {
    ffmpeg::filter::find("palettegen").is_some() && ffmpeg::filter::find("paletteuse").is_some()
}

/// Decodes `input` from `start_ms`, scales/cadences it as `spec` asks and hands
/// every filtered frame to `sink` with its timestamp in microseconds relative
/// to the cut. Returns `Ok(false)` when the caller cancelled.
#[allow(clippy::too_many_arguments)]
fn filter_range(
    input: &Path,
    start_ms: u64,
    duration_ms: u64,
    spec: &str,
    cancel: Cancel,
    cancel_user: *mut c_void,
    progress: Progress,
    progress_user: *mut c_void,
    mut sink: impl FnMut(&mut ffmpeg::frame::Video, i64) -> Result<()>,
) -> Result<bool> {
    let mut context = crate::decode::open_input(input, cancel, cancel_user)?;
    let base_us = input_base(&context);
    let (index, time_base, parameters) = {
        let stream = context
            .streams()
            .best(ffmpeg::media::Type::Video)
            .context("Video stream missing")?;
        (stream.index(), stream.time_base(), stream.parameters())
    };
    let mut decoder_context = ffmpeg::codec::Context::from_parameters(parameters)?;
    decoder_context.set_threading(ffmpeg::codec::threading::Config::count(1));
    let mut decoder = decoder_context
        .decoder()
        .video()
        .context("Open video decoder")?;
    let (width, height) = (decoder.width(), decoder.height());
    anyhow::ensure!(
        width > 0 && height > 0 && width <= 8192 && height <= 8192,
        "Video dimensions out of bounds"
    );
    let format = decoder.format();
    anyhow::ensure!(
        format != ffmpeg::format::Pixel::None,
        "Unknown pixel format"
    );
    let start_us = base_us.saturating_add(
        i64::try_from(start_ms)
            .unwrap_or(i64::MAX)
            .saturating_mul(1_000),
    );
    let end_us = start_us.saturating_add(
        i64::try_from(duration_ms)
            .unwrap_or(i64::MAX)
            .saturating_mul(1_000),
    );
    if start_ms > 0 {
        // Keyframe at or before the requested instant; frames before the cut
        // are dropped below, so the range stays frame accurate.
        let _ = context.seek(start_us, ..start_us);
    }
    let mut graph = ffmpeg::filter::Graph::new();
    // SAFETY: initialize() checked the ABIs; the graph is owned locally.
    unsafe { (*graph.as_mut_ptr()).nb_threads = 1 };
    let args = format!(
        "video_size={}x{}:pix_fmt={}:time_base={}/{}:pixel_aspect=1/1",
        width,
        height,
        pix_fmt_name(format)?,
        time_base.numerator(),
        time_base.denominator()
    );
    graph
        .add(
            &ffmpeg::filter::find("buffer").context("Input filter unavailable")?,
            "in",
            &args,
        )
        .context("Create input filter")?;
    graph
        .add(
            &ffmpeg::filter::find("buffersink").context("Output filter unavailable")?,
            "out",
            "",
        )
        .context("Create output filter")?;
    graph
        .output("in", 0)?
        .input("out", 0)?
        .parse(spec)
        .context("Parse filter graph")?;
    graph.validate().context("Configure filter graph")?;
    let sink_time_base = graph
        .get("out")
        .context("Output filter missing")?
        .sink()
        .time_base();
    let total_us = duration_ms.saturating_mul(1_000);
    let mut last_report = 0u64;

    let pull = |graph: &mut ffmpeg::filter::Graph,
                sink: &mut dyn FnMut(&mut ffmpeg::frame::Video, i64) -> Result<()>|
     -> Result<()> {
        let mut frame = ffmpeg::frame::Video::empty();
        loop {
            match graph
                .get("out")
                .context("Output filter missing")?
                .sink()
                .frame(&mut frame)
            {
                Err(ffmpeg::Error::Eof) => return Ok(()),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                    return Ok(());
                }
                Err(error) => {
                    return Err(anyhow::Error::from(error).context("Receive filtered frame"));
                }
                Ok(()) => {}
            }
            let stamp = frame
                .pts()
                .map(|pts| pts.rescale(sink_time_base, (1, 1_000_000)))
                .unwrap_or(0);
            sink(&mut frame, stamp.max(0))?;
        }
    };

    let push = |graph: &mut ffmpeg::filter::Graph,
                frame: &ffmpeg::frame::Video,
                sink: &mut dyn FnMut(&mut ffmpeg::frame::Video, i64) -> Result<()>|
     -> Result<()> {
        graph
            .get("in")
            .context("Input filter missing")?
            .source()
            .add(frame)
            .context("Feed filter graph")?;
        pull(graph, sink)
    };

    let mut range_done = false;
    loop {
        if stopped(cancel, cancel_user) {
            return Ok(false);
        }
        let mut packet = ffmpeg::Packet::empty();
        match packet.read(&mut context) {
            Err(ffmpeg::Error::Eof) => break,
            Err(error) => return Err(anyhow::Error::from(error).context("Read packet")),
            Ok(()) => {}
        }
        if packet.stream() != index {
            continue;
        }
        decoder.send_packet(&packet).context("Send video packet")?;
        let mut frame = ffmpeg::frame::Video::empty();
        loop {
            match decoder.receive_frame(&mut frame) {
                Err(ffmpeg::Error::Eof) => break,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => break,
                Err(error) => {
                    return Err(anyhow::Error::from(error).context("Receive decoded frame"));
                }
                Ok(()) => {}
            }
            if stopped(cancel, cancel_user) {
                return Ok(false);
            }
            let stamp = frame
                .pts()
                .map(|pts| pts.rescale(time_base, (1, 1_000_000)))
                .unwrap_or(start_us);
            if stamp < start_us {
                continue;
            }
            if stamp >= end_us {
                range_done = true;
                break;
            }
            let relative = stamp - start_us;
            frame.set_pts(Some(relative.rescale((1, 1_000_000), time_base)));
            push(&mut graph, &frame, &mut sink)?;
            let done = relative.max(0) as u64;
            if done >= last_report + 100_000 {
                last_report = done;
                unsafe { (progress)(progress_user, done, total_us) };
            }
        }
        if range_done {
            break;
        }
    }
    if !range_done {
        decoder.send_eof().context("Finish video decoder")?;
        let mut frame = ffmpeg::frame::Video::empty();
        loop {
            match decoder.receive_frame(&mut frame) {
                Err(ffmpeg::Error::Eof) => break,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => break,
                Err(error) => {
                    return Err(anyhow::Error::from(error).context("Receive decoded frame"));
                }
                Ok(()) => {}
            }
            if stopped(cancel, cancel_user) {
                return Ok(false);
            }
            let stamp = frame
                .pts()
                .map(|pts| pts.rescale(time_base, (1, 1_000_000)))
                .unwrap_or(start_us);
            if stamp < start_us {
                continue;
            }
            if stamp >= end_us {
                break;
            }
            let relative = stamp - start_us;
            frame.set_pts(Some(relative.rescale((1, 1_000_000), time_base)));
            push(&mut graph, &frame, &mut sink)?;
        }
    }
    graph
        .get("in")
        .context("Input filter missing")?
        .source()
        .flush()
        .context("Finish filters")?;
    pull(&mut graph, &mut sink)?;
    if total_us > 0 {
        unsafe { (progress)(progress_user, total_us, total_us) };
    }
    Ok(true)
}

/// Writes one GIF frame per packet, holding the previous packet until the next
/// timestamp is known so each frame carries its real delay in centiseconds.
struct GifWriter {
    output: ffmpeg::format::context::Output,
    encoder: ffmpeg::codec::encoder::video::Encoder,
    stream: usize,
    held: Option<(ffmpeg::Packet, i64)>,
    last_duration: i64,
}

impl GifWriter {
    fn open(output: &Path, width: u32, height: u32) -> Result<Self> {
        let codec = ffmpeg::encoder::find_by_name("gif").context("GIF encoder unavailable")?;
        let mut output_context =
            ffmpeg::format::output_as(output, "gif").context("Create GIF container")?;
        let stream = output_context.add_stream(codec)?.index();
        {
            let mut stream = output_context
                .stream_mut(stream)
                .context("GIF output stream missing")?;
            stream.set_time_base(GIF_TIME_BASE);
        }
        let context = ffmpeg::codec::Context::new_with_codec(codec);
        let mut encoder = context.encoder().video()?;
        encoder.set_width(width);
        encoder.set_height(height);
        // The C.4 probe: the gif encoder refuses bgra; paletteuse hands it
        // pal8 frames with their palette, which keeps palettegen's colours.
        encoder.set_format(ffmpeg::format::Pixel::PAL8);
        encoder.set_time_base(GIF_TIME_BASE);
        let encoder = encoder
            .open_with(ffmpeg::Dictionary::new())
            .context("Open GIF encoder")?;
        {
            let mut stream = output_context
                .stream_mut(stream)
                .context("GIF output stream missing")?;
            stream.set_parameters(&encoder);
        }
        let mut options = ffmpeg::Dictionary::new();
        // `-loop 0`: play the animation forever.
        options.set("loop", "0");
        output_context
            .write_header_with(options)
            .context("Write GIF header")?;
        Ok(Self {
            output: output_context,
            encoder,
            stream,
            held: None,
            last_duration: 10,
        })
    }

    fn write_packet(&mut self, mut packet: ffmpeg::Packet) -> Result<()> {
        packet.set_stream(self.stream);
        packet.set_position(-1);
        packet
            .write_interleaved(&mut self.output)
            .context("Write GIF packet")
    }

    fn receive(&mut self, centiseconds: i64) -> Result<()> {
        loop {
            let mut packet = ffmpeg::Packet::empty();
            match self.encoder.receive_packet(&mut packet) {
                Ok(()) => {}
                Err(ffmpeg::Error::Eof) => return Ok(()),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                    return Ok(());
                }
                Err(error) => {
                    return Err(anyhow::Error::from(error).context("Receive encoded GIF frame"));
                }
            }
            if let Some((mut previous, previous_stamp)) = self.held.take() {
                let duration = (centiseconds - previous_stamp).max(1);
                self.last_duration = duration;
                previous.set_duration(duration);
                self.write_packet(previous)?;
            }
            self.held = Some((packet, centiseconds));
        }
    }

    fn frame(&mut self, frame: &mut ffmpeg::frame::Video, stamp_us: i64) -> Result<()> {
        // Centiseconds, rounding to nearest so 5 fps stays 20 cs and 60 fps
        // stays 2 cs (the GIF muxer clamps below that on its own).
        let mut centiseconds = ((stamp_us + 5_000) / 10_000).max(0);
        if let Some((_, previous)) = &self.held {
            centiseconds = centiseconds.max(previous + 1);
        }
        frame.set_pts(Some(centiseconds));
        self.encoder.send_frame(frame).context("Feed GIF encoder")?;
        self.receive(centiseconds)
    }

    fn finish(&mut self) -> Result<()> {
        self.encoder.send_eof().context("Finish GIF encoder")?;
        let end = self
            .held
            .as_ref()
            .map(|(_, stamp)| stamp + self.last_duration)
            .unwrap_or(self.last_duration);
        self.receive(end)?;
        if let Some((mut packet, _)) = self.held.take() {
            packet.set_duration(self.last_duration.max(1));
            self.write_packet(packet)?;
        }
        self.output.write_trailer().context("Finish GIF container")
    }
}

/// Fixed 6×6×6 palette with index 0 transparent, used only when `libavfilter`
/// has no `palettegen`/`paletteuse`. Documented fallback: 216 colours are
/// enough for the 360 px meme GIFs and the binary alpha the product requires.
fn quantize_bgra(frame: &ffmpeg::frame::Video) -> Result<ffmpeg::frame::Video> {
    anyhow::ensure!(
        frame.format() == ffmpeg::format::Pixel::BGRA,
        "Unexpected frame format for the GIF fallback"
    );
    let (width, height) = (frame.width(), frame.height());
    let mut output = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::PAL8, width, height);
    {
        // SAFETY: av_frame_get_buffer allocates the 1024-byte palette of a
        // PAL8 frame in data[1] even though linesize[1] stays 0 (measured).
        let raw = unsafe { &mut *output.as_mut_ptr() };
        anyhow::ensure!(!raw.data[1].is_null(), "Palette plane missing");
        let palette = unsafe { std::slice::from_raw_parts_mut(raw.data[1], 1024) };
        for entry in palette.chunks_exact_mut(4) {
            entry.copy_from_slice(&[0, 0, 0, 255]);
        }
        palette[0..4].copy_from_slice(&[0, 0, 0, 0]);
        for index in 1..=216usize {
            let value = index - 1;
            let red = (value / 36) * 51;
            let green = ((value / 6) % 6) * 51;
            let blue = (value % 6) * 51;
            palette[index * 4..index * 4 + 4].copy_from_slice(&[
                red as u8,
                green as u8,
                blue as u8,
                255,
            ]);
        }
    }
    let source_stride = frame.stride(0);
    let source = frame.data(0);
    let target_stride = output.stride(0);
    let target = output.data_mut(0);
    for row in 0..height as usize {
        let line = &source[row * source_stride..row * source_stride + width as usize * 4];
        let target_line = &mut target[row * target_stride..row * target_stride + width as usize];
        for (pixel, index) in line.chunks_exact(4).zip(target_line.iter_mut()) {
            let [blue, green, red, alpha] = [pixel[0], pixel[1], pixel[2], pixel[3]];
            *index = if alpha < 128 {
                0
            } else {
                let r = usize::from(red) * 6 / 256;
                let g = usize::from(green) * 6 / 256;
                let b = usize::from(blue) * 6 / 256;
                (1 + r * 36 + g * 6 + b) as u8
            };
        }
    }
    Ok(output)
}

/// Animated GIF pass: source cadence preserved, binary alpha, bounded to 360 px.
#[allow(clippy::too_many_arguments)]
fn gif_pass(
    input: &Path,
    output: &Path,
    start_ms: u64,
    duration_ms: u64,
    side: u32,
    progress: Progress,
    progress_user: *mut c_void,
    cancel: Cancel,
    cancel_user: *mut c_void,
) -> Result<bool> {
    let context = crate::decode::open_input(input, cancel, cancel_user)?;
    let (width, height, _format) = {
        let stream = context
            .streams()
            .best(ffmpeg::media::Type::Video)
            .context("Video stream missing")?;
        let mut decoder_context = ffmpeg::codec::Context::from_parameters(stream.parameters())?;
        decoder_context.set_threading(ffmpeg::codec::threading::Config::count(1));
        let decoder = decoder_context.decoder().video()?;
        (decoder.width(), decoder.height(), decoder.format())
    };
    anyhow::ensure!(
        width > 0 && height > 0 && width <= 8192 && height <= 8192,
        "Video dimensions out of bounds"
    );
    let target = bounded(width, height, side);
    let mut writer = GifWriter::open(output, target.0, target.1)?;
    let palette = palette_filters();
    let scale = format!(
        "scale=w='min({side},iw)':h='min({side},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2"
    );
    let spec = if palette {
        // Same chain as `meme_prepare`; `format=pal8` makes the sink
        // deterministic (paletteuse already outputs it).
        format!(
            "{scale},split[a][b];[a]palettegen=reserve_transparent=1:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:alpha_threshold=128,format=pal8"
        )
    } else {
        format!("{scale},format=bgra")
    };
    let completed = filter_range(
        input,
        start_ms,
        duration_ms,
        &spec,
        cancel,
        cancel_user,
        progress,
        progress_user,
        |frame, stamp| {
            if palette {
                writer.frame(frame, stamp)
            } else {
                let mut quantized = quantize_bgra(frame)?;
                writer.frame(&mut quantized, stamp)
            }
        },
    )?;
    if !completed {
        return Ok(false);
    }
    writer.finish()?;
    Ok(true)
}

/// Decodes and scales the first frame of `input` to `width` × even height.
fn thumbnail_frame(
    input: &Path,
    cancel: Cancel,
    cancel_user: *mut c_void,
) -> Result<ffmpeg::frame::Video> {
    let mut context = crate::decode::open_input(input, cancel, cancel_user)?;
    let (index, parameters) = {
        let stream = context
            .streams()
            .best(ffmpeg::media::Type::Video)
            .context("Video stream missing")?;
        (stream.index(), stream.parameters())
    };
    let mut decoder_context = ffmpeg::codec::Context::from_parameters(parameters)?;
    decoder_context.set_threading(ffmpeg::codec::threading::Config::count(1));
    let mut decoder = decoder_context.decoder().video()?;
    let (width, height) = (decoder.width(), decoder.height());
    anyhow::ensure!(
        width > 0 && height > 0 && width <= 8192 && height <= 8192,
        "Video dimensions out of bounds"
    );
    let format = decoder.format();
    anyhow::ensure!(
        format != ffmpeg::format::Pixel::None,
        "Unknown pixel format"
    );
    let mut frame = ffmpeg::frame::Video::empty();
    'outer: loop {
        if stopped(cancel, cancel_user) {
            anyhow::bail!("Meme preparation cancelled");
        }
        let mut packet = ffmpeg::Packet::empty();
        match packet.read(&mut context) {
            Err(ffmpeg::Error::Eof) => break,
            Err(error) => return Err(anyhow::Error::from(error).context("Read packet")),
            Ok(()) => {}
        }
        if packet.stream() != index {
            continue;
        }
        decoder.send_packet(&packet)?;
        loop {
            match decoder.receive_frame(&mut frame) {
                Err(ffmpeg::Error::Eof) => break 'outer,
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => break,
                Err(error) => {
                    return Err(anyhow::Error::from(error).context("Receive decoded frame"));
                }
                Ok(()) => break 'outer,
            }
        }
    }
    anyhow::ensure!(frame.width() > 0 && frame.height() > 0, "No video frame");
    let width = frame.width().min(THUMB_WIDTH).max(2);
    let height = (((f64::from(frame.height()) * f64::from(width)) / f64::from(frame.width())) / 2.)
        .round()
        .max(1.) as u32
        * 2;
    // The former animated WebP thumbnail kept the GIF's binary alpha; keep it
    // for still WebP too (libwebp accepts yuva420p). JPEG drops it below.
    let format = if has_alpha(frame.format()) {
        ffmpeg::format::Pixel::YUVA420P
    } else {
        ffmpeg::format::Pixel::YUV420P
    };
    let mut scaled = ffmpeg::frame::Video::new(format, width, height);
    let mut scaler = ffmpeg::software::scaling::Context::get(
        frame.format(),
        frame.width(),
        frame.height(),
        format,
        width,
        height,
        ffmpeg::software::scaling::Flags::LANCZOS,
    )
    .context("Create thumbnail scaler")?;
    scaler
        .run(&frame, &mut scaled)
        .context("Scale thumbnail frame")?;
    Ok(scaled)
}

/// Pixel formats that can carry transparency. PAL8 keeps alpha in its palette;
/// the other entries are the formats FFmpeg decodes transparent media to.
fn has_alpha(format: ffmpeg::format::Pixel) -> bool {
    use ffmpeg::format::Pixel;
    if format == Pixel::PAL8 {
        return true;
    }
    match format.descriptor() {
        // AV_PIX_FMT_FLAG_ALPHA (libavutil/pixdesc.h) is 1 << 7.
        Some(descriptor) => unsafe { (*descriptor.as_ptr()).flags & 128 != 0 },
        None => false,
    }
}

/// JPEG has no alpha and `mjpeg` refuses non-full-range YUV unless the caller
/// relaxes strict compliance: flatten to YUVJ420P, as the former command line's
/// negotiated pixel format did.
fn jpeg_frame(frame: &ffmpeg::frame::Video) -> Result<ffmpeg::frame::Video> {
    if frame.format() == ffmpeg::format::Pixel::YUVJ420P {
        return Ok(frame.clone());
    }
    let mut plain = ffmpeg::frame::Video::new(
        ffmpeg::format::Pixel::YUVJ420P,
        frame.width(),
        frame.height(),
    );
    ffmpeg::software::scaling::Context::get(
        frame.format(),
        frame.width(),
        frame.height(),
        ffmpeg::format::Pixel::YUVJ420P,
        frame.width(),
        frame.height(),
        ffmpeg::software::scaling::Flags::BILINEAR,
    )
    .context("Create JPEG conversion scaler")?
    .run(frame, &mut plain)
    .context("Convert thumbnail to JPEG")?;
    Ok(plain)
}

/// One still image through `encoder`, written verbatim: both `libwebp` and
/// `mjpeg` packets are complete image files.
fn still_image(
    frame: &ffmpeg::frame::Video,
    output: &Path,
    encoder_name: &str,
    quality: Option<u32>,
    global_quality: Option<i32>,
) -> Result<()> {
    let codec = ffmpeg::encoder::find_by_name(encoder_name)
        .with_context(|| format!("Image encoder unavailable: {encoder_name}"))?;
    let plain;
    let frame = if encoder_name == "mjpeg" {
        plain = jpeg_frame(frame)?;
        &plain
    } else {
        frame
    };
    let context = ffmpeg::codec::Context::new_with_codec(codec);
    let mut encoder = context.encoder().video()?;
    encoder.set_width(frame.width());
    encoder.set_height(frame.height());
    encoder.set_format(frame.format());
    encoder.set_time_base((1, 12));
    if let Some(quality) = global_quality {
        // `mjpeg -q:v 4`: the CLI feeds the quantiser as QP*FF_QP2LAMBDA.
        encoder.set_global_quality(quality);
    }
    let mut options = ffmpeg::Dictionary::new();
    if let Some(quality) = quality {
        // `libwebp -quality 55`, the value the former thumbnail pass used.
        options.set("quality", &quality.to_string());
    }
    let mut encoder = encoder
        .open_with(options)
        .with_context(|| format!("Open {encoder_name} encoder"))?;
    encoder.send_frame(frame).context("Feed image encoder")?;
    encoder.send_eof().context("Finish image encoder")?;
    let mut packet = ffmpeg::Packet::empty();
    match encoder.receive_packet(&mut packet) {
        Ok(()) => {}
        Err(error) => return Err(anyhow::Error::from(error).context("Receive encoded image")),
    }
    let data = packet.data().context("Empty image packet")?;
    anyhow::ensure!(!data.is_empty(), "Empty image packet");
    fs::write(output, data).context("Write thumbnail")?;
    Ok(())
}

fn thumbnail(
    input: &Path,
    webp: &Path,
    jpg: &Path,
    cancel: Cancel,
    cancel_user: *mut c_void,
) -> Result<Option<(PathBuf, &'static str)>> {
    let frame = match thumbnail_frame(input, cancel, cancel_user) {
        Ok(frame) => frame,
        Err(_) if stopped(cancel, cancel_user) => anyhow::bail!("Meme preparation cancelled"),
        Err(_) => return Ok(None),
    };
    if still_image(&frame, webp, "libwebp", Some(55), None).is_ok() && weight(webp) > 0 {
        return Ok(Some((webp.to_path_buf(), "image/webp")));
    }
    let _ = fs::remove_file(webp);
    if still_image(&frame, jpg, "mjpeg", None, Some(4 * 118)).is_ok() && weight(jpg) > 0 {
        return Ok(Some((jpg.to_path_buf(), "image/jpeg")));
    }
    let _ = fs::remove_file(jpg);
    Ok(None)
}

/// Prepares the meme and returns the caller-visible paths and metadata.
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    input: &Path,
    directory: &Path,
    limits: Limits,
    progress: Progress,
    progress_user: *mut c_void,
    cancel: Cancel,
    cancel_user: *mut c_void,
) -> Result<PreparedMeme> {
    let cancel = if (cancel as usize) == 0 {
        never_cancel
    } else {
        cancel
    };
    let progress = if (progress as usize) == 0 {
        never_progress
    } else {
        progress
    };
    anyhow::ensure!(input.is_file(), "Le fichier source est introuvable");
    let info = crate::decode::info(input).context("Vidéo illisible")?;
    let total = info.duration_ms;
    let start = if total > 0 {
        limits.start_ms.min(total.saturating_sub(100))
    } else {
        limits.start_ms
    };
    let lowest = 300.min(limits.max_duration_ms);
    let mut duration = limits.duration_ms.clamp(lowest, limits.max_duration_ms);
    if total > 0 {
        duration = duration.min(total.saturating_sub(start)).max(100);
    }
    fs::create_dir_all(directory).context("Meme output directory")?;
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let stem = format!(
        "meme_{timestamp:x}_{}_{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    );
    let gif = directory.join(format!("{stem}.gif"));
    let mp4 = directory.join(format!("{stem}.mp4"));
    let webp = directory.join(format!("{stem}_apercu.webp"));
    let jpg = directory.join(format!("{stem}_apercu.jpg"));
    let mut outputs = Outputs {
        files: Vec::new(),
        retained: Vec::new(),
    };
    for path in [&gif, &mp4, &webp, &jpg] {
        create_private(path)?;
        outputs.files.push(path.clone());
    }
    let mut last_error: Option<anyhow::Error> = None;
    let mut selected: Option<(PathBuf, &'static str)> = None;
    if input
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("gif"))
    {
        match gif_pass(
            input,
            &gif,
            start,
            duration,
            GIF_SIDE,
            progress,
            progress_user,
            cancel,
            cancel_user,
        ) {
            Ok(true) if weight(&gif) > 0 && weight(&gif) <= limits.max_bytes => {
                selected = Some((gif.clone(), "image/gif"));
            }
            Ok(true) => {}
            Ok(false) => anyhow::bail!("Meme preparation cancelled"),
            Err(error) => last_error = Some(error),
        }
    }
    if selected.is_none() {
        // `libx264` is absent from the LGPL build and refused by the shared
        // encode entry point; the policy keeps H.264 through OpenH264, then
        // MPEG-4. AV1 is not part of the meme policy.
        let mut passes = Vec::new();
        if crate::encode::video_encoder_usable("libopenh264") {
            passes.push((480u32.min(limits.max_side), "libopenh264", 1_800u32));
            passes.push((360u32.min(limits.max_side), "libopenh264", 900u32));
        }
        passes.push((480u32.min(limits.max_side), "mpeg4", 1_200u32));
        passes.push((360u32.min(limits.max_side), "mpeg4", 600u32));
        passes.dedup();
        for (side, codec, kbps) in passes {
            if stopped(cancel, cancel_user) {
                anyhow::bail!("Meme preparation cancelled");
            }
            match crate::encode::encode(
                input,
                &mp4,
                codec,
                kbps,
                side,
                0,
                start,
                duration,
                "aac",
                96,
                progress,
                progress_user,
                cancel,
                cancel_user,
            ) {
                Ok(()) => {}
                Err(error) => {
                    if stopped(cancel, cancel_user) {
                        anyhow::bail!("Meme preparation cancelled");
                    }
                    last_error = Some(error.context(format!("Meme pass {codec}")));
                    continue;
                }
            }
            if stopped(cancel, cancel_user) {
                anyhow::bail!("Meme preparation cancelled");
            }
            let size = weight(&mp4);
            if size > 0 && size <= limits.max_bytes {
                selected = Some((mp4.clone(), "video/mp4"));
                break;
            }
        }
    }
    let (video, mime) = match selected {
        Some(value) => value,
        None => {
            return Err(match last_error {
                Some(error) => error.context("Impossible de ramener le mème sous la limite"),
                None => anyhow::anyhow!("Impossible de ramener le mème sous la limite"),
            });
        }
    };
    let prepared = crate::decode::info(&video).context("Le mème préparé est illisible")?;
    let actual_duration = prepared.duration_ms;
    if prepared.width == 0
        || prepared.width > limits.max_side
        || prepared.height == 0
        || prepared.height > limits.max_side
        || actual_duration == 0
        || actual_duration > limits.max_duration_ms + 100
    {
        anyhow::bail!("Dimensions ou durée du mème préparé invalides");
    }
    if stopped(cancel, cancel_user) {
        anyhow::bail!("Meme preparation cancelled");
    }
    let apercu = thumbnail(&video, &webp, &jpg, cancel, cancel_user)?;
    let taille = weight(&video);
    anyhow::ensure!(
        taille > 0 && taille <= limits.max_bytes,
        "Le mème préparé dépasse la limite"
    );
    outputs.retained.push(video.clone());
    if let Some((path, _)) = &apercu {
        outputs.retained.push(path.clone());
    }
    Ok(PreparedMeme {
        video: video.to_string_lossy().into_owned(),
        mime: mime.into(),
        apercu: apercu
            .as_ref()
            .map(|(path, _)| path.to_string_lossy().into_owned()),
        apercu_mime: apercu.map(|(_, mime)| mime.into()),
        largeur: prepared.width,
        hauteur: prepared.height,
        duree_ms: actual_duration,
        taille,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abi::{Options, VideoFrame};
    use std::sync::Mutex;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "sion-meme-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    fn prepare_default(input: &Path, directory: &Path) -> Result<PreparedMeme> {
        prepare(
            input,
            directory,
            Limits::default(),
            never_progress,
            std::ptr::null_mut(),
            never_cancel,
            std::ptr::null_mut(),
        )
    }

    fn left_over(directory: &Path) -> Vec<String> {
        fs::read_dir(directory)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    struct Frames {
        frames: Mutex<Vec<(u64, u32, u32, Vec<u8>)>>,
    }

    unsafe extern "C" fn collect(user: *mut c_void, frame: *const VideoFrame) -> i32 {
        let frames = unsafe { &*(user.cast::<Frames>()) };
        let frame = unsafe { &*frame };
        let bytes = unsafe { std::slice::from_raw_parts(frame.data, frame.length) }.to_vec();
        frames
            .frames
            .lock()
            .unwrap()
            .push((frame.timestamp_ms, frame.width, frame.height, bytes));
        1
    }

    fn decode(path: &Path, width: u32, height: u32) -> Vec<(u64, u32, u32, Vec<u8>)> {
        let mut frames = Frames {
            frames: Mutex::new(Vec::new()),
        };
        crate::decode::video(
            path,
            Options {
                offset_ms: 0,
                max_width: width,
                max_height: height,
                fps: 0,
                blur: 0,
                looping: 0,
            },
            collect,
            never_cancel,
            (&mut frames as *mut Frames).cast(),
        )
        .unwrap();
        frames.frames.into_inner().unwrap()
    }

    fn stream_rate(path: &Path) -> Rational {
        let context = crate::decode::open_input(path, never_cancel, std::ptr::null_mut()).unwrap();
        context
            .streams()
            .best(ffmpeg::media::Type::Video)
            .unwrap()
            .avg_frame_rate()
    }

    #[test]
    fn failed_preparation_removes_outputs_and_preserves_the_source() {
        let directory = Scratch::new();
        let source = directory.path().join("source.mp4");
        fs::write(&source, b"source fixture").unwrap();
        let output = directory.path().join("output");
        assert!(
            prepare_default(&source, &output).is_err(),
            "un fichier non média doit être refusé"
        );
        assert!(
            !output.exists() || left_over(&output).is_empty(),
            "sorties restantes : {:?}",
            left_over(&output)
        );
        assert_eq!(fs::read(&source).unwrap(), b"source fixture");
    }

    #[test]
    fn cancellation_stops_conversion_and_removes_partial_files() {
        let calls = Mutex::new(0u32);
        unsafe extern "C" fn cancel_later(user: *mut c_void) -> i32 {
            let calls = unsafe { &*(user.cast::<Mutex<u32>>()) };
            let mut calls = calls.lock().unwrap();
            *calls += 1;
            i32::from(*calls > 60)
        }
        let directory = Scratch::new();
        let source = fixture("meme-12s.mkv");
        let output = directory.path().join("output");
        let result = prepare(
            &source,
            &output,
            Limits {
                duration_ms: 10_000,
                ..Limits::default()
            },
            never_progress,
            std::ptr::null_mut(),
            cancel_later,
            (&calls as *const Mutex<u32>).cast_mut().cast(),
        );
        assert!(
            result.is_err(),
            "annulation silencieuse : {:?}, {} appels",
            result.as_ref().err().map(|error| format!("{error:#}")),
            *calls.lock().unwrap()
        );
        assert!(
            left_over(&output).is_empty(),
            "fichiers restants : {:?}",
            left_over(&output)
        );
        assert_eq!(fs::read(&source).unwrap().len(), 231_426);
    }

    #[test]
    fn video_is_bounded_and_the_source_is_preserved() {
        let directory = Scratch::new();
        let source = fixture("meme-12s.mkv");
        let original = fs::read(&source).unwrap();
        let output = directory.path().join("output");
        let prepared = prepare(
            &source,
            &output,
            Limits {
                start_ms: 1_000,
                duration_ms: 60_000,
                ..Limits::default()
            },
            never_progress,
            std::ptr::null_mut(),
            never_cancel,
            std::ptr::null_mut(),
        )
        .unwrap();
        assert_eq!(prepared.mime, "video/mp4");
        assert!(
            (9_500..=10_100).contains(&prepared.duree_ms),
            "durée préparée : {} ms",
            prepared.duree_ms
        );
        assert_eq!((prepared.largeur, prepared.hauteur), (480, 270));
        assert!(prepared.taille <= MAX_BYTES);
        let thumbnail = prepared.apercu.as_ref().expect("vignette manquante");
        let bytes = fs::read(thumbnail).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WEBP");
        assert_eq!(prepared.apercu_mime.as_deref(), Some("image/webp"));
        assert_eq!(fs::read(&source).unwrap(), original);
        assert_eq!(left_over(&output).len(), 2, "{:?}", left_over(&output));
        // A short selection remains short, including frame padding.
        let short_directory = Scratch::new();
        let short = prepare(
            &source,
            short_directory.path(),
            Limits {
                start_ms: 1_000,
                duration_ms: 500,
                ..Limits::default()
            },
            never_progress,
            std::ptr::null_mut(),
            never_cancel,
            std::ptr::null_mut(),
        )
        .unwrap();
        assert!(
            (400..=600).contains(&short.duree_ms),
            "durée courte : {} ms",
            short.duree_ms
        );
    }

    #[test]
    fn frame_accurate_60fps_excerpt_keeps_its_last_frame() {
        let directory = Scratch::new();
        let source = fixture("meme-60fps.mkv");
        let prepared = prepare(
            &source,
            directory.path(),
            Limits {
                start_ms: 517,
                duration_ms: 1_257,
                ..Limits::default()
            },
            never_progress,
            std::ptr::null_mut(),
            never_cancel,
            std::ptr::null_mut(),
        )
        .unwrap();
        let video = Path::new(&prepared.video);
        assert_eq!(stream_rate(video), Rational(60, 1));
        let frames = decode(video, 2, 2);
        assert!(
            (74..=77).contains(&frames.len()),
            "images rendues : {}",
            frames.len()
        );
        let last = &frames.last().unwrap().3;
        assert!(
            last[0] > 200 && last[2] < 30,
            "l'image bleue finale manque : {last:?}"
        );
    }

    #[test]
    fn gif_stays_animated_and_preserves_transparency() {
        let directory = Scratch::new();
        let source = fixture("meme-transparent.gif");
        let prepared = prepare(
            &source,
            directory.path(),
            Limits {
                duration_ms: 1_000,
                ..Limits::default()
            },
            never_progress,
            std::ptr::null_mut(),
            never_cancel,
            std::ptr::null_mut(),
        )
        .unwrap();
        assert_eq!(prepared.mime, "image/gif");
        assert!(
            prepared.duree_ms >= 900,
            "durée GIF : {}",
            prepared.duree_ms
        );
        let frames = decode(Path::new(&prepared.video), 64, 64);
        assert!(frames.len() >= 9, "images GIF : {}", frames.len());
        let first = &frames[0].3;
        assert_eq!(first[3], 0, "le coin a perdu sa transparence");
        assert_eq!(
            first[(15 * 64 + 15) * 4 + 3],
            255,
            "la zone opaque a perdu son alpha"
        );
        // The still WebP thumbnail keeps the same binary alpha (the former
        // animated WebP did; GPUI displays a still image either way).
        let thumbnail = decode(Path::new(prepared.apercu.as_ref().unwrap()), 64, 64);
        let thumb = &thumbnail[0].3;
        assert_eq!(thumb[3], 0, "la vignette WebP a perdu la transparence");
        assert_eq!(
            thumb[(15 * 64 + 15) * 4 + 3],
            255,
            "la vignette WebP a perdu la zone opaque"
        );
    }

    #[test]
    fn gif_at_a_low_frame_rate_stays_animated() {
        let directory = Scratch::new();
        let source = fixture("meme-slow.gif");
        let prepared = prepare(
            &source,
            directory.path(),
            Limits {
                duration_ms: 2_000,
                ..Limits::default()
            },
            never_progress,
            std::ptr::null_mut(),
            never_cancel,
            std::ptr::null_mut(),
        )
        .unwrap();
        assert_eq!(prepared.mime, "image/gif");
        let frames = decode(Path::new(&prepared.video), 64, 64);
        assert!(
            frames.len() >= 9,
            "le GIF à 5 im/s a perdu des images : {}",
            frames.len()
        );
        let stamps: Vec<u64> = frames.iter().map(|frame| frame.0).collect();
        let gaps: Vec<u64> = stamps.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(
            gaps.iter().all(|gap| (180..=220).contains(gap)),
            "cadence 5 im/s non conservée : {gaps:?}"
        );
    }

    #[test]
    fn still_images_are_complete_files_with_and_without_alpha() {
        let directory = Scratch::new();
        let mut frame = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::YUVA420P, 16, 12);
        for plane in 0..4 {
            frame.data_mut(plane).fill(128);
        }
        let webp = directory.path().join("thumb.webp");
        still_image(&frame, &webp, "libwebp", Some(55), None).unwrap();
        let bytes = fs::read(&webp).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WEBP");
        let jpg = directory.path().join("thumb.jpg");
        still_image(&frame, &jpg, "mjpeg", None, Some(4 * 118)).unwrap();
        let bytes = fs::read(&jpg).unwrap();
        assert_eq!(&bytes[..2], &[0xFF, 0xD8], "en-tête JPEG");
        assert_eq!(&bytes[bytes.len() - 2..], &[0xFF, 0xD9], "fin JPEG");
    }

    #[test]
    fn limits_and_sizes_are_bounded() {
        let defaults = Limits::from_json(b"").unwrap();
        assert_eq!(defaults.max_side, MAX_SIDE);
        assert_eq!(defaults.max_bytes, MAX_BYTES);
        assert_eq!(defaults.max_duration_ms, MAX_DURATION_MS);
        let parsed = Limits::from_json(
            br#"{"start_ms":1000,"duration_ms":5000,"max_side":480,"max_bytes":3145728,"max_duration_ms":10000}"#,
        )
        .unwrap();
        assert_eq!(parsed.start_ms, 1_000);
        assert_eq!(parsed.duration_ms, 5_000);
        for invalid in [
            &br#"{"max_side":4}"#[..],
            br#"{"max_side":4294967312}"#,
            br#"{"max_bytes":1}"#,
            br#"{"start_ms":86400001}"#,
            br#"{"max_duration_ms":50}"#,
            b"not json",
        ] {
            assert!(Limits::from_json(invalid).is_err(), "{:?}", invalid);
        }
        assert_eq!(bounded(640, 360, 360), (360, 202));
        assert_eq!(bounded(64, 64, 360), (64, 64));
        assert_eq!(bounded(100, 600, 360), (60, 360));
    }

    #[test]
    fn fallback_quantizer_keeps_binary_alpha_and_a_fixed_cube() {
        let mut frame = ffmpeg::frame::Video::new(ffmpeg::format::Pixel::BGRA, 4, 4);
        frame.data_mut(0).fill(0);
        {
            let stride = frame.stride(0);
            let data = frame.data_mut(0);
            data[1 * stride + 1 * 4..1 * stride + 1 * 4 + 4].copy_from_slice(&[0, 0, 255, 255]);
            data[2 * stride + 2 * 4..2 * stride + 2 * 4 + 4].copy_from_slice(&[0, 255, 0, 255]);
        }
        let quantized = quantize_bgra(&frame).unwrap();
        assert_eq!(quantized.format(), ffmpeg::format::Pixel::PAL8);
        let indices = quantized.data(0);
        let stride = quantized.stride(0);
        assert_eq!(indices[0], 0, "le fond doit rester transparent");
        assert_eq!(indices[stride + 1], 1 + 5 * 36, "rouge mal quantifié");
        assert_eq!(indices[2 * stride + 2], 1 + 5 * 6, "vert mal quantifié");
        // SAFETY: PAL8 frames keep their 1024-byte palette in data[1].
        let raw = unsafe { &*quantized.as_ptr() };
        let palette = unsafe { std::slice::from_raw_parts(raw.data[1], 1024) };
        assert_eq!(&palette[0..4], &[0, 0, 0, 0]);
        assert_eq!(
            &palette[(1 + 5 * 36) * 4..(1 + 5 * 36) * 4 + 3],
            &[255, 0, 0]
        );
        assert_eq!(&palette[(1 + 5 * 6) * 4..(1 + 5 * 6) * 4 + 3], &[0, 255, 0]);
    }
}
