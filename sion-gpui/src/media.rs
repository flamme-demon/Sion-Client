//! Native FFmpeg decoding with bounded PCM and a single presentation frame.
//! No browser, canvas, JPEG transport or JavaScript timer is involved.
use crate::i18n::t;
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::backend::Event;
use anyhow::{Context, Result};
use gpui::RenderImage;
use sion_native_audio::playback::{self, ClipFeeder, LOCAL, RenderSource, Stream, VOCAL};

fn output(stream: Arc<Stream>, alive: impl Fn() -> bool) -> Result<()> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let source: Arc<dyn RenderSource> = stream.clone();
    playback::register(&source);
    let mut local = None;
    while !stream.stopped.load(Ordering::Acquire) && !stream.status().2 && alive() {
        let vocal = sion_native_audio::rendu_actif();
        stream
            .route
            .store(if vocal { VOCAL } else { LOCAL }, Ordering::Release);
        if vocal {
            local.take();
        } else if local.is_none() {
            let device = cpal::default_host()
                .default_output_device()
                .context(t("gpui.ui.no_audio_output_available"))?;
            let config = device.default_output_config()?;
            let rate = config.sample_rate();
            let channels = config.channels() as usize;
            let callback_source = stream.clone();
            let mut converted = Vec::new();
            let output = match config.sample_format() {
                cpal::SampleFormat::F32 => device.build_output_stream(
                    config.into(),
                    move |samples: &mut [f32], _: &cpal::OutputCallbackInfo| {
                        callback_source.output(samples, rate, channels)
                    },
                    |error| log::warn!("Sortie audio : {error}"),
                    None,
                )?,
                cpal::SampleFormat::I16 => device.build_output_stream(
                    config.into(),
                    move |samples: &mut [i16], _: &cpal::OutputCallbackInfo| {
                        converted.resize(samples.len(), 0.);
                        callback_source.output(&mut converted, rate, channels);
                        for (sample, value) in samples.iter_mut().zip(converted.iter()) {
                            *sample = (value.clamp(-1., 1.) * i16::MAX as f32) as i16;
                        }
                    },
                    |error| log::warn!("Sortie audio : {error}"),
                    None,
                )?,
                format => anyhow::bail!(crate::i18n::args(
                    "gpui.audioFormatUnsupported",
                    &[("format", format!("{format:?}"))]
                )),
            };
            output.play()?;
            local = Some(output);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

pub async fn play_clip(
    path: PathBuf,
    gain: f32,
    events: async_channel::Sender<Event>,
) -> Result<()> {
    static CLIPS: LazyLock<Arc<tokio::sync::Semaphore>> =
        LazyLock::new(|| Arc::new(tokio::sync::Semaphore::new(8)));
    static DECODERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let permit = match CLIPS.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            let _ = tokio::fs::remove_file(&path).await;
            return Ok(());
        }
    };
    let decoder = DECODERS.acquire().await?;
    let (output, permit) = tokio::task::spawn_blocking(move || {
        let _decoder = decoder;
        let mut command = crate::hidden_command("ffmpeg");
        command
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-threads",
                "1",
                "-i",
            ])
            .arg(&path)
            .args([
                "-t", "20", "-vn", "-f", "s16le", "-ar", "48000", "-ac", "2", "pipe:1",
            ]);
        let output =
            sion_inference::decode_media(&mut command, Duration::from_secs(30), 20 * 48000 * 2 * 2);
        let _ = std::fs::remove_file(&path);
        output
            .map(|output| (output, permit))
            .map_err(anyhow::Error::msg)
    })
    .await??;
    anyhow::ensure!(
        output.status.success(),
        t("gpui.ui.cannot_decode_this_sound")
    );
    let pcm = output
        .stdout
        .chunks_exact(2)
        .map(|bytes| i16::from_le_bytes([bytes[0], bytes[1]]))
        .collect::<Vec<_>>();
    anyhow::ensure!(!pcm.is_empty(), t("gpui.ui.the_file_contains_no_audio"));
    std::thread::Builder::new()
        .name("sion-sound".into())
        .spawn(move || {
            let _permit = permit;
            let stream = Stream::new(gain.clamp(0., 3.));
            let feeder = ClipFeeder::new(pcm, 2);
            if feeder.feed(&stream).is_err() {
                return;
            }
            if let Err(error) = output_audio_clip(stream, feeder) {
                let _ = events.try_send(Event::Failed {
                    id: None,
                    message: error.to_string(),
                });
            }
        })?;
    Ok(())
}

fn output_audio_clip(stream: Arc<Stream>, feeder: ClipFeeder) -> Result<()> {
    output(stream.clone(), || feeder.feed(&stream).is_ok())
}

/// The overlay calls this with the first displayed frame. Reuse the native
/// output routing so the call's echo canceller sees exactly this audio too.
#[cfg(feature = "native-voice")]
pub fn play_short_audio(
    samples: Vec<i16>,
    gain: f32,
    alive: impl Fn() -> bool + Send + 'static,
) -> Result<()> {
    if samples.is_empty() || !alive() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("sion-clip-audio".into())
        .spawn(move || {
            let stream = Stream::new(gain.clamp(0., 3.));
            let feeder = ClipFeeder::new(samples, 1);
            if let Err(error) = output(stream.clone(), || alive() && feeder.feed(&stream).is_ok()) {
                log::warn!("Audio Sion : {error:#}");
            }
            // A render callback may still hold the weak registry entry briefly.
            stream.stopped.store(true, Ordering::Release);
        })?;
    Ok(())
}

#[derive(Clone, Debug)]
pub struct MediaInfo {
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub audio: bool,
}

struct Clock {
    start: Instant,
    paused: Option<Instant>,
    stopped_for: Duration,
}

pub struct Player {
    decoder: Option<Arc<crate::video_loader::Decoder>>,
    background: bool,
    blur: bool,
    pub id: u64,
    pub path: PathBuf,
    pub info: MediaInfo,
    pub offset_ms: u64,
    pub audio: Arc<Stream>,
    stopped: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    clock: Arc<Mutex<Clock>>,
    frame: Arc<Mutex<Option<Arc<RenderImage>>>>,
    notification: Arc<AtomicBool>,
    video_done: Arc<AtomicBool>,
    failure: Arc<Mutex<Option<String>>>,
    children: Mutex<Vec<Arc<Mutex<Child>>>>,
}

impl Player {
    #[cfg(debug_assertions)]
    pub fn native_decoding(&self) -> bool {
        self.decoder.is_some()
    }
    pub fn open_with_state(
        path: PathBuf,
        offset_ms: u64,
        gain: f32,
        paused: bool,
        events: async_channel::Sender<Event>,
    ) -> Result<Arc<Self>> {
        Self::open_options(path, offset_ms, events, false, false, gain, paused)
    }
    pub fn open_background(
        path: PathBuf,
        events: async_channel::Sender<Event>,
        blur: bool,
    ) -> Result<Arc<Self>> {
        Self::open_options(path, 0, events, true, blur, 0., false)
    }
    fn open_options(
        path: PathBuf,
        offset_ms: u64,
        events: async_channel::Sender<Event>,
        background: bool,
        blur: bool,
        gain: f32,
        paused: bool,
    ) -> Result<Arc<Self>> {
        let mut decoder = crate::video_loader::available();
        let mut info = if let Some(native) = &decoder {
            match native.info(&path) {
                Ok(info) => MediaInfo {
                    duration_ms: info.duration_ms,
                    width: info.width,
                    height: info.height,
                    audio: info.audio != 0,
                },
                Err(error) => {
                    log::warn!(
                        "Métadonnées natives indisponibles, essai du lecteur externe : {error:#}"
                    );
                    decoder = None;
                    info(&path)?
                }
            }
        } else {
            info(&path)?
        };
        if background {
            info.audio = false;
        }
        anyhow::ensure!(
            info.audio || (info.width > 0 && info.height > 0),
            t("gpui.ui.cannot_play_this_file")
        );
        let audio = Stream::new(gain.clamp(0., 3.));
        audio.paused.store(paused, Ordering::Release);
        let start = Instant::now();
        let player = Arc::new(Self {
            decoder,
            background,
            blur,
            id: uuid::Uuid::new_v4().as_u64_pair().0,
            path,
            info,
            offset_ms,
            audio,
            stopped: Arc::new(AtomicBool::new(false)),
            paused: Arc::new(AtomicBool::new(paused)),
            clock: Arc::new(Mutex::new(Clock {
                start,
                paused: paused.then_some(start),
                stopped_for: Duration::ZERO,
            })),
            frame: Arc::new(Mutex::new(None)),
            notification: Arc::new(AtomicBool::new(false)),
            video_done: Arc::new(AtomicBool::new(false)),
            failure: Arc::new(Mutex::new(None)),
            children: Mutex::new(vec![]),
        });
        if player.info.audio {
            player.start_audio(events.clone())?;
        }
        if player.info.width > 0 && player.info.height > 0 {
            player.start_video(events.clone())?;
        }
        if background {
            return Ok(player);
        }
        let stopped = player.stopped.clone();
        let id = player.id;
        let weak = Arc::downgrade(&player);
        std::thread::Builder::new()
            .name("sion-player-clock".into())
            .spawn(move || {
                while !stopped.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(250));
                    let Some(player) = weak.upgrade() else { break };
                    if player.paused() {
                        continue;
                    }
                    if events.try_send(Event::PlayerTick(id)).is_err() && events.is_closed() {
                        break;
                    }
                    if player.ended() {
                        break;
                    }
                }
            })?;
        Ok(player)
    }

    pub fn position_ms(&self) -> u64 {
        let position = self.raw_position_ms();
        if !self.background && self.info.duration_ms > 0 {
            position.min(self.info.duration_ms)
        } else {
            position
        }
    }
    pub fn error(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
    pub fn ended(&self) -> bool {
        !self.background
            && ((self.info.duration_ms > 0 && self.raw_position_ms() >= self.info.duration_ms)
                || (self.info.audio && self.audio.status().2)
                || (self.info.duration_ms == 0
                    && !self.info.audio
                    && self.video_done.load(Ordering::Acquire)))
    }
    fn raw_position_ms(&self) -> u64 {
        if self.info.audio {
            self.offset_ms + self.audio.status().0
        } else {
            let clock = self.clock.lock().unwrap_or_else(|e| e.into_inner());
            let end = clock.paused.unwrap_or_else(Instant::now);
            self.offset_ms
                + end
                    .duration_since(clock.start)
                    .saturating_sub(clock.stopped_for)
                    .as_millis() as u64
        }
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }
    pub fn toggle_pause(&self) {
        self.set_paused(!self.paused());
    }
    pub fn set_paused(&self, paused: bool) {
        if self.paused.swap(paused, Ordering::AcqRel) == paused {
            return;
        }
        self.audio.paused.store(paused, Ordering::Release);
        let mut clock = self.clock.lock().unwrap_or_else(|e| e.into_inner());
        if paused {
            clock.paused = Some(Instant::now());
        } else if let Some(since) = clock.paused.take() {
            clock.stopped_for += since.elapsed();
        }
    }
    pub fn take_frame(&self) -> Option<Arc<RenderImage>> {
        let mut frame = self.frame.lock().unwrap_or_else(|e| e.into_inner());
        self.notification.store(false, Ordering::Release);
        frame.take()
    }

    pub fn stop(&self) {
        if self.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        self.audio.stopped.store(true, Ordering::Release);
        for child in self
            .children
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
        {
            // Child stdout readers unblock after kill. Reap off the UI thread.
            std::thread::spawn(move || {
                let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
                let _ = child.kill();
                let _ = child.wait();
            });
        }
        self.frame.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    fn command(&self, video: bool) -> std::process::Command {
        let mut command = crate::hidden_command("ffmpeg");
        command.args(["-threads", "1", "-filter_threads", "1"]);
        if self.background {
            command.args(["-stream_loop", "-1"]);
        }
        if video {
            command.arg("-noaccurate_seek");
        }
        let offset = if video {
            let fps = if self.background { 12 } else { 30 };
            (self.offset_ms * fps / 1000) as f64 / fps as f64
        } else {
            self.offset_ms as f64 / 1000.
        };
        command
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-ss",
                &format!("{offset:.6}"),
                "-i",
            ])
            .arg(&self.path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        command
    }

    fn start_audio(self: &Arc<Self>, events: async_channel::Sender<Event>) -> Result<()> {
        if let Some(decoder) = self.decoder.clone() {
            let path = self.path.clone();
            let offset = self.offset_ms;
            let stream = self.audio.clone();
            let stopped = self.stopped.clone();
            let failures = events.clone();
            let id = self.id;
            let failure = self.failure.clone();
            std::thread::Builder::new()
                .name("sion-audio-native".into())
                .spawn(move || {
                    let result = decoder.audio(&path, offset, &stopped, |samples, _| {
                        for samples in samples.chunks(1920) {
                            while !stopped.load(Ordering::Acquire)
                                && (stream.paused.load(Ordering::Acquire)
                                    || stream.status().1 >= 48000)
                            {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            if stopped.load(Ordering::Acquire)
                                || stream.push(samples, 2, false).is_err()
                            {
                                return false;
                            }
                        }
                        true
                    });
                    if let Err(error) = result {
                        log::warn!("Décodage audio intégré : {error:#}");
                        *failure.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(t("gpui.ui.cannot_play_this_file").into());
                        let _ = failures.try_send(Event::PlayerFailed {
                            id,
                            message: t("gpui.ui.cannot_play_this_file").to_string(),
                        });
                    }
                    let _ = stream.push(&[], 2, true);
                })?;
            return self.start_audio_output(events);
        }
        let mut command = self.command(false);
        command.args(["-vn", "-f", "s16le", "-ar", "48000", "-ac", "2", "pipe:1"]);
        let mut child = command
            .spawn()
            .context(t("gpui.ui.cannot_start_audio_decoding"))?;
        let mut stdout = child
            .stdout
            .take()
            .context(t("gpui.ui.audio_decoder_output_missing"))?;
        self.children
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Arc::new(Mutex::new(child)));
        let stream = self.audio.clone();
        let stopped = self.stopped.clone();
        std::thread::Builder::new()
            .name("sion-audio-decode".into())
            .spawn(move || {
                let mut bytes = [0; 3840];
                let mut pending = Vec::with_capacity(3844);
                while !stopped.load(Ordering::Acquire) {
                    while stream.status().1 >= 48000 && !stopped.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    match stdout.read(&mut bytes) {
                        Ok(0) | Err(_) => break,
                        Ok(length) => {
                            pending.extend_from_slice(&bytes[..length]);
                            let complete = pending.len() / 4 * 4;
                            let pcm = pending[..complete]
                                .chunks_exact(2)
                                .map(|bytes| i16::from_le_bytes([bytes[0], bytes[1]]))
                                .collect::<Vec<_>>();
                            if stream.push(&pcm, 2, false).is_err() {
                                break;
                            }
                            pending.drain(..complete);
                        }
                    }
                }
                let _ = stream.push(&[], 2, true);
            })?;
        self.start_audio_output(events)
    }

    fn start_audio_output(self: &Arc<Self>, events: async_channel::Sender<Event>) -> Result<()> {
        let id = self.id;
        let failure = self.failure.clone();
        let stream = self.audio.clone();
        let stopped = self.stopped.clone();
        std::thread::Builder::new()
            .name("sion-audio-output".into())
            .spawn(move || {
                if let Err(error) = output(stream, || !stopped.load(Ordering::Acquire)) {
                    *failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(error.to_string());
                    let _ = events.try_send(Event::PlayerFailed {
                        id,
                        message: error.to_string(),
                    });
                }
            })?;
        Ok(())
    }

    fn start_video(self: &Arc<Self>, events: async_channel::Sender<Event>) -> Result<()> {
        if let Some(decoder) = self.decoder.clone() {
            let options = crate::video_loader::abi::Options {
                offset_ms: self.offset_ms,
                max_width: if self.background { 1024 } else { 1280 },
                max_height: if self.background { 576 } else { 720 },
                fps: if self.background { 12 } else { 30 },
                blur: u32::from(self.blur),
                looping: u32::from(self.background),
            };
            let path = self.path.clone();
            let stopped = self.stopped.clone();
            let weak = Arc::downgrade(self);
            let done = self.video_done.clone();
            let id = self.id;
            let failure = self.failure.clone();
            std::thread::Builder::new()
                .name("sion-video-native".into())
                .spawn(move || {
                    let mut first = true;
                    let result = decoder.video(&path, options, &stopped, |frame| {
                        let Some(player) = weak.upgrade() else {
                            return false;
                        };
                        while !stopped.load(Ordering::Acquire)
                            && !(first && player.paused())
                            && (player.paused() || player.raw_position_ms() < frame.timestamp_ms)
                        {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        if stopped.load(Ordering::Acquire) {
                            return false;
                        }
                        if !player.paused() && player.raw_position_ms() > frame.timestamp_ms + 150 {
                            return true;
                        }
                        let mut bytes =
                            Vec::with_capacity(frame.width as usize * frame.height as usize * 4);
                        for row in frame.bytes.chunks(frame.stride).take(frame.height as usize) {
                            bytes.extend_from_slice(&row[..frame.width as usize * 4]);
                        }
                        let image = image::RgbaImage::from_raw(frame.width, frame.height, bytes)
                            .expect("native BGRA dimensions");
                        *player.frame.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])));
                        first = false;
                        if !player.notification.swap(true, Ordering::AcqRel)
                            && events.try_send(Event::PlayerTick(player.id)).is_err()
                        {
                            player.notification.store(false, Ordering::Release);
                        }
                        true
                    });
                    done.store(true, Ordering::Release);
                    if let Err(error) = result {
                        log::warn!("Décodage vidéo intégré : {error:#}");
                        *failure.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some(t("gpui.ui.cannot_play_this_file").into());
                        let _ = events.try_send(Event::PlayerFailed {
                            id,
                            message: t("gpui.ui.cannot_play_this_file").to_string(),
                        });
                    }
                })?;
            return Ok(());
        }
        let scale = ((if self.background { 1024. } else { 1280. }) / self.info.width as f32)
            .min((if self.background { 576. } else { 720. }) / self.info.height as f32)
            .min(1.);
        let width = ((self.info.width as f32 * scale) as u32 / 2 * 2).max(2);
        let height = ((self.info.height as f32 * scale) as u32 / 2 * 2).max(2);
        let mut command = self.command(true);
        let fps = if self.background { 12 } else { 30 };
        command.args([
            "-an",
            "-vf",
            &format!(
                "fps=fps={fps}:start_time=0,scale={width}:{height}{}",
                if self.blur { ",gblur=sigma=12" } else { "" }
            ),
            "-pix_fmt",
            "bgra",
            "-f",
            "rawvideo",
            "pipe:1",
        ]);
        let mut child = command
            .spawn()
            .context(t("gpui.ui.cannot_start_video_decoding"))?;
        let mut stdout = child
            .stdout
            .take()
            .context(t("gpui.ui.video_decoder_output_missing"))?;
        self.children
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Arc::new(Mutex::new(child)));
        let player = Arc::downgrade(self);
        let stopped = self.stopped.clone();
        let done = self.video_done.clone();
        std::thread::Builder::new()
            .name("sion-video-decode".into())
            .spawn(move || {
                let mut bytes = vec![0; width as usize * height as usize * 4];
                let mut index = 0u64;
                while !stopped.load(Ordering::Acquire) && stdout.read_exact(&mut bytes).is_ok() {
                    let Some(player) = player.upgrade() else {
                        break;
                    };
                    let timestamp = player.offset_ms + index * 1000 / fps;
                    index += 1;
                    while !stopped.load(Ordering::Acquire)
                        && !(index == 1 && player.paused())
                        && (player.paused() || player.raw_position_ms() < timestamp)
                    {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    if stopped.load(Ordering::Acquire) {
                        break;
                    }
                    if !player.paused() && player.raw_position_ms() > timestamp + 150 {
                        continue;
                    }
                    let image = image::RgbaImage::from_raw(width, height, bytes.clone())
                        .expect("taille du tampon vidéo");
                    *player.frame.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])));
                    if !player.notification.swap(true, Ordering::AcqRel) {
                        if events.try_send(Event::PlayerTick(player.id)).is_err() {
                            player.notification.store(false, Ordering::Release);
                        }
                    }
                }
                done.store(true, Ordering::Release);
            })?;
        Ok(())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop();
    }
}

/// One silent, bounded hover thumbnail. No playback stream or audio device.
pub fn preview_frame(
    path: &Path,
    info: &MediaInfo,
    offset: u64,
    stopped: &AtomicBool,
) -> Result<Arc<RenderImage>> {
    anyhow::ensure!(!stopped.load(Ordering::Acquire), "Cancelled preview");
    let mut bytes = Vec::new();
    let (mut width, mut height) = (0, 0);
    if let Some(decoder) = crate::video_loader::available() {
        decoder.video(
            path,
            crate::video_loader::abi::Options {
                offset_ms: offset,
                max_width: 224,
                max_height: 126,
                fps: 30,
                blur: 0,
                looping: 0,
            },
            stopped,
            |frame| {
                width = frame.width;
                height = frame.height;
                for row in frame.bytes.chunks(frame.stride).take(height as usize) {
                    bytes.extend_from_slice(&row[..width as usize * 4]);
                }
                false
            },
        )?;
    } else {
        let scale = (224. / info.width.max(1) as f32)
            .min(126. / info.height.max(1) as f32)
            .min(1.);
        width = (info.width as f32 * scale) as u32 / 2 * 2;
        height = (info.height as f32 * scale) as u32 / 2 * 2;
        anyhow::ensure!(width > 0 && height > 0, "Invalid video dimensions");
        let output = crate::hidden_command("ffmpeg")
            .args([
                "-nostdin",
                "-v",
                "error",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-protocol_whitelist",
                "file",
                "-noaccurate_seek",
                "-ss",
                &format!("{:.6}", (offset * 30 / 1000) as f64 / 30.),
                "-i",
            ])
            .arg(path)
            .args([
                "-an",
                "-frames:v",
                "1",
                "-vf",
                &format!("fps=30:start_time=0,scale={width}:{height}"),
                "-pix_fmt",
                "bgra",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
            .output()?;
        anyhow::ensure!(output.status.success(), "Preview decoding failed");
        bytes = output.stdout;
    }
    anyhow::ensure!(!stopped.load(Ordering::Acquire), "Cancelled preview");
    let image = image::RgbaImage::from_raw(width, height, bytes).context("No preview image")?;
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
}

#[cfg(test)]
mod background_tests {
    use super::*;
    #[test]
    fn image_decode_keeps_small_originals_and_bounds_large_previews() {
        for (width, height, limit, expected) in [
            (450, 800, 4096, (450, 800)),
            (120, 60, 600, (120, 60)),
            (2000, 500, 600, (600, 150)),
        ] {
            let bitmap = image::RgbaImage::from_pixel(width, height, image::Rgba([180, 100, 50, 255]));
            let mut bytes = std::io::Cursor::new(Vec::new());
            bitmap.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
            let decoded = decode_image(bytes.into_inner(), limit).unwrap();
            let size = decoded.size(0);
            assert_eq!((u32::from(size.width), u32::from(size.height)), expected);
        }
    }

    #[test]
    fn paused_seek_delivers_a_frame_with_initial_mute_and_stops_clock_ticks_at_eof() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seek.mkv");
        let created = crate::hidden_command("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=32x24:rate=12",
                "-t",
                "0.5",
                "-an",
                "-c:v",
                "ffv1",
                "-threads",
                "1",
                "-y",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(created.status.success());
        let (events, receiver) = async_channel::bounded(64);
        let player = Player::open_with_state(path, 167, 0., true, events).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut frame = false;
        while Instant::now() < deadline {
            if player.take_frame().is_some() {
                frame = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(frame, "A paused seek must deliver its first frame");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(player.position_ms(), 167);
        assert!(player.audio.paused.load(Ordering::Acquire));
        player.audio.push(&[20000, 20000], 2, false).unwrap();
        player.set_paused(false);
        let mut muted = [1., 1.];
        player.audio.output(&mut muted, 48000, 2);
        assert_eq!(
            muted,
            [0., 0.],
            "The first rendered audio must already honor mute"
        );
        player.audio.set_gain(0.5).unwrap();
        player.audio.push(&[20000, 20000], 2, false).unwrap();
        player.audio.output(&mut muted, 48000, 2);
        assert!(muted[0] > 0.2);
        std::thread::sleep(Duration::from_millis(800));
        assert!(player.ended());
        assert_eq!(player.position_ms(), 500);
        while receiver.try_recv().is_ok() {}
        std::thread::sleep(Duration::from_millis(350));
        assert!(
            receiver.try_recv().is_err(),
            "No perpetual UI ticks after playback ended"
        );
        player.stop();
    }
    #[test]
    fn animated_background_loops_silently_pauses_and_releases_its_decoder() {
        let directory =
            std::env::temp_dir().join(format!("sion-background-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("loop.mkv");
        let result = crate::hidden_command("ffmpeg")
            .args([
                "-v",
                "error",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=32x24:rate=12",
                "-t",
                "0.25",
                "-c:v",
                "ffv1",
                "-threads",
                "1",
                "-y",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let (events, _receiver) = async_channel::bounded(16);
        let player = Player::open_background(path, events, true).unwrap();
        let native_available = crate::video_loader::available().is_some();
        assert_eq!(
            player.native_decoding(),
            native_available,
            "le fichier de test ne doit pas masquer un échec natif par le repli externe"
        );
        if native_available {
            assert!(
                player.children.lock().unwrap().is_empty(),
                "un décodeur externe a démarré malgré le module natif"
            );
        }
        struct Stop(Arc<Player>);
        impl Drop for Stop {
            fn drop(&mut self) {
                self.0.stop();
            }
        }
        let guard = Stop(player.clone());
        assert!(!player.info.audio);
        let frame_before = |timeout: Duration| {
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if player.take_frame().is_some() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        };
        assert!(
            frame_before(Duration::from_secs(3)),
            "première image absente"
        );
        std::thread::sleep(Duration::from_millis(600));
        player.take_frame();
        assert!(
            frame_before(Duration::from_secs(1)),
            "la vidéo ne boucle pas après sa durée de 250 ms"
        );
        player.set_paused(true);
        std::thread::sleep(Duration::from_millis(100));
        player.take_frame();
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            player.take_frame().is_none(),
            "le décodage continue en pause"
        );
        player.set_paused(false);
        assert!(
            frame_before(Duration::from_secs(1)),
            "la vidéo ne reprend pas"
        );
        let weak = Arc::downgrade(&player);
        drop(guard);
        drop(player);
        let deadline = Instant::now() + Duration::from_secs(2);
        while weak.upgrade().is_some() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            weak.upgrade().is_none(),
            "le lecteur reste retenu par son thread"
        );
        std::fs::remove_dir_all(directory).unwrap();
    }
}

pub(crate) fn info(path: &Path) -> Result<MediaInfo> {
    let output = crate::hidden_command("ffprobe")
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .context(t("gpui.ui.ffprobe_is_required_to_play_media"))?;
    anyhow::ensure!(output.status.success(), t("gpui.ui.cannot_play_this_file"));
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let streams = metadata["streams"]
        .as_array()
        .context(t("gpui.ui.no_audio_or_video_track_in_this_file"))?;
    let video = streams
        .iter()
        .find(|stream| stream["codec_type"] == "video");
    Ok(MediaInfo {
        duration_ms: (metadata["format"]["duration"]
            .as_str()
            .and_then(|text| text.parse::<f64>().ok())
            .unwrap_or_default()
            .max(0.)
            * 1000.) as u64,
        width: video
            .and_then(|video| video["width"].as_u64())
            .unwrap_or_default()
            .min(16384) as u32,
        height: video
            .and_then(|video| video["height"].as_u64())
            .unwrap_or_default()
            .min(16384) as u32,
        audio: streams.iter().any(|stream| stream["codec_type"] == "audio"),
    })
}
/// Decode on the I/O pool, with bounds before allocating decompressed pixels.
pub fn decode_image(
    bytes: Vec<u8>,
    max_side: u32,
) -> anyhow::Result<std::sync::Arc<gpui::RenderImage>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode()?;
    let max_side = max_side.max(1);
    // DynamicImage::thumbnail also enlarges small originals. In a viewer
    // capped at 4096 that turned a 450×800 photo into 2304×4096 pixels.
    let decoded = if decoded.width() > max_side || decoded.height() > max_side {
        decoded.thumbnail(max_side, max_side)
    } else {
        decoded
    };
    let mut rgba = decoded.into_rgba8();
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(std::sync::Arc::new(gpui::RenderImage::new(vec![
        image::Frame::new(rgba),
    ])))
}
