//! Bounded video conversion for the versioned C ABI.
//!
//! Reproduces the import conversion the external program performed
//! (`-i in -map 0:v:0 -map 0:a:0? -c:v … -b:v … -c:a aac -b:a …k
//! -movflags +faststart out.mp4`) without launching any process:
//!
//! * decode the first video stream and the first audio stream,
//! * scale to `max_side`, cap the cadence at `max_fps`, convert to `yuv420p`,
//! * encode in software only — `libsvtav1`, `libaom-av1` (AV1), `libopenh264`
//!   (H.264, the LGPL build has no `libx264`) and `mpeg4` as the last resort,
//! * AAC audio at the requested bitrate,
//! * report `done_us`/`total_us` and poll `cancel` every ten frames.
//!
//! Hardware encoders (`av1_vaapi`, `av1_nvenc`, …) are listed by FFmpeg but
//! need `AVBufferRef`/`av_hwdevice_ctx_create`, which `ffmpeg-next` 9 does not
//! expose; they stay out of this module (lot 5b).
//!
//! The container is taken from the output extension (`mp4` default,
//! `mkv`/`webm` for Matroska). The visible file is only published after a
//! complete trailer: a sibling temporary file is renamed, so a failed or
//! cancelled call never leaves a partial output.
use crate::abi::*;
use anyhow::{Context, Result};
use ffmpeg_next as ffmpeg;
use ffmpeg_next::{ChannelLayout, Rational, Rescale};
use std::{
    ffi::c_void,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Software encoders in the order the import policy tries them.
const VIDEO_ENCODERS: &[(&str, &str)] = &[
    ("libsvtav1", "av1"),
    ("libaom-av1", "av1"),
    ("libopenh264", "h264"),
    ("mpeg4", "mpeg4"),
];
/// Audio encoders the module uses: AAC for conversion, Opus for the bounded
/// audio entry point (`sion_audio_encode_v1`). `libopus` only opens with packed
/// `s16` or `flt`, never planar `fltp` (plan annex C.4), so the probe declares
/// the format each encoder will really receive.
const AUDIO_ENCODERS: &[(&str, &str, ffmpeg::format::Sample)] = &[
    ("aac", "aac", SAMPLE),
    (
        "libopus",
        "opus",
        ffmpeg::format::Sample::I16(ffmpeg::format::sample::Type::Packed),
    ),
];

const PIXEL: ffmpeg::format::Pixel = ffmpeg::format::Pixel::YUV420P;
const SAMPLE: ffmpeg::format::Sample =
    ffmpeg::format::Sample::F32(ffmpeg::format::sample::Type::Planar);

type Resampler = ffmpeg::software::resampling::Context;

unsafe extern "C" fn never_cancel(_: *mut c_void) -> i32 {
    0
}

unsafe extern "C" fn never_progress(_: *mut c_void, _: u64, _: u64) {}

fn input_start(input: &ffmpeg::format::context::Input) -> i64 {
    // SAFETY: the input context is open for this synchronous call.
    let value = unsafe { (*input.as_ptr()).start_time };
    if value == ffmpeg::ffi::AV_NOPTS_VALUE {
        0
    } else {
        value
    }
}

fn sibling_temporary(output: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = output
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("encode");
    output.with_file_name(format!(
        ".{name}.{}.{}.part",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

/// MP4 for everything except an explicit Matroska extension.
fn container(output: &Path) -> &'static str {
    match output
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("mp4")
        .to_ascii_lowercase()
        .as_str()
    {
        "mkv" | "mka" | "webm" => "matroska",
        _ => "mp4",
    }
}

fn even(value: f64) -> u32 {
    ((value.max(2.) as u32) / 2 * 2).max(2)
}

/// Longest side bounded by `max_side` (0 keeps the source size), even
/// dimensions, never upscaled.
fn target_size(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let longest = width.max(height);
    if max_side == 0 || longest <= max_side {
        return (even(f64::from(width)), even(f64::from(height)));
    }
    let scale = f64::from(max_side) / f64::from(longest);
    (
        even(f64::from(width) * scale),
        even(f64::from(height) * scale),
    )
}

fn source_rate(stream: &ffmpeg::Stream<'_>) -> Rational {
    let rate = [stream.avg_frame_rate(), stream.rate()]
        .into_iter()
        .find(|rate| rate.numerator() > 0 && rate.denominator() > 0)
        .unwrap_or(Rational(30, 1));
    let value = f64::from(rate.numerator()) / f64::from(rate.denominator());
    if (1. ..=1_000.).contains(&value) {
        rate
    } else {
        Rational(30, 1)
    }
}

fn capped_rate(rate: Rational, max_fps: u32) -> Rational {
    if max_fps == 0 {
        return rate;
    }
    let value = f64::from(rate.numerator()) / f64::from(rate.denominator());
    if value <= f64::from(max_fps) {
        return rate;
    }
    Rational(i32::try_from(max_fps).unwrap_or(30), 1)
}

fn encoder_options(name: &str) -> ffmpeg::Dictionary<'_> {
    let mut options = ffmpeg::Dictionary::new();
    match name {
        // Same knobs as the former command line: SVT-AV1 preset 8 limited to
        // four logical processors, libaom in its realtime speed setting.
        "libsvtav1" => {
            options.set("preset", "8");
            options.set("svtav1-params", "lp=4");
        }
        "libaom-av1" => {
            options.set("usage", "realtime");
            options.set("cpu-used", "8");
            options.set("row-mt", "1");
        }
        _ => {}
    }
    options
}

fn open_video(
    name: &str,
    width: u32,
    height: u32,
    rate: Rational,
    bitrate_kbps: u32,
    global_header: bool,
) -> Result<ffmpeg::codec::encoder::video::Encoder> {
    let codec = ffmpeg::encoder::find_by_name(name)
        .with_context(|| format!("Video encoder unavailable: {name}"))?;
    let context = ffmpeg::codec::Context::new_with_codec(codec);
    let mut encoder = context.encoder().video()?;
    if global_header {
        encoder.set_flags(ffmpeg::codec::flag::Flags::GLOBAL_HEADER);
    }
    encoder.set_width(width);
    encoder.set_height(height);
    encoder.set_format(PIXEL);
    encoder.set_time_base((rate.denominator(), rate.numerator()));
    encoder.set_bit_rate(bitrate_kbps as usize * 1000);
    let fps = f64::from(rate.numerator()) / f64::from(rate.denominator());
    // Eight seconds between keyframes, as `-g 240` did at the import's usual
    // 30 fps: seeking stays usable without paying for frequent I-frames.
    encoder.set_gop(((fps * 8.).round() as u32).clamp(1, 600));
    encoder
        .open_with(encoder_options(name))
        .with_context(|| format!("Open {name} encoder"))
}

fn open_audio(
    name: &str,
    rate: u32,
    layout: ChannelLayout,
    bitrate_kbps: u32,
    global_header: bool,
    format: ffmpeg::format::Sample,
) -> Result<ffmpeg::codec::encoder::audio::Encoder> {
    let codec = ffmpeg::encoder::find_by_name(name)
        .with_context(|| format!("Audio encoder unavailable: {name}"))?;
    let context = ffmpeg::codec::Context::new_with_codec(codec);
    let mut encoder = context.encoder().audio()?;
    if global_header {
        encoder.set_flags(ffmpeg::codec::flag::Flags::GLOBAL_HEADER);
    }
    encoder.set_rate(rate as i32);
    encoder.set_channel_layout(layout);
    encoder.set_format(format);
    encoder.set_bit_rate(bitrate_kbps as usize * 1000);
    encoder.set_time_base((1, rate as i32));
    encoder
        .open_with(ffmpeg::Dictionary::new())
        .with_context(|| format!("Open {name} encoder"))
}

/// Whether `name` opens with the parameters the conversion will use.
fn usable_video(name: &str) -> std::result::Result<(), String> {
    open_video(name, 256, 256, Rational(25, 1), 300, false)
        .map(|_| ())
        .map_err(|error| format!("{error:#}"))
}

/// Encoder probe shared with the meme policy: an encoder merely listed by the
/// build (OpenH264 absent from the distribution build, for instance) must be
/// skipped before a pass is attempted.
pub(crate) fn video_encoder_usable(name: &str) -> bool {
    usable_video(name).is_ok()
}

fn usable_audio(name: &str, format: ffmpeg::format::Sample) -> std::result::Result<(), String> {
    open_audio(name, 48_000, ChannelLayout::STEREO, 96, false, format)
        .map(|_| ())
        .map_err(|error| format!("{error:#}"))
}

/// Encoders that actually open here, not just names listed by the build.
pub fn encoders() -> Result<serde_json::Value> {
    crate::decode::initialize()?;
    let video = VIDEO_ENCODERS
        .iter()
        .map(|(name, codec)| {
            let state = usable_video(name);
            serde_json::json!({
                "name": name,
                "codec": codec,
                "usable": state.is_ok(),
                "error": state.err(),
            })
        })
        .collect::<Vec<_>>();
    let audio = AUDIO_ENCODERS
        .iter()
        .map(|(name, codec, format)| {
            let state = usable_audio(name, *format);
            serde_json::json!({
                "name": name,
                "codec": codec,
                "usable": state.is_ok(),
                "error": state.err(),
            })
        })
        .collect::<Vec<_>>();
    Ok(serde_json::json!({
        "video": video,
        "audio": audio,
        // `ffmpeg-next` 9 exposes no hwcontext: a device encoder cannot be
        // opened in process. Lot 5b decides between raw FFI and a disposable
        // worker; until then the module stays software-only.
        "hardware": {"supported": false, "reason": "hardware context requires hwcontext FFI (lot 5b)"},
    }))
}

/// Owns the output context so the video and audio encoders write through one
/// mutable muxer instead of two aliasing borrows.
struct Muxer<'a> {
    output: &'a mut ffmpeg::format::context::Output,
    progress: Progress,
    user: *mut c_void,
    total_us: u64,
}

impl Muxer<'_> {
    fn report(&mut self, done_us: u64) {
        let total = self.total_us.max(done_us);
        unsafe { (self.progress)(self.user, done_us, total) };
    }

    /// The muxer may rewrite the stream time base in `write_header` (MP4 picks
    /// its own track timescale), so every packet is rescaled from the encoder's
    /// base to the one the container actually carries.
    fn rescale(&self, packet: &mut ffmpeg::Packet, stream: usize, source: Rational) {
        let target = self
            .output
            .stream(stream)
            .map(|stream| stream.time_base())
            .unwrap_or(source);
        if target != source {
            packet.rescale_ts(source, target);
        }
    }

    fn video_packets(
        &mut self,
        encoder: &mut ffmpeg::codec::encoder::video::Encoder,
        stream: usize,
        source: Rational,
    ) -> Result<()> {
        let mut packet = ffmpeg::Packet::empty();
        loop {
            match encoder.receive_packet(&mut packet) {
                Ok(()) => {
                    packet.set_stream(stream);
                    packet.set_position(-1);
                    // One frame per packet: without a duration the container
                    // would drop the last frame's display time.
                    if packet.duration() == 0 {
                        packet.set_duration(1);
                    }
                    self.rescale(&mut packet, stream, source);
                    packet
                        .write_interleaved(self.output)
                        .context("Write encoded video packet")?;
                }
                Err(ffmpeg::Error::Eof) => return Ok(()),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                    return Ok(());
                }
                Err(error) => {
                    return Err(anyhow::Error::from(error).context("Receive encoded video packet"));
                }
            }
        }
    }

    fn video_frame(
        &mut self,
        encoder: &mut ffmpeg::codec::encoder::video::Encoder,
        stream: usize,
        source: Rational,
        frame: &ffmpeg::frame::Video,
    ) -> Result<()> {
        encoder.send_frame(frame).context("Feed video encoder")?;
        self.video_packets(encoder, stream, source)
    }

    fn finish_video(
        &mut self,
        encoder: &mut ffmpeg::codec::encoder::video::Encoder,
        stream: usize,
        source: Rational,
    ) -> Result<()> {
        encoder.send_eof().context("Finish video encoder")?;
        self.video_packets(encoder, stream, source)
    }

    fn audio_packets(
        &mut self,
        encoder: &mut ffmpeg::codec::encoder::audio::Encoder,
        stream: usize,
        source: Rational,
    ) -> Result<()> {
        let mut packet = ffmpeg::Packet::empty();
        loop {
            match encoder.receive_packet(&mut packet) {
                Ok(()) => {
                    packet.set_stream(stream);
                    packet.set_position(-1);
                    self.rescale(&mut packet, stream, source);
                    packet
                        .write_interleaved(self.output)
                        .context("Write encoded audio packet")?;
                }
                Err(ffmpeg::Error::Eof) => return Ok(()),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                    return Ok(());
                }
                Err(error) => {
                    return Err(anyhow::Error::from(error).context("Receive encoded audio packet"));
                }
            }
        }
    }

    fn audio_frame(
        &mut self,
        encoder: &mut ffmpeg::codec::encoder::audio::Encoder,
        stream: usize,
        source: Rational,
        frame: &ffmpeg::frame::Audio,
    ) -> Result<()> {
        encoder.send_frame(frame).context("Feed audio encoder")?;
        self.audio_packets(encoder, stream, source)
    }

    fn finish_audio(
        &mut self,
        encoder: &mut ffmpeg::codec::encoder::audio::Encoder,
        stream: usize,
        source: Rational,
    ) -> Result<()> {
        encoder.send_eof().context("Finish audio encoder")?;
        self.audio_packets(encoder, stream, source)
    }
}

/// Outcome of one filtered frame: keep reading, the range is complete, or the
/// caller cancelled. Range completion is a normal end, not an interruption.
enum Step {
    More,
    Done,
    Cancelled,
}

/// Video side of one conversion: filter a decoded frame, keep the cadence
/// under `max_fps`, renumber timestamps from the cut and feed the encoder.
struct VideoTrack {
    encoder: ffmpeg::codec::encoder::video::Encoder,
    stream: usize,
    time_base: Rational,
    encoder_base: Rational,
    rate: Rational,
    start_us: i64,
    end_us: Option<i64>,
    source: (u32, u32, ffmpeg::format::Pixel),
    target: (u32, u32),
    scaler: Option<ffmpeg::software::scaling::Context>,
    scaler_source: Option<(u32, u32, ffmpeg::format::Pixel)>,
    next: i64,
    last_report_us: Option<i64>,
}

impl VideoTrack {
    fn push(
        &mut self,
        frame: &ffmpeg::frame::Video,
        muxer: &mut Muxer<'_>,
        cancel: Cancel,
        user: *mut c_void,
    ) -> Result<Step> {
        let Some(pts) = frame.pts() else {
            return Ok(Step::More);
        };
        let stamp = pts.rescale(self.time_base, (1, 1_000_000));
        if stamp < self.start_us {
            return Ok(Step::More);
        }
        if let Some(end) = self.end_us {
            if stamp >= end {
                return Ok(Step::Done);
            }
        }
        let relative = stamp - self.start_us;
        // One output tick per source frame; when `max_fps` is lower the ticks
        // collapse and the surplus frames are dropped, never duplicated.
        let fps = f64::from(self.rate.numerator()) / f64::from(self.rate.denominator());
        let slot = ((relative as f64 * fps) / 1_000_000.).round() as i64;
        if slot < self.next {
            return Ok(Step::More);
        }
        let input = (frame.width(), frame.height(), frame.format());
        if input != self.source || self.target != (input.0, input.1) {
            // A stream can change resolution mid-way; the scaler follows the
            // frame it is handed, not only the declared stream size.
            if self.scaler_source != Some(input) {
                self.scaler = Some(
                    ffmpeg::software::scaling::Context::get(
                        input.2,
                        input.0,
                        input.1,
                        PIXEL,
                        self.target.0,
                        self.target.1,
                        ffmpeg::software::scaling::Flags::BILINEAR,
                    )
                    .context("Create video scaler")?,
                );
                self.scaler_source = Some(input);
            }
            let mut output = ffmpeg::frame::Video::new(PIXEL, self.target.0, self.target.1);
            self.scaler
                .as_mut()
                .context("Missing video scaler")?
                .run(frame, &mut output)
                .context("Scale decoded frame")?;
            output.set_pts(Some(slot));
            self.next = slot + 1;
            muxer.video_frame(&mut self.encoder, self.stream, self.encoder_base, &output)?;
        } else {
            let mut output = frame.clone();
            output.set_pts(Some(slot));
            output.set_kind(ffmpeg::picture::Type::None);
            self.next = slot + 1;
            muxer.video_frame(&mut self.encoder, self.stream, self.encoder_base, &output)?;
        }
        let done = relative.max(0);
        if self
            .last_report_us
            .is_none_or(|last| done >= last + 100_000)
        {
            self.last_report_us = Some(done);
            muxer.report(done as u64);
        }
        Ok(if unsafe { cancel(user) } != 0 {
            Step::Cancelled
        } else {
            Step::More
        })
    }

    fn finish(&mut self, muxer: &mut Muxer<'_>) -> Result<()> {
        muxer.finish_video(&mut self.encoder, self.stream, self.encoder_base)
    }
}

/// Audio side: resample to the planar float format AAC wants, reframe to the
/// encoder's fixed frame size and write the packets in step with the video.
struct AudioTrack {
    encoder: ffmpeg::codec::encoder::audio::Encoder,
    stream: usize,
    time_base: Rational,
    encoder_base: Rational,
    rate: u32,
    start_us: i64,
    end_us: Option<i64>,
    layout: ChannelLayout,
    resampler: Option<Resampler>,
    buffer: Vec<Vec<f32>>,
    emitted: usize,
    frame_size: usize,
}

impl AudioTrack {
    fn push(&mut self, frame: &mut ffmpeg::frame::Audio, muxer: &mut Muxer<'_>) -> Result<()> {
        let stamp = frame
            .pts()
            .map(|pts| pts.rescale(self.time_base, (1, 1_000_000)))
            .unwrap_or(self.start_us);
        if stamp < self.start_us {
            return Ok(());
        }
        if let Some(end) = self.end_us {
            if stamp >= end {
                return Ok(());
            }
        }
        if frame.channel_layout().is_empty() {
            frame.set_channel_layout(ChannelLayout::default(i32::from(frame.channels())));
        }
        if self.resampler.is_none() {
            anyhow::ensure!(
                frame.rate() > 0 && frame.format() != ffmpeg::format::Sample::None,
                "Invalid audio frame"
            );
            self.resampler = Some(Resampler::get(
                frame.format(),
                frame.channel_layout(),
                frame.rate(),
                SAMPLE,
                self.layout,
                self.rate,
            )?);
        }
        let capacity = (frame.samples() as u64 * u64::from(self.rate))
            .div_ceil(u64::from(frame.rate())) as usize
            + 256;
        let mut output = ffmpeg::frame::Audio::new(SAMPLE, capacity, self.layout);
        output.set_rate(self.rate);
        let resampler = self.resampler.as_mut().context("Missing audio resampler")?;
        let _ = resampler
            .run(frame, &mut output)
            .context("Resample audio frame")?;
        let samples = output.samples().min(capacity);
        for (channel, buffer) in self.buffer.iter_mut().enumerate() {
            let plane = output.plane::<f32>(channel);
            buffer.extend_from_slice(&plane[..samples]);
        }
        while self
            .buffer
            .first()
            .is_some_and(|first| first.len() >= self.frame_size)
        {
            self.send(muxer)?;
        }
        Ok(())
    }

    fn send(&mut self, muxer: &mut Muxer<'_>) -> Result<()> {
        let mut frame = ffmpeg::frame::Audio::new(SAMPLE, self.frame_size, self.layout);
        frame.set_rate(self.rate);
        frame.set_pts(Some(self.emitted as i64));
        for (channel, buffer) in self.buffer.iter_mut().enumerate() {
            frame.plane_mut::<f32>(channel)[..self.frame_size]
                .copy_from_slice(&buffer[..self.frame_size]);
            buffer.drain(..self.frame_size);
        }
        self.emitted += self.frame_size;
        muxer.audio_frame(&mut self.encoder, self.stream, self.encoder_base, &frame)
    }

    /// Pads the last partial frame with silence and closes the stream.
    fn finish(&mut self, muxer: &mut Muxer<'_>) -> Result<()> {
        let pending = self.buffer.first().map_or(0, Vec::len);
        if pending > 0 {
            let mut frame = ffmpeg::frame::Audio::new(SAMPLE, self.frame_size, self.layout);
            frame.set_rate(self.rate);
            frame.set_pts(Some(self.emitted as i64));
            for (channel, buffer) in self.buffer.iter_mut().enumerate() {
                buffer.resize(self.frame_size, 0.);
                frame.plane_mut::<f32>(channel)[..self.frame_size]
                    .copy_from_slice(&buffer[..self.frame_size]);
            }
            self.emitted += self.frame_size;
            muxer.audio_frame(&mut self.encoder, self.stream, self.encoder_base, &frame)?;
        }
        muxer.finish_audio(&mut self.encoder, self.stream, self.encoder_base)
    }
}

/// Everything a decode loop needs for the audio stream, kept apart from the
/// encoder side so both stay owned by `encode_into`.
struct AudioInput {
    index: usize,
    decoder: ffmpeg::decoder::Audio,
}

fn drain_video(
    decoder: &mut ffmpeg::decoder::Video,
    track: &mut VideoTrack,
    muxer: &mut Muxer<'_>,
    cancel: Cancel,
    user: *mut c_void,
) -> Result<Step> {
    let mut frame = ffmpeg::frame::Video::empty();
    loop {
        match decoder.receive_frame(&mut frame) {
            Err(ffmpeg::Error::Eof) => return Ok(Step::More),
            Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                return Ok(Step::More);
            }
            Err(error) => return Err(anyhow::Error::from(error).context("Receive decoded frame")),
            Ok(()) => {}
        }
        match track.push(&frame, muxer, cancel, user)? {
            Step::More => {}
            other => return Ok(other),
        }
    }
}

fn drain_audio(
    decoder: &mut ffmpeg::decoder::Audio,
    track: &mut AudioTrack,
    muxer: &mut Muxer<'_>,
    cancel: Cancel,
    user: *mut c_void,
) -> Result<bool> {
    let mut frame = ffmpeg::frame::Audio::empty();
    loop {
        if unsafe { cancel(user) } != 0 {
            return Ok(false);
        }
        match decoder.receive_frame(&mut frame) {
            Err(ffmpeg::Error::Eof) => return Ok(true),
            Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                return Ok(true);
            }
            Err(error) => {
                return Err(anyhow::Error::from(error).context("Receive decoded audio frame"));
            }
            Ok(()) => {}
        }
        track.push(&mut frame, muxer)?;
    }
}

#[allow(clippy::too_many_arguments)]
fn encode_into(
    input: &Path,
    output: &Path,
    container: &str,
    video_codec: &str,
    bitrate_kbps: u32,
    max_side: u32,
    max_fps: u32,
    start_ms: u64,
    duration_ms: u64,
    audio_codec: Option<&str>,
    audio_kbps: u32,
    progress: Progress,
    progress_user: *mut c_void,
    cancel: Cancel,
    cancel_user: *mut c_void,
) -> Result<bool> {
    let mut input_context = crate::decode::open_input(input, cancel, cancel_user)?;
    let base_us = input_start(&input_context);
    let (video_index, video_time_base, video_rate, parameters) = {
        let stream = input_context
            .streams()
            .best(ffmpeg::media::Type::Video)
            .context("Video stream missing")?;
        (
            stream.index(),
            stream.time_base(),
            source_rate(&stream),
            stream.parameters(),
        )
    };
    let mut context = ffmpeg::codec::Context::from_parameters(parameters)?;
    context.set_threading(ffmpeg::codec::threading::Config::count(4));
    let mut video_decoder = context.decoder().video().context("Open video decoder")?;
    let (source_width, source_height) = (video_decoder.width(), video_decoder.height());
    anyhow::ensure!(
        source_width > 0 && source_height > 0 && source_width <= 8192 && source_height <= 8192,
        "Video dimensions out of bounds"
    );
    let source_format = video_decoder.format();
    anyhow::ensure!(
        source_format != ffmpeg::format::Pixel::None,
        "Unknown pixel format"
    );
    let target = target_size(source_width, source_height, max_side);
    let rate = capped_rate(video_rate, max_fps);
    let start_us = base_us.saturating_add(
        i64::try_from(start_ms)
            .unwrap_or(i64::MAX)
            .saturating_mul(1_000),
    );
    let end_us = (duration_ms > 0).then(|| {
        start_us.saturating_add(
            i64::try_from(duration_ms)
                .unwrap_or(i64::MAX)
                .saturating_mul(1_000),
        )
    });
    if start_ms > 0 {
        // Keyframe at or before the requested instant; earlier frames are
        // dropped by `VideoTrack`, so the cut stays frame accurate.
        let _ = input_context.seek(start_us, ..start_us);
    }
    let total_us = match end_us {
        Some(end) => (end - start_us).max(0) as u64,
        None => {
            // SAFETY: the input context is open for this synchronous call.
            let duration = unsafe { (*input_context.as_ptr()).duration };
            if duration == ffmpeg::ffi::AV_NOPTS_VALUE || duration <= 0 {
                0
            } else {
                ((duration as f64 * 1_000_000. / f64::from(ffmpeg::ffi::AV_TIME_BASE)) as u64)
                    .saturating_sub(start_ms.saturating_mul(1_000))
            }
        }
    };

    let mut output_context = ffmpeg::format::output_as(output, container)?;
    let global_header = output_context
        .format()
        .flags()
        .contains(ffmpeg::format::flag::Flags::GLOBAL_HEADER);
    let video_stream = output_context
        .add_stream(
            ffmpeg::encoder::find_by_name(video_codec)
                .with_context(|| format!("Video encoder unavailable: {video_codec}"))?,
        )?
        .index();
    {
        let mut stream = output_context
            .stream_mut(video_stream)
            .context("Video output stream missing")?;
        stream.set_time_base((rate.denominator(), rate.numerator()));
    }
    let mut video = VideoTrack {
        encoder: open_video(
            video_codec,
            target.0,
            target.1,
            rate,
            bitrate_kbps,
            global_header,
        )?,
        stream: video_stream,
        time_base: video_time_base,
        encoder_base: Rational(rate.denominator(), rate.numerator()),
        rate,
        start_us,
        end_us,
        source: (source_width, source_height, source_format),
        target,
        scaler: None,
        scaler_source: None,
        next: 0,
        last_report_us: None,
    };
    {
        let mut stream = output_context
            .stream_mut(video_stream)
            .context("Video output stream missing")?;
        stream.set_parameters(&video.encoder);
    }

    let mut audio_input: Option<AudioInput> = None;
    let mut audio_track: Option<AudioTrack> = None;
    if let Some(name) = audio_codec.filter(|name| !name.is_empty()) {
        if let Some(stream) = input_context.streams().best(ffmpeg::media::Type::Audio) {
            let index = stream.index();
            let time_base = stream.time_base();
            let mut context = ffmpeg::codec::Context::from_parameters(stream.parameters())?;
            context.set_threading(ffmpeg::codec::threading::Config::count(2));
            let decoder = context.decoder().audio().context("Open audio decoder")?;
            let rate = match decoder.rate() {
                8_000..=96_000 => decoder.rate(),
                _ => 48_000,
            };
            let channels = match decoder.channel_layout().channels() {
                0 => i32::from(decoder.channels()),
                count => count,
            };
            let layout = ChannelLayout::default(if (1..=8).contains(&channels) {
                channels
            } else {
                2
            });
            let stream_index = output_context
                .add_stream(
                    ffmpeg::encoder::find_by_name(name)
                        .with_context(|| format!("Audio encoder unavailable: {name}"))?,
                )?
                .index();
            {
                let mut stream = output_context
                    .stream_mut(stream_index)
                    .context("Audio output stream missing")?;
                stream.set_time_base((1, rate as i32));
            }
            let encoder = open_audio(name, rate, layout, audio_kbps, global_header, SAMPLE)?;
            anyhow::ensure!(
                encoder.frame_size() > 0,
                "Audio encoder frame size unavailable"
            );
            let frame_size = encoder.frame_size() as usize;
            {
                let mut stream = output_context
                    .stream_mut(stream_index)
                    .context("Audio output stream missing")?;
                stream.set_parameters(&encoder);
            }
            audio_track = Some(AudioTrack {
                encoder,
                stream: stream_index,
                time_base,
                encoder_base: Rational(1, rate as i32),
                rate,
                start_us,
                end_us,
                layout,
                resampler: None,
                buffer: (0..layout.channels().max(0) as usize)
                    .map(|_| Vec::with_capacity(frame_size * 2))
                    .collect(),
                emitted: 0,
                frame_size,
            });
            audio_input = Some(AudioInput { index, decoder });
        }
    }

    let mut options = ffmpeg::Dictionary::new();
    if container == "mp4" {
        // Publish the index at the front so a partially downloaded file plays.
        options.set("movflags", "+faststart");
    }
    output_context
        .write_header_with(options)
        .context("Write output header")?;
    let mut muxer = Muxer {
        output: &mut output_context,
        progress,
        user: progress_user,
        total_us,
    };

    let mut range_done = false;
    loop {
        if unsafe { cancel(cancel_user) } != 0 {
            return Ok(false);
        }
        let mut packet = ffmpeg::Packet::empty();
        match packet.read(&mut input_context) {
            Err(ffmpeg::Error::Eof) => break,
            Err(error) => return Err(anyhow::Error::from(error).context("Read packet")),
            Ok(()) => {}
        }
        if packet.stream() == video_index {
            video_decoder
                .send_packet(&packet)
                .context("Send video packet")?;
            match drain_video(
                &mut video_decoder,
                &mut video,
                &mut muxer,
                cancel,
                cancel_user,
            )? {
                Step::Cancelled => return Ok(false),
                Step::Done => {
                    range_done = true;
                    break;
                }
                Step::More => {}
            }
        } else if let (Some(input), Some(track)) = (audio_input.as_mut(), audio_track.as_mut()) {
            if packet.stream() != input.index {
                continue;
            }
            input
                .decoder
                .send_packet(&packet)
                .context("Send audio packet")?;
            if !drain_audio(&mut input.decoder, track, &mut muxer, cancel, cancel_user)? {
                return Ok(false);
            }
        }
    }
    if !range_done {
        video_decoder.send_eof().context("Finish video decoder")?;
        if matches!(
            drain_video(
                &mut video_decoder,
                &mut video,
                &mut muxer,
                cancel,
                cancel_user,
            )?,
            Step::Cancelled
        ) {
            return Ok(false);
        }
    }
    if let (Some(input), Some(track)) = (audio_input.as_mut(), audio_track.as_mut()) {
        input.decoder.send_eof().context("Finish audio decoder")?;
        if !drain_audio(&mut input.decoder, track, &mut muxer, cancel, cancel_user)? {
            return Ok(false);
        }
        track.finish(&mut muxer)?;
    }
    video.finish(&mut muxer)?;
    if unsafe { cancel(cancel_user) } != 0 {
        return Ok(false);
    }
    if total_us > 0 {
        muxer.report(total_us);
    }
    muxer
        .output
        .write_trailer()
        .context("Finish output container")?;
    Ok(true)
}

/// Convert `input` into `output` (the container follows the extension).
/// `max_side` bounds the longest side (0 keeps the source size), `max_fps`
/// caps the cadence (0 keeps it), `start_ms`/`duration_ms` cut the range
/// (`duration_ms == 0` runs to the end). Cancellation returns `Ok(())` with no
/// visible output, like the audio and remux entry points.
#[allow(clippy::too_many_arguments)]
pub fn encode(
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
    progress: Progress,
    progress_user: *mut c_void,
    cancel: Cancel,
    cancel_user: *mut c_void,
) -> Result<()> {
    anyhow::ensure!(input.is_file(), "A local regular file is required");
    anyhow::ensure!(
        VIDEO_ENCODERS
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(video_codec)),
        "Unsupported video encoder: {video_codec}"
    );
    let silent = audio_codec.is_empty() || audio_codec.eq_ignore_ascii_case("none");
    anyhow::ensure!(
        silent
            || AUDIO_ENCODERS.iter().any(
                |(name, _, format)| *format == SAMPLE && name.eq_ignore_ascii_case(audio_codec)
            ),
        "Unsupported audio encoder: {audio_codec}"
    );
    anyhow::ensure!(
        (24..=50_000).contains(&bitrate_kbps),
        "Unsupported video bitrate"
    );
    anyhow::ensure!(
        silent || (6..=512).contains(&audio_kbps),
        "Unsupported audio bitrate"
    );
    anyhow::ensure!(
        start_ms <= 24 * 60 * 60 * 1000 && duration_ms <= 24 * 60 * 60 * 1000,
        "Invalid video range"
    );
    anyhow::ensure!(
        max_side == 0 || (16..=8192).contains(&max_side),
        "Invalid side limit"
    );
    anyhow::ensure!(max_fps <= 240, "Invalid frame rate limit");
    if let (Ok(source), Ok(target)) = (fs::canonicalize(input), fs::canonicalize(output)) {
        anyhow::ensure!(source != target, "Input and output must differ");
    }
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
    let temporary = sibling_temporary(output);
    let completed = encode_into(
        input,
        &temporary,
        container(output),
        video_codec,
        bitrate_kbps,
        max_side,
        max_fps,
        start_ms,
        duration_ms,
        (!silent).then_some(audio_codec),
        audio_kbps,
        progress,
        progress_user,
        cancel,
        cancel_user,
    );
    let completed = match completed {
        Ok(value) => value,
        Err(_) if unsafe { cancel(cancel_user) } != 0 => {
            // Opening or reading a local input also polls the cancel callback;
            // an interrupt error is a clean cancellation, not a user failure.
            let _ = fs::remove_file(&temporary);
            return Ok(());
        }
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
    };
    if !completed {
        let _ = fs::remove_file(&temporary);
        return Ok(());
    }
    fs::rename(&temporary, output).with_context(|| {
        format!(
            "Publish encoded video {} -> {}",
            temporary.display(),
            output.display()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(output, fs::Permissions::from_mode(0o600))
            .context("Restrict encoded video permissions")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "sion-encode-test-{}-{}",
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

    struct Events {
        progress: Mutex<Vec<(u64, u64)>>,
    }

    unsafe extern "C" fn count_frames(user: *mut c_void, _: *const VideoFrame) -> i32 {
        let frames = unsafe { &mut *(user.cast::<u64>()) };
        *frames += 1;
        1
    }

    unsafe extern "C" fn record(user: *mut c_void, done: u64, total: u64) {
        let events = unsafe { &*(user.cast::<Events>()) };
        events.progress.lock().unwrap().push((done, total));
    }

    #[allow(clippy::too_many_arguments)]
    fn convert(
        input: &Path,
        output: &Path,
        codec: &str,
        kbps: u32,
        side: u32,
        fps: u32,
        start: u64,
        duration: u64,
    ) -> Vec<(u64, u64)> {
        let mut events = Events {
            progress: Mutex::new(Vec::new()),
        };
        encode(
            input,
            output,
            codec,
            kbps,
            side,
            fps,
            start,
            duration,
            "aac",
            96,
            record,
            (&mut events as *mut Events).cast(),
            never_cancel,
            std::ptr::null_mut(),
        )
        .unwrap();
        events.progress.into_inner().unwrap()
    }

    /// Codec, dimensions, cadence and duration of the first video stream.
    fn video_stream(path: &Path) -> (ffmpeg::codec::Id, u32, u32, Rational, u64) {
        let input = crate::decode::open_input(path, never_cancel, std::ptr::null_mut()).unwrap();
        let stream = input.streams().best(ffmpeg::media::Type::Video).unwrap();
        let codec = stream.parameters().id();
        let (width, height, rate) = {
            let context = ffmpeg::codec::Context::from_parameters(stream.parameters()).unwrap();
            let decoder = context.decoder().video().unwrap();
            (decoder.width(), decoder.height(), stream.avg_frame_rate())
        };
        let duration = crate::decode::info(path).unwrap().duration_ms;
        (codec, width, height, rate, duration)
    }

    #[test]
    fn lists_only_encoders_that_actually_open_here() {
        let list = encoders().unwrap();
        let usable = |kind: &str| {
            list[kind]
                .as_array()
                .unwrap()
                .iter()
                .filter(|entry| entry["usable"] == true)
                .filter_map(|entry| entry["name"].as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        };
        let video = usable("video");
        assert!(video.contains(&"libsvtav1".to_owned()), "{list}");
        let audio = usable("audio");
        assert!(audio.contains(&"aac".to_owned()), "{list}");
        // The bounded audio entry point encodes through libopus; it must be
        // probed with the packed s16 format it accepts, not the conversion's
        // planar f32.
        assert!(audio.contains(&"libopus".to_owned()), "{list}");
        // At least one H.264 or MPEG-4 path must exist as a fallback; which one
        // depends on the FFmpeg the module resolves (OpenH264 is absent from
        // the distribution build on this machine).
        assert!(
            video
                .iter()
                .any(|name| name == "libopenh264" || name == "mpeg4"),
            "{list}"
        );
        // The LGPL build has no x264: it must never be advertised.
        assert!(!video.iter().any(|name| name == "libx264"), "{list}");
        assert_eq!(list["hardware"]["supported"], false);
        // Refused encoders keep the reason, so a caller can log it.
        for kind in ["video", "audio"] {
            for entry in list[kind].as_array().unwrap() {
                assert_eq!(entry["usable"], entry["error"].is_null(), "{list}");
            }
        }
    }

    #[test]
    fn encodes_a_short_file_the_native_probe_reads_back() {
        let directory = Scratch::new();
        let source = fixture("fixture-av-320x240.mp4");
        let target = directory.path().join("short.mp4");
        let progress = convert(&source, &target, "libsvtav1", 400, 0, 0, 0, 0);
        let (codec, width, height, rate, duration) = video_stream(&target);
        assert_eq!(codec, ffmpeg::codec::Id::AV1, "codec de sortie");
        assert_eq!((width, height), (320, 240));
        assert!(
            duration.abs_diff(2_000) <= 100,
            "durée encodée : {duration} ms"
        );
        assert_eq!(rate, Rational(25, 1));
        let info = crate::decode::info(&target).unwrap();
        assert_eq!(info.audio, 1, "audio AAC présent");
        // A regular progress report, from zero to the requested range.
        assert!(progress.len() >= 2, "progression : {progress:?}");
        assert_eq!(progress.first().unwrap().0, 0);
        assert_eq!(progress.last().unwrap().0, 2_000_000);
        assert!(progress.iter().all(|(done, total)| *done <= *total));
        assert_eq!(&fs::read(&target).unwrap()[4..8], b"ftyp");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    /// MPEG-4 honours a target its content can reach; AV1 on a 320x180
    /// synthetic clip cannot go below its minimum-QP floor (~380 kbit/s) and
    /// overshoots any lower target, exactly like the external encoder did
    /// (measured: `ffmpeg -c:v libsvtav1 -b:v 300k` also produced 500 kbit/s).
    /// The AV1 acceptance band is measured on the 60 s 1080p reel instead.
    #[test]
    fn keeps_the_requested_bitrate_within_fifteen_percent() {
        let directory = Scratch::new();
        let source = fixture("fixture-av.mp4");
        let target = directory.path().join("bitrate.mp4");
        convert(&source, &target, "mpeg4", 1_000, 0, 0, 0, 0);
        let duration = crate::decode::info(&target).unwrap().duration_ms as f64 / 1000.;
        let kbps = fs::metadata(&target).unwrap().len() as f64 * 8. / duration / 1000.;
        let expected = 1_000. + 96.;
        assert!(
            (kbps - expected).abs() <= expected * 0.15,
            "débit {kbps:.0} kbit/s pour {expected:.0} visés"
        );
    }

    #[test]
    fn scales_and_drops_frames_for_the_side_and_rate_limits() {
        let directory = Scratch::new();
        let source = fixture("fixture-av-320x240.mp4");
        let target = directory.path().join("bounded.mp4");
        convert(&source, &target, "mpeg4", 300, 160, 12, 500, 1_000);
        let (codec, width, height, rate, duration) = video_stream(&target);
        assert_eq!(codec, ffmpeg::codec::Id::MPEG4);
        assert_eq!((width, height), (160, 120));
        assert_eq!(rate, Rational(12, 1));
        assert!(
            duration.abs_diff(1_000) <= 120,
            "plage encodée : {duration} ms"
        );
    }

    #[test]
    fn writes_matroska_when_the_extension_asks_for_it() {
        let directory = Scratch::new();
        let source = fixture("fixture-av-320x240.mp4");
        let target = directory.path().join("converted.mkv");
        convert(&source, &target, "mpeg4", 300, 0, 0, 0, 0);
        assert_eq!(&fs::read(&target).unwrap()[..4], &[0x1a, 0x45, 0xdf, 0xa3]);
        let info = crate::decode::info(&target).unwrap();
        assert_eq!((info.width, info.height), (320, 240));
        assert_eq!(info.audio, 1);
        assert!(
            info.duration_ms.abs_diff(2_000) <= 100,
            "durée MKV : {} ms",
            info.duration_ms
        );
    }

    #[test]
    fn cancellation_never_leaves_a_partial_output() {
        let directory = Scratch::new();
        let source = fixture("fixture-av.mp4");
        let target = directory.path().join("cancelled.mp4");
        let calls = Mutex::new(0u32);
        unsafe extern "C" fn cancel_later(user: *mut c_void) -> i32 {
            let calls = unsafe { &*(user.cast::<Mutex<u32>>()) };
            let mut calls = calls.lock().unwrap();
            *calls += 1;
            // Opening, reading and every tenth frame poll it: stop quickly.
            i32::from(*calls > 12)
        }
        encode(
            &source,
            &target,
            "libsvtav1",
            500,
            0,
            0,
            0,
            0,
            "aac",
            96,
            never_progress,
            std::ptr::null_mut(),
            cancel_later,
            (&calls as *const Mutex<u32>).cast_mut().cast(),
        )
        .unwrap();
        assert!(!target.exists(), "aucune sortie après annulation");
        let leftovers = fs::read_dir(directory.path())
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert!(leftovers.is_empty(), "fichiers restants : {leftovers:?}");
    }

    #[test]
    fn rejects_an_unknown_encoder_and_an_invalid_range() {
        let directory = Scratch::new();
        let source = fixture("fixture-av-320x240.mp4");
        let target = directory.path().join("refused.mp4");
        for (codec, bitrate, side, fps, start, duration) in [
            ("libx264", 400, 0, 0, 0, 0),
            ("libsvtav1", 1, 0, 0, 0, 0),
            ("libsvtav1", 400, 4, 0, 0, 0),
            ("libsvtav1", 400, 0, 1_000, 0, 0),
            ("libsvtav1", 400, 0, 0, 0, 24 * 60 * 60 * 1000 + 1),
        ] {
            let error = encode(
                &source,
                &target,
                codec,
                bitrate,
                side,
                fps,
                start,
                duration,
                "aac",
                96,
                never_progress,
                std::ptr::null_mut(),
                never_cancel,
                std::ptr::null_mut(),
            )
            .unwrap_err();
            assert!(
                !target.exists(),
                "refus {codec}/{bitrate} ne doit rien écrire ({error})"
            );
        }
    }

    /// Machine measurement, not part of the suite: converts the file named by
    /// `SION_ENCODE_IN` into `SION_ENCODE_OUT` with the policy values in
    /// `SION_ENCODE_KBPS` / `SION_ENCODE_CODEC`, prints the real time, the CPU
    /// time and the resulting size.
    /// `SION_ENCODE_IN=… SION_ENCODE_OUT=… cargo test --lib encode::tests::measure
    /// -- --ignored --nocapture`
    #[test]
    #[ignore = "machine réelle : fixture volumineuse et mesure de temps"]
    fn measures_a_conversion_on_this_machine() {
        let input = std::env::var("SION_ENCODE_IN").expect("SION_ENCODE_IN");
        let output = std::env::var("SION_ENCODE_OUT").expect("SION_ENCODE_OUT");
        let codec = std::env::var("SION_ENCODE_CODEC").unwrap_or_else(|_| "libsvtav1".into());
        let kbps = std::env::var("SION_ENCODE_KBPS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(3_200);
        let side = std::env::var("SION_ENCODE_SIDE")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        let start = std::time::Instant::now();
        let mut events = Events {
            progress: Mutex::new(Vec::new()),
        };
        encode(
            Path::new(&input),
            Path::new(&output),
            &codec,
            kbps,
            side,
            0,
            0,
            0,
            "aac",
            96,
            record,
            (&mut events as *mut Events).cast(),
            never_cancel,
            std::ptr::null_mut(),
        )
        .unwrap();
        let elapsed = start.elapsed();
        let info = crate::decode::info(Path::new(&output)).unwrap();
        let size = fs::metadata(&output).unwrap().len();
        // The same module that produced the file reads it back: metadata,
        // then real decoded frames through the player entry point.
        let mut frames = 0u64;
        crate::decode::video(
            Path::new(&output),
            Options {
                offset_ms: 0,
                max_width: 320,
                max_height: 240,
                fps: 12,
                blur: 0,
                looping: 0,
            },
            count_frames,
            never_cancel,
            (&mut frames as *mut u64).cast(),
        )
        .unwrap();
        println!(
            "{} {} kbit/s -> {} octets, {}x{} audio {}, {} ms, {:?} = {:.1} s, {} rapports, {} images relues",
            codec,
            kbps,
            size,
            info.width,
            info.height,
            info.audio,
            info.duration_ms,
            elapsed,
            elapsed.as_secs_f64(),
            events.progress.lock().unwrap().len(),
            frames
        );
    }

    #[test]
    fn bounds_the_longest_side_and_keeps_even_dimensions() {
        assert_eq!(target_size(1920, 1080, 0), (1920, 1080));
        assert_eq!(target_size(1920, 1080, 720), (720, 404));
        assert_eq!(target_size(1080, 1920, 720), (404, 720));
        assert_eq!(target_size(1921, 1081, 1080), (1080, 606));
        assert_eq!(target_size(320, 240, 160), (160, 120));
        // Never upscales a source already under the limit.
        assert_eq!(target_size(320, 240, 4000), (320, 240));
        assert_eq!(container(Path::new("a.mkv")), "matroska");
        assert_eq!(container(Path::new("a.webm")), "matroska");
        assert_eq!(container(Path::new("a.mp4")), "mp4");
        assert_eq!(container(Path::new("a")), "mp4");
        assert_eq!(capped_rate(Rational(30, 1), 0), Rational(30, 1));
        assert_eq!(capped_rate(Rational(30, 1), 12), Rational(12, 1));
        assert_eq!(capped_rate(Rational(12, 1), 30), Rational(12, 1));
    }
}
