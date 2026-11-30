//! Stream-copy remuxing and keyframe cuts for the versioned C ABI.
//!
//! Reproduces the post-processing `yt-dlp` used to delegate to the external
//! program:
//!
//! * `-i video -i audio -c copy -f matroska` (two downloaded streams),
//! * `-ss S -t D -c copy` (a requested excerpt),
//! * `-c:a aac` when an MP4 target receives a non-AAC track (Opus in MP4 is
//!   not read by every Matrix client; Tauri already publishes AAC in MP4).
//!
//! The cut seeks to the keyframe at or before `start_ms`. MP4 keeps the
//! leading keyframe preroll as a negative timestamp and hides it in an edit
//! list, so the presented duration is exactly `end_ms - start_ms`. Matroska
//! has no edit list: the excerpt starts at that keyframe and its timestamps are
//! rebased to zero, so it can begin up to one GOP early and last longer than
//! requested. MP4 is therefore the container for caller-visible exact ranges;
//! Matroska stays the default for full-length imports (no cut).
use crate::abi::*;
use anyhow::{Context, Result};
use ffmpeg_next as ffmpeg;
use ffmpeg_next::{Rational, Rescale};
use std::{
    collections::VecDeque,
    ffi::c_void,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const MP4_AUDIO_KBPS: u32 = 96;

unsafe extern "C" {
    // Not bound by ffmpeg-sys-next 9: a stream copy asks the *muxer* which
    // codecs it can store, never an encoder.
    fn avformat_query_codec(
        oformat: *const ffmpeg::ffi::AVOutputFormat,
        codec_id: ffmpeg::ffi::AVCodecID,
        std_compliance: std::ffi::c_int,
    ) -> std::ffi::c_int;
}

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
        .unwrap_or("remux");
    output.with_file_name(format!(
        ".{name}.{}.{}.part",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

/// One packet pulled from a demuxer, its timestamp already rebased to the
/// requested start, plus that same timestamp in microseconds for interleaving.
struct Fetched {
    packet: ffmpeg::Packet,
    stamp_us: i64,
}

fn copy_parameters(parameters: ffmpeg::codec::Parameters) -> ffmpeg::codec::Parameters {
    let mut parameters = parameters;
    // Matroska/MP4 reject a foreign codec tag copied from the source
    // container (`mp4a` in Matroska, `avc1` in MKV). The muxer picks its own.
    // SAFETY: the parameters object is owned by this call.
    unsafe {
        (*parameters.as_mut_ptr()).codec_tag = 0;
    }
    parameters
}

/// Repairs one packet's timestamps in the muxer's time base, the way
/// `fftools/ffmpeg_mux.c: mux_fixup_ts` does: some sources (X/Twitter
/// progressive MP4) carry a packet whose B-frame reordering leaves
/// `pts < dts`, which the mov muxer rejects with EINVAL. The FFmpeg CLI only
/// succeeds because fftools rewrites such packets before muxing; a stream copy
/// must repair them itself. Returns the corrected `(pts, dts)`.
///
/// 1. `dts > pts`: replace both by the median of `pts`, `dts` and
///    `last_dts + 1` (`av_clip64(last, pts - 1, dts - 1) + 1` upstream), which
///    is `pts` when there is no previous dts.
/// 2. Keep dts strictly increasing for the muxers that require it (mov):
///    `dts = last_dts + 1`, and pts follows when it would trail dts.
fn fix_timestamps(
    pts: Option<i64>,
    dts: Option<i64>,
    last_dts: Option<i64>,
) -> (Option<i64>, Option<i64>) {
    let Some(mut dts) = dts else {
        return (pts, None);
    };
    let mut pts = pts;
    if let Some(presented) = pts.filter(|presented| dts > *presented) {
        let guess = last_dts.map_or(presented, |last| {
            last.clamp(presented.saturating_sub(1), dts.saturating_sub(1)) + 1
        });
        pts = Some(guess);
        dts = guess;
    }
    if let Some(last) = last_dts {
        let min = last.saturating_add(1);
        if dts < min {
            dts = min;
            if pts.is_some_and(|presented| presented < min) {
                pts = Some(min);
            }
        }
    }
    (pts, Some(dts))
}

/// Copies one selected stream of one input into an output stream.
struct CopyReader {
    input: ffmpeg::format::context::Input,
    input_index: usize,
    output_index: usize,
    input_tb: Rational,
    output_tb: Rational,
    offset: i64,
    end: Option<i64>,
    /// Last dts handed to the muxer, in the output time base: the reference
    /// for the monotonic repair in `fix_timestamps`.
    last_dts: Option<i64>,
    done: bool,
}

impl CopyReader {
    fn open(
        path: &Path,
        media: ffmpeg::media::Type,
        label: &str,
        seek_us: i64,
        offset_us: i64,
        end_us: Option<i64>,
        output: &mut ffmpeg::format::context::Output,
        cancel: Cancel,
        user: *mut c_void,
    ) -> Result<Self> {
        let mut input = crate::decode::open_input(path, cancel, user)?;
        let stream = input
            .streams()
            .best(media)
            .with_context(|| format!("{label} stream missing"))?;
        let input_index = stream.index();
        let time_base = stream.time_base();
        let parameters = stream.parameters();
        // A stream copy never encodes: it must not require an encoder for the
        // source codec. `avformat_new_stream(ctx, NULL)` + `codecpar` is the
        // FFmpeg mapping of `-c copy`; asking `avcodec_find_encoder` made VP9
        // (and HEVC in the lite build) fail with "codec unavailable" even
        // though the muxer only has to store the packets.
        let output_index = {
            let mut output_stream = output.add_stream(None::<ffmpeg::Codec>)?;
            output_stream.set_parameters(copy_parameters(parameters));
            output_stream.set_time_base(time_base);
            output_stream.index()
        };
        let base_us = input_start(&input);
        let seek_abs = base_us.saturating_add(seek_us);
        if seek_us > 0 {
            // `..seek_abs` asks avformat_seek_file for the keyframe at or
            // before the requested instant, which is exactly a stream copy cut.
            let _ = input.seek(seek_abs, ..seek_abs);
        }
        let offset = base_us
            .saturating_add(offset_us)
            .rescale((1, 1_000_000), time_base);
        let end = end_us.map(|end| {
            base_us
                .saturating_add(end)
                .rescale((1, 1_000_000), time_base)
        });
        Ok(Self {
            input,
            input_index,
            output_index,
            input_tb: time_base,
            output_tb: time_base,
            offset,
            end,
            last_dts: None,
            done: false,
        })
    }

    fn next(&mut self, cancel: Cancel, user: *mut c_void) -> Result<Option<Fetched>> {
        if self.done {
            return Ok(None);
        }
        loop {
            if unsafe { cancel(user) } != 0 {
                return Ok(None);
            }
            let mut packet = ffmpeg::Packet::empty();
            match packet.read(&mut self.input) {
                Err(ffmpeg::Error::Eof) => {
                    self.done = true;
                    return Ok(None);
                }
                Err(error) => return Err(anyhow::Error::from(error).context("Read packet")),
                Ok(()) => {}
            }
            if packet.stream() != self.input_index {
                continue;
            }
            let Some(dts) = packet.dts().or_else(|| packet.pts()) else {
                continue;
            };
            if let Some(end) = self.end {
                // Decode order stops once every later packet presents after
                // the cut. Frames that present at/after the end are skipped,
                // which removes the B-frame reorder overrun from the duration;
                // a closed GOP keeps the previous frames independent of them.
                if dts >= end {
                    self.done = true;
                    return Ok(None);
                }
                let shown = packet.pts().unwrap_or(dts);
                if shown >= end {
                    continue;
                }
            }
            packet.set_pts(packet.pts().map(|pts| pts.saturating_sub(self.offset)));
            packet.set_dts(packet.dts().map(|dts| dts.saturating_sub(self.offset)));
            packet.set_stream(self.output_index);
            packet.set_position(-1);
            let stamp_us = dts
                .saturating_sub(self.offset)
                .rescale(self.input_tb, (1, 1_000_000));
            // Muxers may change the stream time base in write_header
            // (Matroska forces milliseconds); packets must follow it.
            packet.rescale_ts(self.input_tb, self.output_tb);
            // Repair pts < dts and non-monotonic dts in the muxer's time base,
            // exactly where fftools does it (see `fix_timestamps`).
            let (pts, dts) = fix_timestamps(packet.pts(), packet.dts(), self.last_dts);
            packet.set_pts(pts);
            packet.set_dts(dts);
            if let Some(dts) = dts {
                self.last_dts = Some(dts);
            }
            return Ok(Some(Fetched { packet, stamp_us }));
        }
    }
}

fn source_layout(frame: &ffmpeg::frame::Audio) -> Result<ffmpeg::ChannelLayout> {
    let layout = frame.channel_layout();
    if !layout.is_empty() {
        return Ok(layout);
    }
    anyhow::ensure!(frame.channels() > 0, "Unsupported channel layout");
    Ok(ffmpeg::ChannelLayout::default(i32::from(frame.channels())))
}

const AAC_SAMPLE: ffmpeg::format::Sample =
    ffmpeg::format::Sample::F32(ffmpeg::format::sample::Type::Planar);

/// Decodes the selected audio stream, resamples it to planar float and feeds
/// an AAC encoder. Encoded packets wait in `queue` until the video writer has
/// reached their timestamp, which keeps the MP4 sample tables ordered.
struct AacEncoder {
    input: ffmpeg::format::context::Input,
    decoder: ffmpeg::decoder::audio::Audio,
    input_index: usize,
    time_base: Rational,
    encoder: ffmpeg::codec::encoder::audio::Encoder,
    resampler: Option<ffmpeg::software::resampling::Context>,
    output_index: usize,
    output_tb: Rational,
    rate: u32,
    layout: ffmpeg::ChannelLayout,
    target_us: i64,
    end_us: Option<i64>,
    emitted: u64,
    frame_size: usize,
    buffer: Vec<Vec<f32>>,
    queue: VecDeque<Fetched>,
    eof: bool,
    finished: bool,
}

impl AacEncoder {
    fn open(
        path: &Path,
        start_us: i64,
        end_us: Option<i64>,
        output: &mut ffmpeg::format::context::Output,
        cancel: Cancel,
        user: *mut c_void,
    ) -> Result<Self> {
        let mut input = crate::decode::open_input(path, cancel, user)?;
        let stream = input
            .streams()
            .best(ffmpeg::media::Type::Audio)
            .context("Audio stream missing")?;
        let input_index = stream.index();
        let time_base = stream.time_base();
        let mut context = ffmpeg::codec::Context::from_parameters(stream.parameters())?;
        context.set_threading(ffmpeg::codec::threading::Config::count(1));
        let decoder = context.decoder().audio().context("Open decoder")?;
        let rate = match decoder.rate() {
            8_000..=96_000 => decoder.rate(),
            _ => 48_000,
        };
        let channels = match decoder.channel_layout().channels() {
            0 => i32::from(decoder.channels()),
            count => count,
        };
        let layout = ffmpeg::ChannelLayout::default(if (1..=8).contains(&channels) {
            channels
        } else {
            2
        });
        let codec = ffmpeg::encoder::find_by_name("aac").context("AAC encoder unavailable")?;
        let global_header = output
            .format()
            .flags()
            .contains(ffmpeg::format::flag::Flags::GLOBAL_HEADER);
        let output_index = {
            let mut output_stream = output.add_stream(codec)?;
            output_stream.set_time_base((1, rate as i32));
            let encoder_context = ffmpeg::codec::Context::new_with_codec(codec);
            let mut encoder = encoder_context.encoder().audio()?;
            if global_header {
                encoder.set_flags(ffmpeg::codec::flag::Flags::GLOBAL_HEADER);
            }
            encoder.set_rate(rate as i32);
            encoder.set_channel_layout(layout);
            encoder.set_format(AAC_SAMPLE);
            encoder.set_bit_rate(MP4_AUDIO_KBPS as usize * 1000);
            encoder.set_time_base((1, rate as i32));
            let encoder = encoder.open().context("Open AAC encoder")?;
            output_stream.set_parameters(&encoder);
            (output_stream.index(), encoder)
        };
        let (output_index, encoder) = output_index;
        let frame_size = encoder.frame_size() as usize;
        anyhow::ensure!(frame_size > 0, "AAC encoder frame size unavailable");
        let base_us = input_start(&input);
        let start_abs = base_us.saturating_add(start_us);
        if start_us > 0 {
            let _ = input.seek(start_abs, ..start_abs);
        }
        Ok(Self {
            input,
            decoder,
            input_index,
            time_base,
            encoder,
            resampler: None,
            output_index,
            output_tb: (1, rate as i32).into(),
            rate,
            layout,
            target_us: start_abs,
            end_us: end_us.map(|end| base_us.saturating_add(end)),
            emitted: 0,
            frame_size,
            buffer: (0..layout.channels().max(0) as usize)
                .map(|_| Vec::with_capacity(frame_size * 2))
                .collect(),
            queue: VecDeque::new(),
            eof: false,
            finished: false,
        })
    }

    fn packets(&mut self) -> Result<()> {
        loop {
            let mut packet = ffmpeg::Packet::empty();
            match self.encoder.receive_packet(&mut packet) {
                Ok(()) => {
                    let pts = packet.pts().or_else(|| packet.dts());
                    packet.set_stream(self.output_index);
                    packet.set_position(-1);
                    let stamp_us = pts
                        .unwrap_or(0)
                        .rescale((1, self.rate as i32), (1, 1_000_000));
                    packet.rescale_ts((1, self.rate as i32), self.output_tb);
                    self.queue.push_back(Fetched {
                        packet,
                        stamp_us,
                    });
                }
                Err(ffmpeg::Error::Eof) => return Ok(()),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                    return Ok(())
                }
                Err(error) => {
                    return Err(anyhow::Error::from(error).context("Receive encoded packet"))
                }
            }
        }
    }

    fn room(&self) -> usize {
        self.end_us
            .map(|end| {
                let limit = (((end - self.target_us).max(0) as f64 * f64::from(self.rate))
                    / 1_000_000.)
                    .round() as usize;
                let pending = self.buffer.first().map_or(0, Vec::len);
                limit.saturating_sub(self.emitted as usize + pending)
            })
            .unwrap_or(usize::MAX)
    }

    fn emit(&mut self, frame: &ffmpeg::frame::Audio, skip: usize) -> Result<()> {
        let total = frame.samples();
        let offset = skip.min(total);
        let take = (total - offset).min(self.room());
        if take == 0 {
            return Ok(());
        }
        for (channel, buffer) in self.buffer.iter_mut().enumerate() {
            let plane = frame.plane::<f32>(channel);
            buffer.extend_from_slice(&plane[offset..offset + take]);
        }
        self.drain(false)
    }

    /// The native AAC encoder only accepts full 1024-sample frames, except for
    /// the very last one, so samples are buffered per channel.
    fn drain(&mut self, last: bool) -> Result<()> {
        loop {
            let pending = self.buffer.first().map_or(0, Vec::len);
            let count = if pending >= self.frame_size {
                self.frame_size
            } else if last && pending > 0 {
                pending
            } else {
                return Ok(());
            };
            let mut frame = ffmpeg::frame::Audio::new(AAC_SAMPLE, count, self.layout);
            frame.set_rate(self.rate);
            frame.set_pts(Some(self.emitted as i64));
            for (channel, buffer) in self.buffer.iter_mut().enumerate() {
                frame.plane_mut::<f32>(channel)[..count].copy_from_slice(&buffer[..count]);
                buffer.drain(..count);
            }
            self.encoder
                .send_frame(&frame)
                .context("Feed AAC encoder")?;
            self.emitted += count as u64;
            self.packets()?;
        }
    }

    fn frame(&mut self, frame: &mut ffmpeg::frame::Audio) -> Result<()> {
        let time_us = frame
            .timestamp()
            .or_else(|| frame.pts())
            .map(|pts| pts.rescale(self.time_base, (1, 1_000_000)));
        if self.end_us.is_some_and(|end| time_us.is_some_and(|time| time >= end)) {
            self.finished = true;
            return Ok(());
        }
        if self.room() == 0 {
            self.finished = true;
            return Ok(());
        }
        let mut skip = 0usize;
        if let Some(time_us) = time_us {
            if time_us < self.target_us {
                skip = (((self.target_us - time_us) as f64 * f64::from(self.rate)) / 1_000_000.)
                    .round() as usize;
            }
        }
        if self.resampler.is_none() {
            anyhow::ensure!(
                frame.format() != ffmpeg::format::Sample::None,
                "Unknown sample format"
            );
            self.resampler = Some(ffmpeg::software::resampling::Context::get(
                frame.format(),
                source_layout(frame)?,
                frame.rate(),
                AAC_SAMPLE,
                self.layout,
                self.rate,
            )?);
        }
        let resampler = self.resampler.as_mut().unwrap();
        let capacity = (frame.samples() as u64 * u64::from(self.rate))
            .div_ceil(u64::from(frame.rate())) as usize
            + 256;
        let mut output = ffmpeg::frame::Audio::new(AAC_SAMPLE, capacity, self.layout);
        output.set_rate(self.rate);
        let _ = resampler.run(frame, &mut output)?;
        self.emit(&output, skip)
    }

    fn fill(&mut self, until_us: i64) -> Result<()> {
        while !self.finished
            && !self.eof
            && self
                .queue
                .back()
                .is_none_or(|packet| packet.stamp_us < until_us)
        {
            let mut packet = ffmpeg::Packet::empty();
            match packet.read(&mut self.input) {
                Err(ffmpeg::Error::Eof) => {
                    self.eof = true;
                    break;
                }
                Err(error) => return Err(anyhow::Error::from(error).context("Read packet")),
                Ok(()) => {}
            }
            if packet.stream() != self.input_index {
                continue;
            }
            self.decoder
                .send_packet(&packet)
                .context("Send decoder packet")?;
            let mut frame = ffmpeg::frame::Audio::empty();
            loop {
                match self.decoder.receive_frame(&mut frame) {
                    Ok(()) => self.frame(&mut frame)?,
                    Err(ffmpeg::Error::Eof) => {
                        self.eof = true;
                        break;
                    }
                    Err(ffmpeg::Error::Other { errno })
                        if errno == ffmpeg::error::EAGAIN =>
                    {
                        break
                    }
                    Err(error) => {
                        return Err(anyhow::Error::from(error).context("Receive decoded frame"))
                    }
                }
                if self.finished {
                    break;
                }
            }
        }
        Ok(())
    }

    fn write_until(
        &mut self,
        until_us: i64,
        output: &mut ffmpeg::format::context::Output,
    ) -> Result<()> {
        while self
            .queue
            .front()
            .is_some_and(|packet| packet.stamp_us <= until_us)
        {
            let packet = self.queue.pop_front().unwrap();
            packet
                .packet
                .write_interleaved(output)
                .context("Write encoded audio packet")?;
        }
        Ok(())
    }

    fn finish(&mut self, output: &mut ffmpeg::format::context::Output) -> Result<()> {
        if !self.finished && !self.eof {
            self.fill(i64::MAX)?;
        }
        if !self.eof {
            self.decoder.send_eof().context("Finish decoder")?;
            let mut frame = ffmpeg::frame::Audio::empty();
            loop {
                match self.decoder.receive_frame(&mut frame) {
                    Ok(()) => self.frame(&mut frame)?,
                    Err(ffmpeg::Error::Eof) => break,
                    Err(ffmpeg::Error::Other { errno })
                        if errno == ffmpeg::error::EAGAIN =>
                    {
                        break
                    }
                    Err(error) => {
                        return Err(anyhow::Error::from(error).context("Receive decoded frame"))
                    }
                }
                if self.finished {
                    break;
                }
            }
        }
        if !self.finished {
            let mut resampler = self.resampler.take();
            if let Some(resampler) = resampler.as_mut() {
                for _ in 0..4096 {
                    let mut output = ffmpeg::frame::Audio::new(AAC_SAMPLE, 4096, self.layout);
                    output.set_rate(self.rate);
                    let _ = resampler.flush(&mut output)?;
                    if output.samples() == 0 {
                        break;
                    }
                    self.emit(&output, 0)?;
                }
            }
            self.resampler = resampler;
        }
        self.drain(true)?;
        self.encoder.send_eof().context("Finish AAC encoder")?;
        self.packets()?;
        while let Some(packet) = self.queue.pop_front() {
            packet
                .packet
                .write_interleaved(output)
                .context("Write encoded audio packet")?;
        }
        Ok(())
    }
}

/// The keyframe at or before `start_us` really used by a stream copy. MP4
/// hides the preroll in an edit list (exact range); Matroska has no edit list,
/// so the cut starts at this keyframe and its timestamps are rebased to it.
fn keyframe_start_us(
    video: &Path,
    start_us: i64,
    cancel: Cancel,
    user: *mut c_void,
) -> Result<i64> {
    if start_us == 0 {
        return Ok(0);
    }
    let mut input = crate::decode::open_input(video, cancel, user)?;
    let stream = input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .context("Video stream missing")?;
    let index = stream.index();
    let time_base = stream.time_base();
    let base_us = input_start(&input);
    let seek_abs = base_us.saturating_add(start_us);
    let _ = input.seek(seek_abs, ..seek_abs);
    loop {
        if unsafe { cancel(user) } != 0 {
            return Ok(start_us);
        }
        let mut packet = ffmpeg::Packet::empty();
        match packet.read(&mut input) {
            Err(ffmpeg::Error::Eof) => return Ok(start_us),
            Err(error) => return Err(anyhow::Error::from(error).context("Read packet")),
            Ok(()) => {}
        }
        if packet.stream() != index {
            continue;
        }
        if let Some(pts) = packet.pts().or_else(|| packet.dts()) {
            return Ok(pts.rescale(time_base, (1, 1_000_000)) - base_us);
        }
    }
}

fn audio_codec(path: &Path, cancel: Cancel, user: *mut c_void) -> Result<Option<ffmpeg::codec::Id>> {
    let input = crate::decode::open_input(path, cancel, user)?;
    Ok(input
        .streams()
        .best(ffmpeg::media::Type::Audio)
        .map(|stream| stream.parameters().id()))
}

/// The real question for a stream copy: does the muxer accept this codec, not
/// "is there an encoder for it". `avformat_query_codec` answers from the
/// muxer tables (mov: VP9/AV1/HEVC/H.264/AAC/Opus; matroska: nearly all).
/// A muxer without a `query_codec` callback reports "unknown" (negative), so
/// only a definite 0 is treated as a refusal.
fn container_accepts(
    output: &ffmpeg::format::context::Output,
    codec: ffmpeg::codec::Id,
) -> bool {
    // SAFETY: `output` owns a live AVFormatContext whose `oformat` was set by
    // avformat_alloc_output_context2; the call only reads its codec tables.
    unsafe { avformat_query_codec(output.format().as_ptr(), codec.into(), 0) != 0 }
}

#[allow(clippy::too_many_arguments)]
fn remux_into(
    video: &Path,
    audio: Option<&Path>,
    start_ms: u64,
    end_ms: u64,
    container: &str,
    temporary: &Path,
    progress: Progress,
    progress_user: *mut c_void,
    cancel: Cancel,
    cancel_user: *mut c_void,
) -> Result<bool> {
    let mp4 = container.eq_ignore_ascii_case("mp4");
    let start_us = i64::try_from(start_ms)
        .unwrap_or(i64::MAX)
        .saturating_mul(1_000);
    let end_us = (end_ms > 0).then(|| {
        i64::try_from(end_ms)
            .unwrap_or(i64::MAX)
            .saturating_mul(1_000)
    });
    let video_input = crate::decode::open_input(video, cancel, cancel_user)?;
    let video_stream = video_input
        .streams()
        .best(ffmpeg::media::Type::Video)
        .context("Video stream missing")?;
    let video_codec = video_stream.parameters().id();
    let copy_offset_us = if mp4 {
        start_us
    } else {
        // Matroska has no edit list: start at the keyframe, rebase to it.
        keyframe_start_us(video, start_us, cancel, cancel_user)?
    };
    let total_us = end_us
        .map(|end| end.saturating_sub(copy_offset_us))
        .or_else(|| {
            let duration = video_input.duration();
            (duration > 0).then_some(duration.saturating_sub(copy_offset_us))
        })
        .unwrap_or(0)
        .max(0) as u64;
    drop(video_input);

    // The audio may live in the same file, but opening it a second time keeps
    // the video reader and the audio reader independent (both are local and
    // their headers are tiny).
    let audio_source = audio.unwrap_or(video);
    let audio_codec = audio_codec(audio_source, cancel, cancel_user)?;
    anyhow::ensure!(
        audio.is_none() || audio_codec.is_some(),
        "Audio stream missing"
    );
    let transcode = mp4
        && audio_codec.is_some_and(|codec| codec != ffmpeg::codec::Id::AAC);
    let keep_audio = audio_codec.is_some();

    let result = (|| -> Result<()> {
        let mut output = if mp4 {
            let mut options = ffmpeg::Dictionary::new();
            // Same layout as the Tauri conversion: the index is at the front.
            options.set("movflags", "+faststart");
            ffmpeg::format::output_as_with(&temporary, "mp4", options)
        } else {
            ffmpeg::format::output_as(&temporary, "matroska")
        }
        .context("Create output container")?;
        // The MP4/Matroska decision depends on the muxer, not on an encoder:
        // VP9/AV1/HEVC flow through the mov muxer as-is. Callers keep their
        // "cannot be stored in MP4" fallback on this message.
        anyhow::ensure!(
            !mp4 || container_accepts(&output, video_codec),
            "This video codec cannot be stored in MP4"
        );
        let mut video_reader = CopyReader::open(
            video,
            ffmpeg::media::Type::Video,
            "Video",
            start_us,
            copy_offset_us,
            end_us,
            &mut output,
            cancel,
            cancel_user,
        )?;
        let mut audio_reader = if keep_audio && !transcode {
            Some(CopyReader::open(
                audio_source,
                ffmpeg::media::Type::Audio,
                "Audio",
                start_us,
                copy_offset_us,
                end_us,
                &mut output,
                cancel,
                cancel_user,
            )?)
        } else {
            None
        };
        let mut aac = if transcode {
            Some(AacEncoder::open(
                audio_source,
                start_us,
                end_us,
                &mut output,
                cancel,
                cancel_user,
            )?)
        } else {
            None
        };
        output.write_header().context("Write container header")?;
        // The muxer may have changed each stream's time base in write_header.
        video_reader.output_tb = output
            .stream(video_reader.output_index)
            .context("Video output stream missing")?
            .time_base();
        if let Some(reader) = &mut audio_reader {
            reader.output_tb = output
                .stream(reader.output_index)
                .context("Audio output stream missing")?
                .time_base();
        }
        if let Some(aac) = &mut aac {
            aac.output_tb = output
                .stream(aac.output_index)
                .context("AAC output stream missing")?
                .time_base();
        }
        let mut last_report = u64::MAX;
        let report = |done_us: u64, last: &mut u64| {
            let done = done_us.min(total_us);
            // At most one callback per 100 ms of media.
            if total_us > 0 && (done == 0 || done.saturating_sub(*last) >= 100_000 || done >= total_us)
            {
                *last = done;
                unsafe { progress(progress_user, done, total_us) };
            }
        };
        let mut next_video = video_reader.next(cancel, cancel_user)?;
        let mut next_audio = audio_reader
            .as_mut()
            .map(|reader| reader.next(cancel, cancel_user))
            .transpose()?
            .flatten();
        loop {
            if unsafe { cancel(cancel_user) } != 0 {
                return Ok(());
            }
            let take_video = match (&next_video, &next_audio) {
                (Some(video), Some(audio)) => video.stamp_us <= audio.stamp_us,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => break,
            };
            if take_video {
                let fetched = next_video.take().unwrap();
                if let Some(aac) = &mut aac {
                    aac.fill(fetched.stamp_us)?;
                    aac.write_until(fetched.stamp_us, &mut output)?;
                }
                report(fetched.stamp_us.max(0) as u64, &mut last_report);
                fetched
                    .packet
                    .write_interleaved(&mut output)
                    .context("Write video packet")?;
                next_video = video_reader.next(cancel, cancel_user)?;
            } else {
                let fetched = next_audio.take().unwrap();
                fetched
                    .packet
                    .write_interleaved(&mut output)
                    .context("Write audio packet")?;
                next_audio = audio_reader
                    .as_mut()
                    .map(|reader| reader.next(cancel, cancel_user))
                    .transpose()?
                    .flatten();
            }
        }
        if let Some(aac) = &mut aac {
            aac.finish(&mut output)?;
        }
        if total_us > 0 {
            unsafe { progress(progress_user, total_us, total_us) };
        }
        output.write_trailer().context("Finish container")?;
        Ok(())
    })();
    match result {
        Ok(()) => {
            if unsafe { cancel(cancel_user) } != 0 {
                let _ = fs::remove_file(&temporary);
                return Ok(false);
            }
            Ok(true)
        }
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            Err(error)
        }
    }
}

/// Remuxes `video` (and optionally `audio`) into `container` ("mp4" or "mkv"),
/// optionally cutting `[start_ms, end_ms)` (`end_ms == 0` means until EOF).
/// Copies streams whenever the target accepts them; an MP4 target turns a
/// non-AAC audio track into AAC. The visible output only appears after a
/// complete trailer (sibling temporary file + rename, mode 0600).
#[allow(clippy::too_many_arguments)]
pub fn remux(
    video: &Path,
    audio: Option<&Path>,
    start_ms: u64,
    end_ms: u64,
    container: &str,
    output: &Path,
    progress: Progress,
    progress_user: *mut c_void,
    cancel: Cancel,
    cancel_user: *mut c_void,
) -> Result<()> {
    anyhow::ensure!(video.is_file(), "A local regular file is required");
    if let Some(audio) = audio {
        anyhow::ensure!(audio.is_file(), "A local regular audio file is required");
    }
    anyhow::ensure!(
        container.eq_ignore_ascii_case("mp4") || container.eq_ignore_ascii_case("mkv"),
        "Unsupported container: {container}"
    );
    anyhow::ensure!(
        end_ms == 0 || end_ms > start_ms,
        "Invalid excerpt range"
    );
    anyhow::ensure!(
        start_ms <= 24 * 60 * 60 * 1000 && end_ms <= 24 * 60 * 60 * 1000,
        "Invalid excerpt range"
    );
    if let (Ok(source), Ok(target)) = (fs::canonicalize(video), fs::canonicalize(output)) {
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
    let completed = remux_into(
        video,
        audio,
        start_ms,
        end_ms,
        container,
        &temporary,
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
            "Publish remuxed media {} -> {}",
            temporary.display(),
            output.display()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(output, fs::Permissions::from_mode(0o600))
            .context("Restrict remuxed media permissions")?;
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
                "sion-remux-test-{}-{}",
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

    fn run(
        video: &Path,
        audio: Option<&Path>,
        start_ms: u64,
        end_ms: u64,
        container: &str,
        output: &Path,
    ) -> Result<()> {
        remux(
            video,
            audio,
            start_ms,
            end_ms,
            container,
            output,
            never_progress,
            std::ptr::null_mut(),
            never_cancel,
            std::ptr::null_mut(),
        )
    }

    #[test]
    fn muxes_separate_video_and_audio_into_mkv_and_mp4() {
        let directory = Scratch::new();
        let video = fixture("fixture-video-h264.mp4");
        let audio = fixture("fixture-audio-aac.m4a");
        for (container, name) in [("mkv", "joined.mkv"), ("mp4", "joined.mp4")] {
            let target = directory.path().join(name);
            run(&video, Some(&audio), 0, 0, container, &target).unwrap();
            let info = crate::decode::info(&target).unwrap();
            assert_eq!((info.width, info.height), (320, 180));
            assert_eq!(info.audio, 1);
            assert!(
                info.duration_ms.abs_diff(6_000) <= 100,
                "durée {container} : {} ms",
                info.duration_ms
            );
        }
    }

    #[test]
    fn cuts_a_keyframe_aligned_excerpt_within_100ms() {
        let directory = Scratch::new();
        // Keyframe every 500 ms: 1.5 s is on a keyframe, so both containers
        // can present exactly 2.5 s.
        let video = fixture("fixture-video-h264-short-gop.mp4");
        let audio = fixture("fixture-audio-aac.m4a");
        for (container, name) in [("mkv", "cut.mkv"), ("mp4", "cut.mp4")] {
            let target = directory.path().join(name);
            run(&video, Some(&audio), 1_500, 4_000, container, &target).unwrap();
            let info = crate::decode::info(&target).unwrap();
            assert_eq!(info.audio, 1);
            assert!(
                info.duration_ms.abs_diff(2_500) <= 100,
                "durée découpée {container} : {} ms",
                info.duration_ms
            );
        }
    }

    #[test]
    fn matroska_unaligned_cuts_start_at_the_previous_keyframe() {
        let directory = Scratch::new();
        // 1 s GOP: 1.5 s falls inside the GOP opened at 1.0 s. Matroska has no
        // edit list, so the excerpt starts at that keyframe and lasts 3 s
        // instead of 2.5 s. This is the documented stream-copy limitation;
        // MP4 (edit list) keeps the exact requested duration.
        let video = fixture("fixture-video-h264.mp4");
        let audio = fixture("fixture-audio-aac.m4a");
        let target = directory.path().join("unaligned.mkv");
        run(&video, Some(&audio), 1_500, 4_000, "mkv", &target).unwrap();
        let info = crate::decode::info(&target).unwrap();
        assert!(
            info.duration_ms.abs_diff(3_000) <= 120,
            "durée Matroska non alignée : {} ms",
            info.duration_ms
        );
        let exact = directory.path().join("unaligned.mp4");
        run(&video, Some(&audio), 1_500, 4_000, "mp4", &exact).unwrap();
        let info = crate::decode::info(&exact).unwrap();
        assert!(
            info.duration_ms.abs_diff(2_500) <= 100,
            "durée MP4 non alignée : {} ms",
            info.duration_ms
        );
    }

    #[test]
    fn mp4_turns_opus_audio_into_aac() {
        let directory = Scratch::new();
        let video = fixture("fixture-video-h264.mp4");
        let audio = fixture("fixture-audio-opus.webm");
        let target = directory.path().join("opus-to-aac.mp4");
        run(&video, Some(&audio), 0, 0, "mp4", &target).unwrap();
        let input = crate::decode::open_input(&target, never_cancel, std::ptr::null_mut()).unwrap();
        let codec = input
            .streams()
            .best(ffmpeg::media::Type::Audio)
            .unwrap()
            .parameters()
            .id();
        assert_eq!(codec, ffmpeg::codec::Id::AAC);
        let info = crate::decode::info(&target).unwrap();
        assert_eq!(info.audio, 1);
        assert!(
            info.duration_ms.abs_diff(6_000) <= 100,
            "durée AAC : {} ms",
            info.duration_ms
        );
    }

    #[test]
    fn copies_audio_already_present_in_the_video_file() {
        let directory = Scratch::new();
        let source = fixture("fixture-av.mp4");
        let target = directory.path().join("internal-audio.mkv");
        run(&source, None, 0, 0, "mkv", &target).unwrap();
        let info = crate::decode::info(&target).unwrap();
        assert_eq!(info.audio, 1);
        assert!(info.duration_ms.abs_diff(6_000) <= 100);
    }

    fn stream_codecs(path: &Path) -> (ffmpeg::codec::Id, Option<ffmpeg::codec::Id>) {
        let input = crate::decode::open_input(path, never_cancel, std::ptr::null_mut()).unwrap();
        let video = input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .unwrap()
            .parameters()
            .id();
        let audio = input
            .streams()
            .best(ffmpeg::media::Type::Audio)
            .map(|stream| stream.parameters().id());
        (video, audio)
    }

    /// The codecs the platforms actually serve (TikTok/Instagram VP9, YouTube
    /// AV1/VP9, HEVC captures, H.264). A stream copy must not need an encoder:
    /// the lite FFmpeg build has no VP9/HEVC encoder at all. MP4 keeps the
    /// video codec untouched and turns a non-AAC track into AAC; Matroska
    /// copies both tracks as they are.
    #[test]
    fn copies_platform_codecs_into_mp4_and_mkv_without_encoders() {
        use ffmpeg::codec::Id;
        let directory = Scratch::new();
        let cases = [
            ("fixture-video-vp9-opus.mkv", Id::VP9, Id::OPUS, Id::AAC),
            ("fixture-video-vp9-aac.mp4", Id::VP9, Id::AAC, Id::AAC),
            ("fixture-video-av1-opus.mkv", Id::AV1, Id::OPUS, Id::AAC),
            ("fixture-video-hevc-aac.mp4", Id::HEVC, Id::AAC, Id::AAC),
            ("fixture-video-h264-aac.mp4", Id::H264, Id::AAC, Id::AAC),
        ];
        for (name, video, audio, mp4_audio) in cases {
            for container in ["mp4", "mkv"] {
                let target = directory
                    .path()
                    .join(format!("{}.{container}", name.replace('.', "-")));
                run(&fixture(name), None, 0, 0, container, &target)
                    .unwrap_or_else(|error| panic!("{name} → {container} : {error:#}"));
                let (copied_video, copied_audio) = stream_codecs(&target);
                assert_eq!(copied_video, video, "vidéo {name} → {container}");
                assert_eq!(
                    copied_audio,
                    Some(if container == "mp4" { mp4_audio } else { audio }),
                    "audio {name} → {container}"
                );
                let info = crate::decode::info(&target).unwrap();
                assert_eq!((info.width, info.height), (96, 54), "{name} → {container}");
                assert_eq!(info.audio, 1, "{name} → {container}");
                assert!(
                    info.duration_ms.abs_diff(2_000) <= 100,
                    "durée {name} → {container} : {} ms",
                    info.duration_ms
                );
            }
        }
    }

    #[test]
    fn mp4_muxer_accepts_platform_video_and_audio_codecs() {
        use ffmpeg::codec::Id;
        let directory = Scratch::new();
        let output = ffmpeg::format::output_as(&directory.path().join("capability.mp4"), "mp4")
            .unwrap();
        for codec in [Id::H264, Id::HEVC, Id::AV1, Id::VP9, Id::AAC, Id::OPUS] {
            assert!(container_accepts(&output, codec), "MP4 refuse {codec:?}");
        }
        // Matroska accepts everything through its codec-tag table.
        let output =
            ffmpeg::format::output_as(&directory.path().join("capability.mkv"), "matroska")
                .unwrap();
        for codec in [Id::H264, Id::HEVC, Id::AV1, Id::VP9, Id::AAC, Id::OPUS] {
            assert!(container_accepts(&output, codec), "Matroska refuse {codec:?}");
        }
    }

    #[test]
    fn pts_below_dts_is_replaced_by_the_median_with_the_previous_dts() {
        // X serves packets whose B-frame reordering leaves pts < dts; the mov
        // muxer refuses them, fftools guesses the median of pts, dts, last+1.
        assert_eq!(
            fix_timestamps(Some(100), Some(110), Some(105)),
            (Some(106), Some(106))
        );
        // A previous dts before both timestamps clamps the guess to pts.
        assert_eq!(
            fix_timestamps(Some(100), Some(110), Some(90)),
            (Some(100), Some(100))
        );
        // A previous dts just before dts clamps the guess to dts.
        assert_eq!(
            fix_timestamps(Some(100), Some(110), Some(109)),
            (Some(110), Some(110))
        );
        // A previous dts far ahead is handled by the monotonic repair below.
        assert_eq!(
            fix_timestamps(Some(100), Some(110), Some(500)),
            (Some(501), Some(501))
        );
    }

    #[test]
    fn pts_below_dts_on_the_first_packet_becomes_pts() {
        assert_eq!(
            fix_timestamps(Some(100), Some(110), None),
            (Some(100), Some(100))
        );
    }

    #[test]
    fn non_monotonic_dts_is_bumped_to_the_previous_dts_plus_one() {
        // pts keeps its value when it stays ahead of the repaired dts.
        assert_eq!(
            fix_timestamps(Some(110), Some(100), Some(100)),
            (Some(110), Some(101))
        );
        // Otherwise it follows dts so the packet keeps pts >= dts.
        assert_eq!(
            fix_timestamps(Some(100), Some(100), Some(100)),
            (Some(101), Some(101))
        );
    }

    #[test]
    fn monotonic_packets_are_left_untouched() {
        // B-frames present before they decode: pts > dts is normal.
        assert_eq!(
            fix_timestamps(Some(120), Some(100), Some(90)),
            (Some(120), Some(100))
        );
        // No previous dts: nothing to enforce yet.
        assert_eq!(
            fix_timestamps(Some(120), Some(100), None),
            (Some(120), Some(100))
        );
    }

    #[test]
    fn missing_timestamps_are_preserved() {
        assert_eq!(fix_timestamps(None, Some(50), Some(40)), (None, Some(50)));
        // A dts-only packet still gets the monotonic repair.
        assert_eq!(fix_timestamps(None, Some(40), Some(40)), (None, Some(41)));
        assert_eq!(fix_timestamps(Some(50), None, Some(40)), (Some(50), None));
        assert_eq!(fix_timestamps(None, None, Some(40)), (None, None));
    }

    #[test]
    fn cancellation_never_leaves_a_partial_output() {
        let directory = Scratch::new();
        let target = directory.path().join("cancelled.mkv");
        let calls = Mutex::new(0u32);
        unsafe extern "C" fn cancel_later(user: *mut c_void) -> i32 {
            let calls = unsafe { &*(user.cast::<Mutex<u32>>()) };
            let mut calls = calls.lock().unwrap();
            *calls += 1;
            i32::from(*calls > 2)
        }
        remux(
            &fixture("fixture-video-h264.mp4"),
            Some(&fixture("fixture-audio-aac.m4a")),
            0,
            0,
            "mkv",
            &target,
            never_progress,
            std::ptr::null_mut(),
            cancel_later,
            (&calls as *const Mutex<u32>).cast_mut().cast(),
        )
        .unwrap();
        assert!(!target.exists(), "sortie visible après annulation");
        let entries = fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<Vec<_>>();
        assert!(entries.is_empty(), "fichiers restants : {entries:?}");
    }
}
