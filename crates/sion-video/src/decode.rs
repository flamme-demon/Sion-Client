use crate::abi::*;
use anyhow::{Context, Result};
use ffmpeg_next as ffmpeg;
use std::{
    ffi::{CStr, c_void},
    path::Path,
    sync::OnceLock,
};

pub fn initialize() -> Result<()> {
    static INITIALIZED: OnceLock<Result<(), String>> = OnceLock::new();
    INITIALIZED
        .get_or_init(|| {
            // SVT-AV1 v3/v4 prints its ~40-line configuration banner straight
            // to stderr on every encoder open, even with `log-level=0` and with
            // the FFmpeg log level at Error: it never goes through av_log. The
            // library reads `SVT_LOG` when the encoder handle is initialised
            // (measured: setting it after libavcodec is mapped still silences
            // the banner). Level 1 keeps real errors, drops info/warnings.
            if std::env::var_os("SVT_LOG").is_none() {
                // SAFETY: single-threaded first call (OnceLock); the variable
                // only selects the SVT log level, no other code depends on it.
                unsafe { std::env::set_var("SVT_LOG", "1") };
            }
            let versions = unsafe {
                [
                    (
                        ffmpeg::ffi::avformat_version() >> 16,
                        ffmpeg::ffi::LIBAVFORMAT_VERSION_MAJOR as u32,
                    ),
                    (
                        ffmpeg::ffi::avcodec_version() >> 16,
                        ffmpeg::ffi::LIBAVCODEC_VERSION_MAJOR as u32,
                    ),
                    (
                        ffmpeg::ffi::avutil_version() >> 16,
                        ffmpeg::ffi::LIBAVUTIL_VERSION_MAJOR as u32,
                    ),
                    (
                        ffmpeg::ffi::avfilter_version() >> 16,
                        ffmpeg::ffi::LIBAVFILTER_VERSION_MAJOR as u32,
                    ),
                    (
                        // Camera capture (lot 7) links libavdevice; a module
                        // built against another ABI must be refused before an
                        // input device is opened.
                        ffmpeg::ffi::avdevice_version() >> 16,
                        ffmpeg::ffi::LIBAVDEVICE_VERSION_MAJOR as u32,
                    ),
                    (
                        ffmpeg::ffi::swscale_version() >> 16,
                        ffmpeg::ffi::LIBSWSCALE_VERSION_MAJOR as u32,
                    ),
                    (
                        ffmpeg::ffi::swresample_version() >> 16,
                        ffmpeg::ffi::LIBSWRESAMPLE_VERSION_MAJOR as u32,
                    ),
                ]
            };
            if versions.iter().any(|(runtime, sdk)| runtime != sdk) {
                return Err("Incompatible FFmpeg ABI; decoder not opened".into());
            }
            ffmpeg::init().map_err(|error| error.to_string())?;
            ffmpeg::log::set_level(ffmpeg::log::Level::Error);
            Ok(())
        })
        .as_ref()
        .map_err(|error| anyhow::anyhow!(error.clone()))
        .copied()
}

pub(crate) fn open_input(
    path: &Path,
    cancel: Cancel,
    user: *mut c_void,
) -> Result<ffmpeg::format::context::Input> {
    initialize()?;
    anyhow::ensure!(path.is_file(), "A local regular file is required");
    let mut options = ffmpeg::Dictionary::new();
    // Nested playlists must never trigger remote I/O from the decoder.
    options.set("protocol_whitelist", "file");
    options.set("threads", "1");
    let address = user as usize;
    Ok(ffmpeg::format::input_with_interrupt_and_dictionary(
        path,
        move || {
            // SAFETY: the synchronous decode call keeps the callback context alive.
            unsafe { cancel(address as *mut c_void) != 0 }
        },
        options,
    )
    .context("Open local input")?)
}

fn input(path: &Path, cancel: Cancel, user: *mut c_void) -> Result<ffmpeg::format::context::Input> {
    open_input(path, cancel, user)
}

unsafe extern "C" fn never_cancel(_: *mut c_void) -> i32 {
    0
}

fn rotation(stream: &ffmpeg::Stream<'_>) -> Result<i32> {
    use ffmpeg::codec::packet::side_data::Type;
    let Some(side) = stream
        .side_data()
        .find(|data| data.kind() == Type::DisplayMatrix)
    else {
        return Ok(0);
    };
    anyhow::ensure!(side.data().len() >= 36, "Invalid display matrix");
    let mut matrix = [0i32; 9];
    for (value, bytes) in matrix.iter_mut().zip(side.data().chunks_exact(4)) {
        *value = i32::from_ne_bytes(bytes.try_into().unwrap());
    }
    // Mirrored / arbitrary transforms stay on the existing process backend.
    let determinant =
        i64::from(matrix[0]) * i64::from(matrix[4]) - i64::from(matrix[1]) * i64::from(matrix[3]);
    anyhow::ensure!(
        determinant > 0,
        "Display reflection requires the external backend"
    );
    let angle = unsafe { -ffmpeg::ffi::av_display_rotation_get(matrix.as_ptr()) }.rem_euclid(360.);
    let quarter = (angle / 90.).round();
    anyhow::ensure!(
        angle.is_finite() && (angle - quarter * 90.).abs() < 0.1,
        "Arbitrary rotation requires the external backend"
    );
    Ok((quarter as i32 * 90).rem_euclid(360))
}

pub fn info(path: &Path) -> Result<Info> {
    let input = input(path, never_cancel, std::ptr::null_mut())?;
    let mut result = Info {
        duration_ms: input.duration().max(0) as u64 / 1000,
        ..Info::default()
    };
    result.audio = u32::from(input.streams().best(ffmpeg::media::Type::Audio).is_some());
    if let Some(stream) = input.streams().best(ffmpeg::media::Type::Video) {
        let angle = rotation(&stream)?;
        let mut context = ffmpeg::codec::Context::from_parameters(stream.parameters())?;
        context.set_threading(ffmpeg::codec::threading::Config::count(1));
        let video = context.decoder().video()?;
        result.width = video.width();
        result.height = video.height();
        if angle == 90 || angle == 270 {
            std::mem::swap(&mut result.width, &mut result.height);
        }
        // Metadata callers cap at 16384 (the former ffprobe bound). Decoding
        // frames still enforces 8192 in graph().
        anyhow::ensure!(
            result.width <= 16384 && result.height <= 16384,
            "Video dimensions exceed 16384"
        );
        if result.duration_ms == 0 && stream.duration() > 0 {
            result.duration_ms =
                (stream.duration() as f64 * f64::from(stream.time_base()) * 1000.) as u64;
        }
    }
    Ok(result)
}

enum Output {
    Video(VideoCallback, Options),
    Audio(AudioCallback, u64),
}
impl Output {
    fn offset(&self) -> u64 {
        match self {
            Self::Video(_, o) => o.offset_ms,
            Self::Audio(_, o) => *o,
        }
    }
    fn kind(&self) -> ffmpeg::media::Type {
        match self {
            Self::Video(..) => ffmpeg::media::Type::Video,
            Self::Audio(..) => ffmpeg::media::Type::Audio,
        }
    }
}

fn graph(
    frame: &ffmpeg::Frame,
    time_base: ffmpeg::Rational,
    start: f64,
    output: &Output,
    rotation: i32,
) -> Result<ffmpeg::filter::Graph> {
    let mut graph = ffmpeg::filter::Graph::new();
    // SAFETY: initialize() checked all ABIs. Graph and frame are owned locally.
    unsafe {
        (*graph.as_mut_ptr()).nb_threads = 1;
    }
    let raw = unsafe { &*frame.as_ptr() };
    let (source, sink, args, spec) = match output {
        Output::Video(_, options) => {
            anyhow::ensure!(
                raw.width > 0 && raw.height > 0 && raw.width <= 8192 && raw.height <= 8192,
                "Video dimensions out of bounds"
            );
            let (source_width, source_height) = if rotation == 90 || rotation == 270 {
                (raw.height, raw.width)
            } else {
                (raw.width, raw.height)
            };
            let scale = (options.max_width as f64 / source_width as f64)
                .min(options.max_height as f64 / source_height as f64)
                .min(if options.fps == 0 { 2. } else { 1. });
            // Overlay cadence uses the same bounded 2x upscale and nearest
            // even dimensions as the shared meme frame. Scale once in FFmpeg,
            // not again in TinySkia for every fade/presentation tick.
            let even = |value: f64| {
                if options.fps == 0 {
                    ((value / 2.).round() as u32 * 2).max(2)
                } else {
                    (value as u32 / 2 * 2).max(2)
                }
            };
            let width = even(source_width as f64 * scale);
            let height = even(source_height as f64 * scale);
            let transform = match rotation {
                90 => ",transpose=clock",
                180 => ",hflip,vflip",
                270 => ",transpose=cclock",
                _ => "",
            };
            let args = format!(
                "video_size={}x{}:pix_fmt={}:time_base={}/{}:pixel_aspect=1/1",
                raw.width,
                raw.height,
                raw.format,
                time_base.numerator(),
                time_base.denominator()
            );
            let cadence = if options.fps == 0 {
                format!("trim=start={},", options.offset_ms as f64 / 1000.)
            } else {
                let start_frame = options.offset_ms.saturating_mul(u64::from(options.fps)) / 1000;
                format!(
                    "fps=fps={}:start_time={},",
                    options.fps,
                    start_frame as f64 / f64::from(options.fps)
                )
            };
            let spec = format!(
                "setpts=PTS-({start})/TB,{cadence}{}scale={width}:{height}{},format=bgra",
                if transform.is_empty() {
                    String::new()
                } else {
                    format!("{},", &transform[1..])
                },
                if options.blur != 0 {
                    format!(",gblur=sigma={}", options.blur)
                } else {
                    String::new()
                }
            );
            ("buffer", "buffersink", args, spec)
        }
        Output::Audio(_, offset) => {
            anyhow::ensure!(
                raw.format >= 0
                    && raw.format < ffmpeg::ffi::AVSampleFormat::AV_SAMPLE_FMT_NB as i32,
                "Unknown sample format"
            );
            let format = unsafe {
                ffmpeg::ffi::av_get_sample_fmt_name(std::mem::transmute::<
                    i32,
                    ffmpeg::ffi::AVSampleFormat,
                >(raw.format))
            };
            anyhow::ensure!(
                !format.is_null() && raw.sample_rate > 0,
                "Unsupported audio format"
            );
            let name = unsafe { CStr::from_ptr(format) }.to_str()?;
            let channels = raw.ch_layout.nb_channels;
            anyhow::ensure!(channels > 0 && channels <= 32, "Unsupported channel layout");
            let mut layout = [0i8; 256];
            let described = unsafe {
                ffmpeg::ffi::av_channel_layout_describe(
                    &raw.ch_layout,
                    layout.as_mut_ptr(),
                    layout.len(),
                )
            };
            anyhow::ensure!(
                described >= 0 && (described as usize) < layout.len(),
                "Invalid channel layout"
            );
            let layout = unsafe { CStr::from_ptr(layout.as_ptr()) }.to_str()?;
            let args = format!(
                "time_base={}/{}:sample_rate={}:sample_fmt={name}:channel_layout={layout}",
                time_base.numerator(),
                time_base.denominator(),
                raw.sample_rate
            );
            let spec = format!(
                "asetpts=PTS-({start})/TB,atrim=start={},aformat=sample_fmts=s16:sample_rates=48000:channel_layouts=stereo",
                *offset as f64 / 1000.
            );
            ("abuffer", "abuffersink", args, spec)
        }
    };
    graph
        .add(
            &ffmpeg::filter::find(source).context("Input filter unavailable")?,
            "in",
            &args,
        )
        .context("Create input filter")?;
    graph
        .add(
            &ffmpeg::filter::find(sink).context("Output filter unavailable")?,
            "out",
            "",
        )
        .context("Create output filter")?;
    graph
        .output("in", 0)?
        .input("out", 0)?
        .parse(&spec)
        .context("Parse filter graph")?;
    graph.validate().context("Configure filter graph")?;
    Ok(graph)
}

fn drain(
    graph: &mut ffmpeg::filter::Graph,
    output: &Output,
    user: *mut c_void,
    loop_base: u64,
    last: &mut Option<u64>,
) -> Result<bool> {
    let mut frame = unsafe { ffmpeg::Frame::empty() };
    loop {
        match graph.get("out").unwrap().sink().frame(&mut frame) {
            Err(ffmpeg::Error::Eof) => return Ok(true),
            Err(ffmpeg::Error::Other { errno }) if errno == ffmpeg::error::EAGAIN => {
                return Ok(true);
            }
            Err(error) => return Err(anyhow::Error::from(error).context("Receive filtered frame")),
            Ok(()) => {}
        }
        let time_base = graph.get("out").unwrap().sink().time_base();
        let timestamp_ms = loop_base
            + (frame.pts().unwrap_or(0) as f64 * f64::from(time_base) * 1000.)
                .round()
                .max(0.) as u64;
        let first_frame = last.is_none();
        *last = Some(timestamp_ms);
        let keep_going = match output {
            Output::Video(callback, _) => {
                // SAFETY: the sink is constrained to BGRA, and this owning Frame
                // keeps the planes alive until the callback returns. Do not use
                // Video::wrap here: its Drop frees even a borrowed AVFrame.
                let raw = unsafe { &*frame.as_ptr() };
                anyhow::ensure!(raw.linesize[0] > 0 && raw.height > 0, "Invalid BGRA plane");
                let view = VideoFrame {
                    data: raw.data[0],
                    length: raw.linesize[0] as usize * raw.height as usize,
                    stride: raw.linesize[0] as usize,
                    width: raw.width as u32,
                    height: raw.height as u32,
                    timestamp_ms,
                };
                unsafe { callback(user, &view) != 0 }
            }
            Output::Audio(callback, offset) => {
                let raw = unsafe { &*frame.as_ptr() };
                anyhow::ensure!(
                    raw.nb_samples >= 0 && raw.ch_layout.nb_channels == 2,
                    "Invalid stereo PCM frame"
                );
                let view = AudioFrame {
                    data: raw.data[0].cast(),
                    samples: raw.nb_samples as usize * 2,
                    timestamp_ms,
                };
                if first_frame {
                    // PCM loses PTS once queued in the existing mixer. Retain
                    // any initial audio delay relative to the video clock.
                    let first_sample =
                        (frame.pts().unwrap_or(0) as f64 * f64::from(time_base) * 48000.)
                            .round()
                            .max(0.) as u64;
                    let mut gap = first_sample.saturating_sub(offset.saturating_mul(48));
                    // Codec preroll/resampler latency can shift the first PTS by
                    // a few milliseconds even when the PCM starts at the seek
                    // target. Preserve meaningful track delays, not that jitter.
                    if gap <= 960 {
                        gap = 0;
                    }
                    let zeros = [0i16; 1920];
                    while gap > 0 {
                        let count = gap.min(960);
                        let silence = AudioFrame {
                            data: zeros.as_ptr(),
                            samples: count as usize * 2,
                            timestamp_ms: *offset,
                        };
                        if unsafe { callback(user, &silence) == 0 } {
                            return Ok(false);
                        }
                        gap -= count;
                    }
                }
                unsafe { callback(user, &view) != 0 }
            }
        };
        if !keep_going {
            return Ok(false);
        }
    }
}

fn play(path: &Path, output: Output, cancel: Cancel, user: *mut c_void) -> Result<()> {
    use ffmpeg::Rescale;
    let mut epoch_us = 0i64;
    let mut filter = None;
    let mut last = None;
    loop {
        if unsafe { cancel(user) != 0 } {
            return Ok(());
        }
        let mut input = input(path, cancel, user)?;
        let stream = input
            .streams()
            .best(output.kind())
            .context("Media stream missing")?;
        let index = stream.index();
        let time_base = stream.time_base();
        let stream_duration_us = stream.duration().max(0).rescale(time_base, (1, 1_000_000));
        let rotation = if output.kind() == ffmpeg::media::Type::Video {
            rotation(&stream)?
        } else {
            0
        };
        let mut context = ffmpeg::codec::Context::from_parameters(stream.parameters())?;
        context.set_threading(ffmpeg::codec::threading::Config::count(1));
        let codec = ffmpeg::decoder::find(context.id()).context("Codec unavailable")?;
        let mut decoder = context.decoder().open_as(codec).context("Open decoder")?;
        // SAFETY: initialized ABI checked above; AV_NOPTS_VALUE is not a start.
        let start_us = unsafe { (*input.as_ptr()).start_time };
        let start_us = if start_us == ffmpeg::ffi::AV_NOPTS_VALUE {
            0
        } else {
            start_us
        };
        if output.offset() > 0 {
            let target = start_us
                .saturating_add(output.offset().saturating_mul(1000).min(i64::MAX as u64) as i64);
            // Some local containers cannot seek; trim then discards the preroll.
            let _ = input.seek(target, ..target);
        }
        let declared_duration_us = input.duration().max(stream_duration_us).max(0);
        let mut decoded_end_us = 0i64;
        let mut frame = unsafe { ffmpeg::Frame::empty() };
        let mut receive = |decoder: &mut ffmpeg::decoder::Opened| -> Result<bool> {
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
                let pts = frame.timestamp().or(frame.pts());
                if let Some(pts) = pts {
                    let duration = frame.packet().duration.max(1);
                    decoded_end_us = decoded_end_us
                        .max((pts + duration).rescale(time_base, (1, 1_000_000)) - start_us);
                }
                // Keep one FPS/filter graph across loops. Resetting it at every
                // EOF rounds each short GIF/video loop up to a full frame and
                // gradually changes its speed. Feed the continuous source PTS.
                frame.set_pts(
                    pts.map(|pts| pts.saturating_add(epoch_us.rescale((1, 1_000_000), time_base))),
                );
                if filter.is_none() {
                    filter = Some(graph(
                        &frame,
                        time_base,
                        start_us as f64 / 1_000_000.,
                        &output,
                        rotation,
                    )?);
                }
                let graph = filter.as_mut().unwrap();
                graph
                    .get("in")
                    .unwrap()
                    .source()
                    .add(&frame)
                    .context("Feed filter graph")?;
                if !drain(graph, &output, user, 0, &mut last)? {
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
            if !receive(&mut decoder)? {
                return Ok(());
            }
        }
        decoder.send_eof().context("Finish decoder")?;
        if !receive(&mut decoder)? {
            return Ok(());
        }
        if matches!(&output, Output::Video(_, options) if options.looping != 0)
            && decoded_end_us > 0
        {
            // Container duration may be rounded up (e.g. Matroska milliseconds).
            // Use the actual final frame end to match continuous demux looping.
            epoch_us = epoch_us.saturating_add(if decoded_end_us > 0 {
                decoded_end_us
            } else {
                declared_duration_us
            });
            continue;
        }
        if let Some(graph) = &mut filter {
            graph
                .get("in")
                .unwrap()
                .source()
                .flush()
                .context("Finish filters")?;
            if !drain(graph, &output, user, 0, &mut last)? {
                return Ok(());
            }
        }
        return Ok(());
    }
}

pub fn video(
    path: &Path,
    options: Options,
    callback: VideoCallback,
    cancel: Cancel,
    user: *mut c_void,
) -> Result<()> {
    anyhow::ensure!(
        options.fps <= 60
            && (2..=4096).contains(&options.max_width)
            && (2..=4096).contains(&options.max_height),
        "Invalid output limits"
    );
    play(path, Output::Video(callback, options), cancel, user)
}
pub fn audio(
    path: &Path,
    offset: u64,
    callback: AudioCallback,
    cancel: Cancel,
    user: *mut c_void,
) -> Result<()> {
    play(path, Output::Audio(callback, offset), cancel, user)
}
