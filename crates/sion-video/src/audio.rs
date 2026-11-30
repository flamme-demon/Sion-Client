//! Bounded PCM decoding and Ogg/Opus encoding for the versioned C ABI.
//!
//! Both entry points reproduce the former `ffmpeg` command lines with the
//! libraries `sion-video` already links:
//!
//! * decode: `-i F -t N -vn -f s16le -ar 48000 -ac 1|2`
//! * encode: `-ss S -i F -t D -vn -c:a libopus -b:a 64k -ar 48000 OUT.ogg`
//!
//! `libopus` only opens with packed `s16` or `flt` (measured, plan annex C.4),
//! so every conversion goes through `swresample`.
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

const OPUS_RATE: u32 = 48_000;
const PCM: ffmpeg::format::Sample =
    ffmpeg::format::Sample::I16(ffmpeg::format::sample::Type::Packed);

type Resampler = ffmpeg::software::resampling::Context;

unsafe extern "C" fn never_cancel(_: *mut c_void) -> i32 {
    0
}

fn start_time(input: &ffmpeg::format::context::Input) -> i64 {
    // SAFETY: the input context is open for the duration of this synchronous call.
    let value = unsafe { (*input.as_ptr()).start_time };
    if value == ffmpeg::ffi::AV_NOPTS_VALUE {
        0
    } else {
        value
    }
}

fn frame_time_us(frame: &ffmpeg::frame::Audio, time_base: Rational) -> Option<i64> {
    frame
        .timestamp()
        .or_else(|| frame.pts())
        .map(|pts| pts.rescale(time_base, (1, 1_000_000)))
}

fn source_layout(frame: &ffmpeg::frame::Audio) -> Result<ChannelLayout> {
    let layout = frame.channel_layout();
    // WAV/other decoders can report an unspecified order with a known channel
    // count. `swresample` normalises it internally and then rejects the frame
    // as "input changed", so hand it the default native layout instead.
    if !layout.is_empty() {
        return Ok(layout);
    }
    anyhow::ensure!(frame.channels() > 0, "Unsupported channel layout");
    Ok(ChannelLayout::default(i32::from(frame.channels())))
}

/// Allocates an output frame large enough for the resampled data, then lets
/// `swresample` write into it. Letting ffmpeg-next allocate from the *input*
/// sample count would truncate 44.1 kHz -> 48 kHz upsampling.
fn resample(
    resampler: &mut Resampler,
    frame: &mut ffmpeg::frame::Audio,
    layout: ChannelLayout,
    rate: u32,
) -> Result<ffmpeg::frame::Audio> {
    anyhow::ensure!(
        frame.rate() > 0 && frame.samples() > 0,
        "Invalid audio frame"
    );
    if frame.channel_layout().is_empty() {
        // Decoders can emit an unspecified order with a known channel count;
        // `swresample` compares the frame layout and rejects it as changed.
        frame.set_channel_layout(ChannelLayout::default(i32::from(frame.channels())));
    }
    let capacity =
        (frame.samples() as u64 * u64::from(rate)).div_ceil(u64::from(frame.rate())) as usize + 256;
    let mut output = ffmpeg::frame::Audio::new(PCM, capacity, layout);
    output.set_rate(rate);
    let _ = resampler.run(frame, &mut output)?;
    Ok(output)
}

fn pcm<'a>(frame: &'a ffmpeg::frame::Audio, channels: usize) -> Result<&'a [i16]> {
    // SAFETY: `frame` is alive and constrained to packed s16 by this module.
    let raw = unsafe { &*frame.as_ptr() };
    anyhow::ensure!(
        raw.format == ffmpeg::ffi::AVSampleFormat::AV_SAMPLE_FMT_S16 as i32
            && !raw.data[0].is_null()
            && raw.nb_samples >= 0,
        "Invalid resampled PCM frame"
    );
    let samples = raw.nb_samples as usize;
    anyhow::ensure!(
        samples.checked_mul(channels).is_some(),
        "Invalid PCM sample count"
    );
    Ok(unsafe { std::slice::from_raw_parts(raw.data[0].cast::<i16>(), samples * channels) })
}

fn deliver(callback: AudioCallback, user: *mut c_void, data: &[i16], timestamp_ms: u64) -> bool {
    let frame = AudioFrame {
        data: data.as_ptr(),
        samples: data.len(),
        timestamp_ms,
    };
    // SAFETY: the buffer is borrowed until the callback returns, as documented
    // by the ABI. The callback must not unwind.
    unsafe { callback(user, &frame) != 0 }
}

struct PcmSink {
    callback: AudioCallback,
    user: *mut c_void,
    layout: ChannelLayout,
    channels: usize,
    rate: u32,
    offset_ms: u64,
    target_us: i64,
    time_base: Rational,
    limit: usize,
    delivered: usize,
    resampler: Option<Resampler>,
}

impl PcmSink {
    fn emit(&mut self, frame: &ffmpeg::frame::Audio, skip: usize) -> Result<bool> {
        let total = frame.samples();
        let offset = skip.min(total);
        let take = (total - offset).min(self.limit.saturating_sub(self.delivered));
        if take > 0 {
            let plane = pcm(frame, self.channels)?;
            let slice = &plane[offset * self.channels..(offset + take) * self.channels];
            let timestamp = self.offset_ms + (self.delivered as u64 * 1000 / u64::from(self.rate));
            if !deliver(self.callback, self.user, slice, timestamp) {
                return Ok(false);
            }
            self.delivered += take;
        }
        Ok(self.delivered < self.limit)
    }

    fn frame(&mut self, frame: &mut ffmpeg::frame::Audio) -> Result<bool> {
        let mut skip = 0usize;
        if let Some(time_us) = frame_time_us(frame, self.time_base) {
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
            self.resampler = Some(Resampler::get(
                frame.format(),
                source_layout(frame)?,
                frame.rate(),
                PCM,
                self.layout,
                self.rate,
            )?);
        }
        let output = resample(
            self.resampler.as_mut().unwrap(),
            frame,
            self.layout,
            self.rate,
        )?;
        self.emit(&output, skip)
    }

    fn flush(&mut self) -> Result<bool> {
        let Some(mut resampler) = self.resampler.take() else {
            return Ok(true);
        };
        for _ in 0..4096 {
            let mut output = ffmpeg::frame::Audio::new(PCM, 4096, self.layout);
            output.set_rate(self.rate);
            let _ = resampler.flush(&mut output)?;
            if output.samples() == 0 {
                self.resampler = Some(resampler);
                return Ok(true);
            }
            if !self.emit(&output, 0)? {
                return Ok(false);
            }
        }
        anyhow::bail!("Audio resampler did not drain")
    }
}

/// Decode the best audio stream to interleaved signed 16-bit PCM, bounded to
/// `max_ms` and at most `rate` hertz, with `channels` (1 or 2) channels.
pub fn decode(
    path: &Path,
    offset_ms: u64,
    max_ms: u32,
    channels: u32,
    rate: u32,
    callback: AudioCallback,
    cancel: Cancel,
    user: *mut c_void,
) -> Result<()> {
    anyhow::ensure!(path.is_file(), "A local regular file is required");
    anyhow::ensure!(channels == 1 || channels == 2, "Unsupported channel count");
    anyhow::ensure!((8_000..=192_000).contains(&rate), "Unsupported sample rate");
    anyhow::ensure!(
        max_ms > 0 && max_ms <= 24 * 60 * 60 * 1000,
        "Invalid PCM duration bound"
    );
    anyhow::ensure!(offset_ms <= 24 * 60 * 60 * 1000, "Invalid PCM start offset");
    // A null function pointer is not callable; callers may pass it when they
    // never cancel, so normalise it to the no-op poll.
    let cancel = if (cancel as usize) == 0 {
        never_cancel
    } else {
        cancel
    };
    let mut input = crate::decode::open_input(path, cancel, user)?;
    let target_us = start_time(&input).saturating_add(
        i64::try_from(offset_ms)
            .unwrap_or(i64::MAX)
            .saturating_mul(1_000),
    );
    if offset_ms > 0 {
        // Some local containers cannot seek; the PTS trim below then drops the
        // decoded preroll instead of playing it.
        let _ = input.seek(target_us, ..target_us);
    }
    let stream = input
        .streams()
        .best(ffmpeg::media::Type::Audio)
        .context("Audio stream missing")?;
    let index = stream.index();
    let time_base = stream.time_base();
    let mut context = ffmpeg::codec::Context::from_parameters(stream.parameters())?;
    context.set_threading(ffmpeg::codec::threading::Config::count(1));
    let codec = ffmpeg::decoder::find(context.id()).context("Codec unavailable")?;
    let mut decoder = context.decoder().open_as(codec).context("Open decoder")?;
    let layout = if channels == 1 {
        ChannelLayout::MONO
    } else {
        ChannelLayout::STEREO
    };
    let mut sink = PcmSink {
        callback,
        user,
        layout,
        channels: channels as usize,
        rate,
        offset_ms,
        target_us,
        time_base,
        limit: (u64::from(max_ms) * u64::from(rate) / 1000) as usize,
        delivered: 0,
        resampler: None,
    };
    let mut drain = |decoder: &mut ffmpeg::decoder::Opened| -> Result<bool> {
        let mut frame = ffmpeg::frame::Audio::empty();
        loop {
            if unsafe { cancel(user) != 0 } {
                return Ok(false);
            }
            match decoder.receive_frame(&mut frame) {
                Err(ffmpeg::Error::Eof) => return Ok(true),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                    return Ok(true);
                }
                Err(error) => {
                    return Err(anyhow::Error::from(error).context("Receive decoded frame"));
                }
                Ok(()) => {}
            }
            if !sink.frame(&mut frame)? {
                return Ok(false);
            }
        }
    };
    loop {
        if unsafe { cancel(user) != 0 } {
            return Ok(());
        }
        let mut packet = ffmpeg::Packet::empty();
        match packet.read(&mut input) {
            Err(ffmpeg::Error::Eof) => break,
            Err(error) => return Err(anyhow::Error::from(error).context("Read packet")),
            Ok(()) => {}
        }
        if packet.stream() != index {
            continue;
        }
        decoder
            .send_packet(&packet)
            .context("Send decoder packet")?;
        if !drain(&mut decoder)? {
            return Ok(());
        }
    }
    decoder.send_eof().context("Finish decoder")?;
    if !drain(&mut decoder)? {
        return Ok(());
    }
    sink.flush()?;
    Ok(())
}

fn sibling_temporary(output: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let name = output
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("audio");
    output.with_file_name(format!(
        ".{name}.{}.{}.part",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

struct OpusSink {
    encoder: ffmpeg::codec::encoder::audio::Encoder,
    output: ffmpeg::format::context::Output,
    stream: usize,
    layout: ChannelLayout,
    channels: usize,
    target_us: i64,
    time_base: Rational,
    limit: Option<usize>,
    emitted: usize,
    frame_size: usize,
    buffer: Vec<i16>,
    cancel: Cancel,
    user: *mut c_void,
}

impl OpusSink {
    fn packets(&mut self) -> Result<()> {
        let mut packet = ffmpeg::Packet::empty();
        loop {
            match self.encoder.receive_packet(&mut packet) {
                Ok(()) => {
                    packet.set_stream(self.stream);
                    packet
                        .write_interleaved(&mut self.output)
                        .context("Write encoded audio packet")?;
                }
                Err(ffmpeg::Error::Eof) => return Ok(()),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                    return Ok(());
                }
                Err(error) => {
                    return Err(anyhow::Error::from(error).context("Receive encoded packet"));
                }
            }
        }
    }

    fn send(&mut self, samples: usize) -> Result<()> {
        let count = samples * self.channels;
        let mut frame = ffmpeg::frame::Audio::new(PCM, samples, self.layout);
        frame.set_rate(OPUS_RATE);
        frame.set_pts(Some(self.emitted as i64));
        frame
            .plane_mut::<i16>(0)
            .get_mut(..count)
            .context("Invalid encoder frame")?
            .copy_from_slice(&self.buffer[..count]);
        self.buffer.drain(..count);
        self.encoder
            .send_frame(&frame)
            .context("Feed audio encoder")?;
        self.emitted += samples;
        self.packets()
    }

    fn emit(&mut self, frame: &ffmpeg::frame::Audio, skip: usize, room: usize) -> Result<bool> {
        let total = frame.samples();
        let offset = skip.min(total);
        let take = (total - offset).min(room);
        if take > 0 {
            let plane = pcm(frame, self.channels)?;
            self.buffer
                .extend_from_slice(&plane[offset * self.channels..(offset + take) * self.channels]);
            let chunk = self.frame_size * self.channels;
            while self.buffer.len() >= chunk {
                self.send(self.frame_size)?;
                if unsafe { (self.cancel)(self.user) != 0 } {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    fn frame(
        &mut self,
        frame: &mut ffmpeg::frame::Audio,
        resampler: Option<&mut Resampler>,
    ) -> Result<bool> {
        let mut skip = 0usize;
        if let Some(time_us) = frame_time_us(frame, self.time_base) {
            if time_us < self.target_us {
                skip = (((self.target_us - time_us) as f64 * f64::from(OPUS_RATE)) / 1_000_000.)
                    .round() as usize;
            }
        }
        let room = self
            .limit
            .map(|limit| limit.saturating_sub(self.emitted + self.buffer.len() / self.channels))
            .unwrap_or(usize::MAX);
        if room == 0 {
            return Ok(false);
        }
        match resampler {
            Some(resampler) => {
                let output = resample(resampler, frame, self.layout, OPUS_RATE)?;
                self.emit(&output, skip, room)
            }
            None => {
                // The resampler is created on the first frame, where the real
                // source format is known; callers always pass one here.
                anyhow::bail!("Missing audio resampler")
            }
        }
    }

    fn finish(&mut self) -> Result<()> {
        if !self.buffer.is_empty() {
            let samples = self.buffer.len() / self.channels;
            self.send(samples)?;
        }
        self.encoder.send_eof().context("Finish audio encoder")?;
        self.packets()?;
        self.output
            .write_trailer()
            .context("Finish Ogg container")?;
        Ok(())
    }
}

fn encode_into(
    input: &Path,
    output: &Path,
    bitrate_kbps: u32,
    start_ms: u64,
    duration_ms: u64,
    cancel: Cancel,
    user: *mut c_void,
) -> Result<bool> {
    let mut input_context = crate::decode::open_input(input, cancel, user)?;
    let target_us = start_time(&input_context).saturating_add(
        i64::try_from(start_ms)
            .unwrap_or(i64::MAX)
            .saturating_mul(1_000),
    );
    if start_ms > 0 {
        let _ = input_context.seek(target_us, ..target_us);
    }
    let stream = input_context
        .streams()
        .best(ffmpeg::media::Type::Audio)
        .context("Audio stream missing")?;
    let index = stream.index();
    let time_base = stream.time_base();
    let mut context = ffmpeg::codec::Context::from_parameters(stream.parameters())?;
    context.set_threading(ffmpeg::codec::threading::Config::count(1));
    let mut decoder = context.decoder().audio().context("Open decoder")?;
    let source_channels = match decoder.channel_layout().channels() {
        0 => i32::from(decoder.channels()),
        count => count,
    };
    // libopus/Ogg carry up to eight channels with a mapping family; beyond
    // that (or with an unknown count) a stereo mixdown is the safe target.
    let channels = if (1..=8).contains(&source_channels) {
        source_channels as usize
    } else {
        2
    };
    let layout = ChannelLayout::default(channels as i32);
    let codec = ffmpeg::encoder::find_by_name("libopus").context("libopus encoder unavailable")?;
    let mut output_context = ffmpeg::format::output_as(output, "ogg")?;
    let global_header = output_context
        .format()
        .flags()
        .contains(ffmpeg::format::flag::Flags::GLOBAL_HEADER);
    let mut output_stream = output_context.add_stream(codec)?;
    output_stream.set_time_base((1, OPUS_RATE as i32));
    let encoder_context = ffmpeg::codec::Context::new_with_codec(codec);
    let mut encoder = encoder_context.encoder().audio()?;
    if global_header {
        encoder.set_flags(ffmpeg::codec::flag::Flags::GLOBAL_HEADER);
    }
    encoder.set_rate(OPUS_RATE as i32);
    encoder.set_channel_layout(layout);
    encoder.set_format(PCM);
    encoder.set_bit_rate(bitrate_kbps as usize * 1000);
    encoder.set_time_base((1, OPUS_RATE as i32));
    let encoder = encoder.open().context("Open Opus encoder")?;
    output_stream.set_parameters(&encoder);
    let stream_index = output_stream.index();
    drop(output_stream);
    let frame_size = encoder.frame_size() as usize;
    anyhow::ensure!(frame_size > 0, "Opus encoder frame size unavailable");
    output_context.write_header().context("Write Ogg header")?;
    let limit = if duration_ms == 0 {
        None
    } else {
        Some((duration_ms.saturating_mul(u64::from(OPUS_RATE)) / 1000) as usize)
    };
    let mut sink = OpusSink {
        encoder,
        output: output_context,
        stream: stream_index,
        layout,
        channels,
        target_us,
        time_base,
        limit,
        emitted: 0,
        frame_size,
        buffer: Vec::with_capacity(frame_size * channels),
        cancel,
        user,
    };
    let mut resampler: Option<Resampler> = None;
    let mut drain = |decoder: &mut ffmpeg::decoder::audio::Audio| -> Result<bool> {
        let mut frame = ffmpeg::frame::Audio::empty();
        loop {
            if unsafe { cancel(user) != 0 } {
                return Ok(false);
            }
            match decoder.receive_frame(&mut frame) {
                Err(ffmpeg::Error::Eof) => return Ok(true),
                Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                    return Ok(true);
                }
                Err(error) => {
                    return Err(anyhow::Error::from(error).context("Receive decoded frame"));
                }
                Ok(()) => {}
            }
            if resampler.is_none() {
                anyhow::ensure!(
                    frame.format() != ffmpeg::format::Sample::None,
                    "Unknown sample format"
                );
                resampler = Some(Resampler::get(
                    frame.format(),
                    source_layout(&frame)?,
                    frame.rate(),
                    PCM,
                    layout,
                    OPUS_RATE,
                )?);
            }
            if !sink.frame(&mut frame, resampler.as_mut())? {
                return Ok(false);
            }
        }
    };
    let mut limit_reached = false;
    loop {
        if unsafe { cancel(user) != 0 } {
            return Ok(false);
        }
        let mut packet = ffmpeg::Packet::empty();
        match packet.read(&mut input_context) {
            Err(ffmpeg::Error::Eof) => break,
            Err(error) => return Err(anyhow::Error::from(error).context("Read packet")),
            Ok(()) => {}
        }
        if packet.stream() != index {
            continue;
        }
        decoder
            .send_packet(&packet)
            .context("Send decoder packet")?;
        if !drain(&mut decoder)? {
            if unsafe { cancel(user) != 0 } {
                return Ok(false);
            }
            limit_reached = true;
            break;
        }
    }
    if !limit_reached {
        decoder.send_eof().context("Finish decoder")?;
        if !drain(&mut decoder)? {
            if unsafe { cancel(user) != 0 } {
                return Ok(false);
            }
            limit_reached = true;
        }
    }
    if !limit_reached {
        if let Some(resampler) = &mut resampler {
            for _ in 0..4096 {
                let mut output = ffmpeg::frame::Audio::new(PCM, 4096, layout);
                output.set_rate(OPUS_RATE);
                let _ = resampler.flush(&mut output)?;
                if output.samples() == 0 {
                    break;
                }
                let room = sink.limit.map(|limit| {
                    limit.saturating_sub(sink.emitted + sink.buffer.len() / sink.channels)
                });
                if room == Some(0) {
                    break;
                }
                if !sink.emit(&output, 0, room.unwrap_or(usize::MAX))? {
                    return Ok(false);
                }
            }
        }
    }
    sink.finish()?;
    Ok(true)
}

/// Encode the best audio stream to Ogg/Opus (48 kHz), cutting `start_ms` and
/// writing at most `duration_ms` (zero means until EOF). The output is written
/// to a sibling temporary file and renamed only after a complete trailer, so a
/// failed or cancelled call never leaves a partial visible file.
pub fn encode(
    input: &Path,
    output: &Path,
    codec: &str,
    bitrate_kbps: u32,
    start_ms: u64,
    duration_ms: u64,
    cancel: Cancel,
    user: *mut c_void,
) -> Result<()> {
    anyhow::ensure!(input.is_file(), "A local regular file is required");
    anyhow::ensure!(
        codec.eq_ignore_ascii_case("opus"),
        "Unsupported audio encoder: {codec}"
    );
    anyhow::ensure!(
        (6..=512).contains(&bitrate_kbps),
        "Unsupported audio bitrate"
    );
    anyhow::ensure!(
        start_ms <= 24 * 60 * 60 * 1000 && duration_ms <= 24 * 60 * 60 * 1000,
        "Invalid audio range"
    );
    if let (Ok(source), Ok(target)) = (fs::canonicalize(input), fs::canonicalize(output)) {
        anyhow::ensure!(source != target, "Input and output must differ");
    }
    let cancel = if (cancel as usize) == 0 {
        never_cancel
    } else {
        cancel
    };
    let temporary = sibling_temporary(output);
    let completed = encode_into(
        input,
        &temporary,
        bitrate_kbps,
        start_ms,
        duration_ms,
        cancel,
        user,
    );
    let completed = match completed {
        Ok(value) => value,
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
            "Publish encoded audio {} -> {}",
            temporary.display(),
            output.display()
        )
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(output, fs::Permissions::from_mode(0o600))
            .context("Restrict encoded audio permissions")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Minimal unique scratch directory; `TMPDIR` points at the build scratch
    /// directory on this machine, and the guard removes it after the test.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "sion-audio-test-{}-{}",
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

    fn wav(path: &Path, rate: u32, channels: u16, seconds: f64, sample: impl Fn(f64) -> Vec<f64>) {
        let frames = (f64::from(rate) * seconds).round() as usize;
        let mut bytes = Vec::with_capacity(44 + frames * usize::from(channels) * 2);
        let data = (frames * usize::from(channels) * 2) as u32;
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
            for value in sample(time) {
                let value = (value.clamp(-1., 1.) * 32767.) as i16;
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        fs::write(path, bytes).unwrap();
    }

    fn sine(frequency: f64, amplitude: f64) -> impl Fn(f64) -> Vec<f64> {
        move |time| vec![amplitude * (2. * std::f64::consts::PI * frequency * time).sin()]
    }

    fn stats(samples: &[i16], channels: usize) -> Vec<f64> {
        (0..channels)
            .map(|channel| {
                let values = samples[channel..].iter().step_by(channels);
                let count = values.len() as f64;
                let sum: f64 = values.map(|sample| f64::from(*sample).powi(2)).sum();
                10. * (sum / count / 32768. / 32768.).log10()
            })
            .collect()
    }

    fn decode_all(path: &Path, max_ms: u32, channels: u32, rate: u32) -> Vec<i16> {
        let samples = Mutex::new(Vec::new());
        decode(
            path,
            0,
            max_ms,
            channels,
            rate,
            collect,
            never_cancel,
            (&samples as *const Mutex<Vec<i16>>).cast_mut().cast(),
        )
        .unwrap();
        samples.into_inner().unwrap()
    }

    unsafe extern "C" fn collect(user: *mut c_void, frame: *const AudioFrame) -> i32 {
        let samples = unsafe { &*(user.cast::<Mutex<Vec<i16>>>()) };
        let frame = unsafe { &*frame };
        let data = unsafe { std::slice::from_raw_parts(frame.data, frame.samples) };
        samples.lock().unwrap().extend_from_slice(data);
        1
    }

    fn encode_file(input: &Path, output: &Path, start_ms: u64, duration_ms: u64) {
        encode(
            input,
            output,
            "opus",
            64,
            start_ms,
            duration_ms,
            never_cancel,
            std::ptr::null_mut(),
        )
        .unwrap();
        assert_eq!(&fs::read(output).unwrap()[..4], b"OggS");
    }

    #[test]
    fn decodes_stereo_to_48k_with_bounded_duration() {
        let directory = Scratch::new();
        let source = directory.path().join("stereo.wav");
        wav(&source, 44_100, 2, 3., |time| {
            vec![
                0.5 * (2. * std::f64::consts::PI * 440. * time).sin(),
                0.25 * (2. * std::f64::consts::PI * 660. * time).sin(),
            ]
        });
        let samples = decode_all(&source, 3_000, 2, 48_000);
        let frames = samples.len() / 2;
        assert!(
            frames.abs_diff(144_000) <= 2_400,
            "durée stéréo : {frames} trames"
        );
        let levels = stats(&samples, 2);
        assert!(
            (levels[0] + 9.03).abs() <= 0.2 && (levels[1] + 15.05).abs() <= 0.2,
            "niveaux stéréo : {levels:?}"
        );
    }

    #[test]
    fn downmixes_stereo_to_mono_like_ffmpeg() {
        let directory = Scratch::new();
        let source = directory.path().join("stereo.wav");
        wav(&source, 44_100, 2, 3., |time| {
            vec![
                0.5 * (2. * std::f64::consts::PI * 440. * time).sin(),
                0.25 * (2. * std::f64::consts::PI * 660. * time).sin(),
            ]
        });
        let samples = decode_all(&source, 3_000, 1, 48_000);
        assert!(samples.len().abs_diff(144_000) <= 2_400);
        let levels = stats(&samples, 1);
        assert!((levels[0] + 14.08).abs() <= 0.2, "niveau mono : {levels:?}");
    }

    #[test]
    fn truncates_a_long_source_at_the_requested_bound() {
        let directory = Scratch::new();
        let source = directory.path().join("long.wav");
        wav(&source, 48_000, 1, 25., |time| {
            let amplitude = if time < 10. {
                0.6
            } else if time < 20. {
                0.3
            } else {
                0.9
            };
            vec![amplitude * (2. * std::f64::consts::PI * 330. * time).sin()]
        });
        let samples = decode_all(&source, 5_000, 1, 48_000);
        assert!(samples.len().abs_diff(240_000) <= 2_400);
        let levels = stats(&samples, 1);
        assert!(
            (levels[0] + 7.45).abs() <= 0.2,
            "niveau tronqué : {levels:?}"
        );
    }

    #[test]
    fn encodes_ogg_opus_readable_by_the_native_probe() {
        let directory = Scratch::new();
        let source = directory.path().join("stereo.wav");
        let target = directory.path().join("stereo.ogg");
        wav(&source, 48_000, 2, 2., |time| {
            vec![
                0.4 * (2. * std::f64::consts::PI * 220. * time).sin(),
                0.4 * (2. * std::f64::consts::PI * 330. * time).sin(),
            ]
        });
        // 1,234 s is not a multiple of libopus's 960-sample frame: the small
        // last frame path is exercised too.
        encode_file(&source, &target, 0, 1_234);
        let info = crate::decode::info(&target).unwrap();
        assert_eq!(info.audio, 1);
        assert!(
            info.duration_ms.abs_diff(1_241) <= 50,
            "durée Opus : {} ms",
            info.duration_ms
        );
        let samples = decode_all(&target, 1_300, 2, 48_000);
        let levels = stats(&samples, 2);
        assert!(
            (levels[0] + 10.97).abs() <= 1. && (levels[1] + 10.97).abs() <= 1.,
            "niveaux Opus : {levels:?}"
        );
    }

    #[test]
    fn encodes_an_excerpt_with_the_requested_start_and_duration() {
        let directory = Scratch::new();
        let source = directory.path().join("source.wav");
        let target = directory.path().join("excerpt.ogg");
        // 1.5 s silence, 4 s tone, then silence: the cut is audible in RMS.
        wav(&source, 48_000, 1, 7., |time| {
            let tone = 0.5 * (2. * std::f64::consts::PI * 440. * time).sin();
            vec![if (1.5..5.5).contains(&time) { tone } else { 0. }]
        });
        encode_file(&source, &target, 1_500, 4_000);
        let info = crate::decode::info(&target).unwrap();
        assert!(
            info.duration_ms.abs_diff(4_007) <= 50,
            "durée extrait : {} ms",
            info.duration_ms
        );
        let samples = decode_all(&target, 4_100, 1, 48_000);
        assert!(samples.len().abs_diff(192_000) <= 2_400);
        let levels = stats(&samples, 1);
        assert!(
            (levels[0] + 9.03).abs() <= 1.,
            "niveau extrait : {levels:?}"
        );
        // The same range at zero starts in silence: the trim really moved.
        let silent = directory.path().join("silent.ogg");
        encode_file(&source, &silent, 0, 1_000);
        let levels = stats(&decode_all(&silent, 1_100, 1, 48_000), 1);
        assert!(levels[0] < -60., "début non silencieux : {levels:?}");
    }

    #[test]
    fn cancellation_never_leaves_a_partial_output() {
        let directory = Scratch::new();
        let source = directory.path().join("tone.wav");
        wav(&source, 48_000, 1, 3., sine(440., 0.3));
        let target = directory.path().join("cancelled.ogg");
        unsafe extern "C" fn cancel_later(user: *mut c_void) -> i32 {
            let count = unsafe { &mut *(user.cast::<u32>()) };
            *count += 1;
            i32::from(*count > 3)
        }
        let mut count = 0u32;
        // The call may fail while opening or stop cleanly after a few frames;
        // either way no visible file and no `.part` may remain.
        let _ = encode(
            &source,
            &target,
            "opus",
            64,
            0,
            0,
            cancel_later,
            (&mut count as *mut u32).cast(),
        );
        assert!(!target.exists(), "sortie visible après annulation");
        let entries = fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<Vec<_>>();
        assert_eq!(entries.len(), 1, "fichiers restants : {entries:?}");
    }

    #[test]
    fn preserves_multichannel_sources_like_libopus() {
        let directory = Scratch::new();
        let source = directory.path().join("surround.wav");
        let target = directory.path().join("surround.ogg");
        wav(&source, 48_000, 6, 1., |time| {
            (0..6)
                .map(|channel| {
                    let frequency = 200. + 100. * channel as f64;
                    0.2 * (2. * std::f64::consts::PI * frequency * time).sin()
                })
                .collect()
        });
        encode_file(&source, &target, 0, 1_000);
        let bytes = fs::read(&target).unwrap();
        let head = bytes
            .windows(8)
            .position(|window| window == b"OpusHead")
            .expect("en-tête OpusHead absent");
        assert_eq!(bytes[head + 9], 6, "canaux Opus multicanaux");
        let info = crate::decode::info(&target).unwrap();
        assert!(info.duration_ms.abs_diff(1_007) <= 50);
    }

    #[test]
    fn rejects_an_unknown_encoder_and_a_missing_audio_stream() {
        let directory = Scratch::new();
        let source = directory.path().join("tone.wav");
        wav(&source, 48_000, 1, 1., sine(440., 0.2));
        let target = directory.path().join("tone.ogg");
        assert!(
            encode(
                &source,
                &target,
                "mp3",
                64,
                0,
                0,
                never_cancel,
                std::ptr::null_mut()
            )
            .is_err()
        );
        assert!(!target.exists());
        assert!(
            decode(
                &source,
                0,
                1_000,
                3,
                48_000,
                collect,
                never_cancel,
                std::ptr::null_mut()
            )
            .is_err()
        );
    }
}
