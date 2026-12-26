//! Native FFmpeg decoding with bounded PCM and a single presentation frame.
//! No browser, canvas, JPEG transport or JavaScript timer is involved.
use crate::i18n::t;
use crate::light_background as light;
use crate::sync_ext::LockExt;
use std::{
    path::{Path, PathBuf},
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

fn output(
    stream: Arc<Stream>,
    alive: impl Fn() -> bool,
    label: Option<&str>,
    requested: Option<Instant>,
) -> Result<()> {
    // Harnais : un puits virtuel consomme les vrais échantillons PCM au rythme
    // réel, sans toucher au périphérique ni au profil de l'utilisateur. La
    // position reste celle des échantillons consommés par `Stream::output`,
    // jamais une horloge indépendante. Jamais actif hors build de debug.
    #[cfg(debug_assertions)]
    if std::env::var_os("SION_GPUI_TEST_AUDIO_SINK").is_some() {
        return output_test_sink(stream, alive);
    }
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let source: Arc<dyn RenderSource> = stream.clone();
    playback::register(&source);
    let mut local = None;
    let mut previous_route = None;
    while !stream.stopped.load(Ordering::Acquire) && !stream.status().2 && alive() {
        let vocal = sion_native_audio::rendu_actif();
        if previous_route != Some(vocal) {
            if let Some(label) = label {
                log::info!(
                    "[Sion][cue] {label}: route {} (rendu_actif={vocal})",
                    if vocal { "VOCAL" } else { "LOCAL" }
                );
            }
            previous_route = Some(vocal);
        }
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
            let format = config.sample_format();
            if let Some(label) = label {
                log::info!(
                    "[Sion][cue] {label}: sortie locale ouverte (périphérique={}, {rate} Hz, {channels} canaux, format={format:?})",
                    device
                );
            }
            let callback_source = stream.clone();
            let mut converted = Vec::new();
            let output = match format {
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
    if let Some(label) = label {
        let (played_ms, _, finished) = stream.status();
        let stopped = stream.stopped.load(Ordering::Acquire);
        let reason = if finished {
            "fin de clip"
        } else if !alive() {
            "annulé (époque changée)"
        } else if stopped {
            "arrêté"
        } else {
            "arrêt inconnu"
        };
        let elapsed = requested
            .map(|start| start.elapsed().as_millis())
            .unwrap_or_default();
        log::info!(
            "[Sion][cue] {label}: sortie ({reason}, position={played_ms} ms, écoulé={elapsed} ms depuis la demande)"
        );
    }
    Ok(())
}

/// Puits de test : consomme de vrais échantillons via la même API `Stream` que
/// le callback CPAL, à 48 kHz stéréo et par tranches de 10 ms. La position
/// affichée reste donc `queue.played`, c'est-à-dire le PCM réellement consommé.
#[cfg(debug_assertions)]
fn output_test_sink(stream: Arc<Stream>, alive: impl Fn() -> bool) -> Result<()> {
    const RATE: u32 = 48_000;
    const FRAMES: usize = 480;
    let mut samples = vec![0.0f32; FRAMES * 2];
    let source: Arc<dyn RenderSource> = stream.clone();
    playback::register(&source);
    while !stream.stopped.load(Ordering::Acquire) && !stream.status().2 && alive() {
        stream.route.store(LOCAL, Ordering::Release);
        stream.output(&mut samples, RATE, 2);
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

/// Décode au plus 20 s et met le clip en lecture. Rend la durée du PCM
/// réellement admis, en ms, et `None` quand rien n'a été mis en lecture
/// (budget de clips épuisé) : le conteneur peut ne porter aucune durée ou en
/// annoncer une fausse, seule la longueur décodée décrit ce qui est joué —
/// comme la durée du buffer Web Audio de `decodeNativeSoundboardPcm`.
pub async fn play_clip(
    path: PathBuf,
    gain: f32,
    events: async_channel::Sender<Event>,
) -> Result<Option<u64>> {
    static CLIPS: LazyLock<Arc<tokio::sync::Semaphore>> =
        LazyLock::new(|| Arc::new(tokio::sync::Semaphore::new(8)));
    static DECODERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    let permit = match CLIPS.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            let _ = tokio::fs::remove_file(&path).await;
            return Ok(None);
        }
    };
    let decoder = DECODERS.acquire().await?;
    let (pcm, permit) = tokio::task::spawn_blocking(move || {
        let _decoder = decoder;
        let result = (|| -> Result<Vec<i16>> {
            let module = crate::video_loader::available()
                .context(t("gpui.ui.native_video_module_required"))?;
            let stopped = AtomicBool::new(false);
            let mut pcm = Vec::new();
            module
                .decode_audio(&path, 0, 20_000, 2, 48_000, &stopped, |samples, _| {
                    pcm.extend_from_slice(samples);
                    true
                })
                .context(t("gpui.ui.cannot_decode_this_sound"))?;
            Ok(pcm)
        })();
        let _ = std::fs::remove_file(&path);
        result.map(|pcm| (pcm, permit))
    })
    .await??;
    anyhow::ensure!(!pcm.is_empty(), t("gpui.ui.the_file_contains_no_audio"));
    let duration_ms = clip_duration_ms(pcm.len());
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
    Ok(Some(duration_ms))
}

/// Le décodeur rend du PCM entrelacé stéréo 48 kHz (`sion_audio_decode_v1`) :
/// une trame vaut deux échantillons. La durée est arrondie à la milliseconde
/// la plus proche, jamais tronquée.
fn clip_duration_ms(interleaved_samples: usize) -> u64 {
    let frames = (interleaved_samples / 2) as u64;
    (frames * 1_000 + 24_000) / 48_000
}

fn output_audio_clip(stream: Arc<Stream>, feeder: ClipFeeder) -> Result<()> {
    output(stream.clone(), || feeder.feed(&stream).is_ok(), None, None)
}

/// The overlay calls this with the first displayed frame. Reuse the native
/// output routing so the call's echo canceller sees exactly this audio too.
#[cfg(feature = "native-voice")]
pub fn play_short_audio(
    samples: Vec<i16>,
    gain: f32,
    alive: impl Fn() -> bool + Send + 'static,
) -> Result<()> {
    play_short_audio_labelled(samples, gain, None, alive)
}

/// Même lecture que `play_short_audio`, avec un libellé de diagnostic
/// (`join #3`) recopié dans chaque journal `[Sion][cue]` du chemin de sortie.
#[cfg(feature = "native-voice")]
pub fn play_short_audio_traced(
    samples: Vec<i16>,
    gain: f32,
    label: String,
    alive: impl Fn() -> bool + Send + 'static,
) -> Result<()> {
    play_short_audio_labelled(samples, gain, Some(label), alive)
}

#[cfg(feature = "native-voice")]
fn play_short_audio_labelled(
    samples: Vec<i16>,
    gain: f32,
    label: Option<String>,
    alive: impl Fn() -> bool + Send + 'static,
) -> Result<()> {
    let requested = Instant::now();
    if samples.is_empty() || !alive() {
        if let Some(label) = label.as_deref() {
            log::info!(
                "[Sion][cue] {label}: annulé avant démarrage ({} échantillons, gain={gain:.2})",
                samples.len()
            );
        }
        return Ok(());
    }
    std::thread::Builder::new()
        .name("sion-clip-audio".into())
        .spawn(move || {
            if let Some(label) = label.as_deref() {
                log::info!("[Sion][cue] {label}: thread sion-clip-audio démarré");
            }
            let stream = Stream::new(gain.clamp(0., 3.));
            let feeder = ClipFeeder::new(samples, 1);
            if let Err(error) = output(
                stream.clone(),
                || alive() && feeder.feed(&stream).is_ok(),
                label.as_deref(),
                Some(requested),
            ) {
                if let Some(label) = label.as_deref() {
                    log::warn!("[Sion][cue] {label}: sortie audio impossible : {error:#}");
                } else {
                    log::warn!("Audio Sion : {error:#}");
                }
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

impl MediaInfo {
    /// Same bounds as the former ffprobe path: metadata only, dimensions capped
    /// at 16384. The native decoder already applies rotation.
    pub(crate) fn from_native(info: crate::video_loader::abi::Info) -> Self {
        Self {
            duration_ms: info.duration_ms,
            width: info.width.min(16384),
            height: info.height.min(16384),
            audio: info.audio != 0,
        }
    }
}

struct Clock {
    start: Instant,
    paused: Option<Instant>,
    stopped_for: Duration,
}

pub struct Player {
    decoder: Arc<crate::video_loader::Decoder>,
    background: bool,
    blur: bool,
    /// Fond vidéo : place de sa copie allégée (`light_background`).
    light: Option<PathBuf>,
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
}

impl Player {
    /// Preview traces keep this flag so checks can assert that no external
    /// decoder is ever started: every player is native now.
    #[cfg(any(debug_assertions, test))]
    pub fn native_decoding(&self) -> bool {
        true
    }
    pub fn open_with_state(
        path: PathBuf,
        offset_ms: u64,
        gain: f32,
        paused: bool,
        events: async_channel::Sender<Event>,
    ) -> Result<Arc<Self>> {
        Self::open_options(path, offset_ms, events, false, false, gain, paused, None)
    }
    pub fn open_background(
        path: PathBuf,
        events: async_channel::Sender<Event>,
        blur: bool,
        light_folder: Option<&Path>,
    ) -> Result<Arc<Self>> {
        let light = light_folder.and_then(|folder| crate::light_background::path(folder, &path));
        Self::open_options(path, 0, events, true, blur, 0., false, light)
    }
    #[allow(clippy::too_many_arguments)]
    fn open_options(
        path: PathBuf,
        offset_ms: u64,
        events: async_channel::Sender<Event>,
        background: bool,
        blur: bool,
        gain: f32,
        paused: bool,
        light: Option<PathBuf>,
    ) -> Result<Arc<Self>> {
        let decoder =
            crate::video_loader::available().context(t("gpui.ui.native_video_module_required"))?;
        let mut info = MediaInfo::from_native(
            decoder
                .info(&path)
                .context(t("gpui.ui.cannot_play_this_file"))?,
        );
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
            light,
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
        self.failure.lock_or_recover().clone()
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
            let clock = self.clock.lock_or_recover();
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
        let mut clock = self.clock.lock_or_recover();
        if paused {
            clock.paused = Some(Instant::now());
        } else if let Some(since) = clock.paused.take() {
            clock.stopped_for += since.elapsed();
        }
    }
    pub fn take_frame(&self) -> Option<Arc<RenderImage>> {
        let mut frame = self.frame.lock_or_recover();
        self.notification.store(false, Ordering::Release);
        frame.take()
    }

    pub fn stop(&self) {
        if self.stopped.swap(true, Ordering::AcqRel) {
            return;
        }
        self.audio.stopped.store(true, Ordering::Release);
        self.frame.lock_or_recover().take();
    }

    fn start_audio(self: &Arc<Self>, events: async_channel::Sender<Event>) -> Result<()> {
        let decoder = self.decoder.clone();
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
                            && (stream.paused.load(Ordering::Acquire) || stream.status().1 >= 48000)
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
                    *failure.lock_or_recover() = Some(t("gpui.ui.cannot_play_this_file").into());
                    let _ = failures.try_send(Event::PlayerFailed {
                        id,
                        message: t("gpui.ui.cannot_play_this_file").to_string(),
                    });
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
                if let Err(error) = output(stream, || !stopped.load(Ordering::Acquire), None, None)
                {
                    *failure.lock_or_recover() = Some(error.to_string());
                    let _ = events.try_send(Event::PlayerFailed {
                        id,
                        message: error.to_string(),
                    });
                }
            })?;
        Ok(())
    }

    fn start_video(self: &Arc<Self>, events: async_channel::Sender<Event>) -> Result<()> {
        let decoder = self.decoder.clone();
        let options = crate::video_loader::abi::Options {
            offset_ms: self.offset_ms,
            max_width: match (self.background, self.blur) {
                // Un fond flou n'a aucun détail : la moitié de la taille et du
                // rayon donnent la même image pour quatre fois moins de calcul.
                (true, true) => light::MAX_WIDTH / 2,
                (true, false) => light::MAX_WIDTH,
                _ => 1280,
            },
            max_height: match (self.background, self.blur) {
                (true, true) => light::MAX_HEIGHT / 2,
                (true, false) => light::MAX_HEIGHT,
                _ => 720,
            },
            fps: if self.background { light::FPS } else { 30 },
            blur: if self.blur { 6 } else { 0 },
            looping: u32::from(self.background),
        };
        let original = self.path.clone();
        let light = self.background.then(|| self.light.clone()).flatten();
        let light_ready = Arc::new(AtomicBool::new(
            light.as_ref().is_some_and(|path| path.is_file()),
        ));
        if let Some(target) = light
            .clone()
            .filter(|_| !light_ready.load(Ordering::Acquire))
        {
            let (decoder, source) = (decoder.clone(), original.clone());
            let (info, stopped) = (self.info.clone(), self.stopped.clone());
            let ready = light_ready.clone();
            std::thread::Builder::new()
                .name("sion-fond-leger".into())
                .spawn(move || {
                    if light::prepare(&decoder, &source, &target, &info, &stopped).is_some() {
                        ready.store(true, Ordering::Release);
                    }
                })?;
        }
        let loop_ms = self.info.duration_ms;
        let stopped = self.stopped.clone();
        let weak = Arc::downgrade(self);
        let done = self.video_done.clone();
        let id = self.id;
        let failure = self.failure.clone();
        std::thread::Builder::new()
            .name("sion-video-native".into())
            .spawn(move || {
                let mut first = true;
                // Le fichier lu, et l'heure du lecteur à laquelle il commence.
                let mut path = original.clone();
                let mut base_ms = 0;
                if let Some(light) = light
                    .as_ref()
                    .filter(|_| light_ready.load(Ordering::Acquire))
                {
                    path = light.clone();
                }
                let result = loop {
                    let on_original = path == original;
                    let mut last_ms = base_ms;
                    let mut switch_after = None;
                    let mut switched = false;
                    let result = decoder.video(&path, options, &stopped, |mut frame| {
                        let Some(player) = weak.upgrade() else {
                            return false;
                        };
                        frame.timestamp_ms += base_ms;
                        last_ms = frame.timestamp_ms;
                        if on_original && loop_ms > 0 && light_ready.load(Ordering::Acquire) {
                            // Fin de la boucle en cours : la copie reprend à sa
                            // première image, à cet instant précis.
                            let end = *switch_after
                                .get_or_insert((frame.timestamp_ms / loop_ms + 1) * loop_ms);
                            if frame.timestamp_ms >= end {
                                switched = true;
                                return false;
                            }
                        }
                        // Sleep until the frame is due instead of polling every 5 ms:
                        // a 20 fps background then wakes ~20 times a second, not 200.
                        while !stopped.load(Ordering::Acquire) && !(first && player.paused()) {
                            let wait_ms = if player.paused() {
                                // Un fond en pause (fenêtre cachée, écran
                                // verrouillé) peut l'être des heures : 4 réveils
                                // par seconde au lieu de 50, sa reprise n'a pas
                                // à être instantanée.
                                if player.background { 250 } else { 20 }
                            } else {
                                let position = player.raw_position_ms();
                                if position >= frame.timestamp_ms {
                                    break;
                                }
                                // Un fond n'a qu'à être à l'heure ; un lecteur doit
                                // aussi réagir vite à la pause et aux sauts.
                                let step = if player.background { 100 } else { 20 };
                                (frame.timestamp_ms - position).min(step)
                            };
                            std::thread::sleep(Duration::from_millis(wait_ms));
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
                        *player.frame.lock_or_recover() =
                            Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])));
                        first = false;
                        if !player.notification.swap(true, Ordering::AcqRel)
                            && events.try_send(Event::PlayerTick(player.id)).is_err()
                        {
                            player.notification.store(false, Ordering::Release);
                        }
                        true
                    });
                    if let (true, Some(light)) = (switched, &light) {
                        path = light.clone();
                    } else if let (Err(error), false) = (&result, on_original) {
                        // Copie abîmée ou effacée : l'original prend la suite.
                        log::warn!("[Sion][fond] copie allégée illisible : {error:#}");
                        let _ = std::fs::remove_file(&path);
                        light_ready.store(false, Ordering::Release);
                        path = original.clone();
                    } else {
                        break result;
                    }
                    base_ms = last_ms;
                };
                done.store(true, Ordering::Release);
                if let Err(error) = result {
                    log::warn!("Décodage vidéo intégré : {error:#}");
                    *failure.lock_or_recover() = Some(t("gpui.ui.cannot_play_this_file").into());
                    let _ = events.try_send(Event::PlayerFailed {
                        id,
                        message: t("gpui.ui.cannot_play_this_file").to_string(),
                    });
                }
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
pub fn preview_frame(path: &Path, offset: u64, stopped: &AtomicBool) -> Result<Arc<RenderImage>> {
    let image = video_frame(path, offset, 224, 126, stopped)?;
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
}

/// Une image de la vidéo (octets BGRA), proportions gardées dans
/// `max_width`×`max_height`, jamais agrandie.
pub fn video_frame(
    path: &Path,
    offset: u64,
    max_width: u32,
    max_height: u32,
    stopped: &AtomicBool,
) -> Result<image::RgbaImage> {
    anyhow::ensure!(!stopped.load(Ordering::Acquire), "Cancelled preview");
    let decoder =
        crate::video_loader::available().context(t("gpui.ui.native_video_module_required"))?;
    let mut bytes = Vec::new();
    let (mut width, mut height) = (0, 0);
    decoder.video(
        path,
        crate::video_loader::abi::Options {
            offset_ms: offset,
            max_width,
            max_height,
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
    anyhow::ensure!(!stopped.load(Ordering::Acquire), "Cancelled preview");
    image::RgbaImage::from_raw(width, height, bytes).context("No preview image")
}

/// Type confié au lecteur de Sion : son, vidéo, et `application/ogg`, le
/// conteneur Ogg générique (`.ogx`) que des synthèses vocales produisent pour
/// une simple voix Opus. Le lecteur tranche ensuite entre son seul et vidéo.
pub fn playable_mime(mime: &str) -> bool {
    let essence = mime.split(';').next().unwrap_or_default().trim();
    let lower = essence.to_ascii_lowercase();
    lower.starts_with("audio/") || lower.starts_with("video/") || lower == "application/ogg"
}

/// Pièce jointe lisible d'après son type annoncé ou, à défaut, son nom : un
/// client qui envoie `potJoXiS.ogx` en `application/octet-stream` reste lisible.
pub fn playable_attachment(mime: &str, name: &str) -> bool {
    playable_mime(mime)
        || mime_guess::from_path(name)
            .first_raw()
            .is_some_and(playable_mime)
}

#[cfg(test)]
mod playable_tests {
    use super::{playable_attachment, playable_mime};

    #[test]
    fn le_conteneur_ogg_generique_est_lisible() {
        for mime in [
            "audio/ogg",
            "video/webm",
            "application/ogg",
            "Application/Ogg; codecs=opus",
        ] {
            assert!(playable_mime(mime), "{mime}");
        }
        for mime in [
            "application/pdf",
            "application/octet-stream",
            "image/png",
            "",
        ] {
            assert!(!playable_mime(mime), "{mime}");
        }
        assert!(playable_attachment(
            "application/octet-stream",
            "potJoXiS.ogx"
        ));
        assert!(playable_attachment("application/ogg", "voix"));
        assert!(!playable_attachment(
            "application/octet-stream",
            "notes.pdf"
        ));
    }
}

#[cfg(test)]
mod background_tests {
    use super::*;
    #[test]
    fn native_metadata_conversion_clamps_dimensions_and_keeps_audio_presence() {
        let info = MediaInfo::from_native(crate::video_loader::abi::Info {
            duration_ms: 1234,
            width: 20_000,
            height: 96,
            audio: 1,
        });
        assert_eq!(
            (info.duration_ms, info.width, info.height, info.audio),
            (1234, 16384, 96, true)
        );
        let silent = MediaInfo::from_native(crate::video_loader::abi::Info::default());
        assert_eq!(
            (
                silent.duration_ms,
                silent.width,
                silent.height,
                silent.audio
            ),
            (0, 0, 0, false)
        );
    }

    #[test]
    fn image_decode_keeps_small_originals_and_bounds_large_previews() {
        for (width, height, limit, expected) in [
            (450, 800, 4096, (450, 800)),
            (120, 60, 600, (120, 60)),
            (2000, 500, 600, (600, 150)),
        ] {
            let bitmap =
                image::RgbaImage::from_pixel(width, height, image::Rgba([180, 100, 50, 255]));
            let mut bytes = std::io::Cursor::new(Vec::new());
            bitmap
                .write_to(&mut bytes, image::ImageFormat::Png)
                .unwrap();
            let decoded = decode_image(bytes.into_inner(), limit).unwrap();
            let size = decoded.size(0);
            assert_eq!((u32::from(size.width), u32::from(size.height)), expected);
        }
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("artifacts/video-native")
            .join(name)
    }

    #[test]
    fn paused_seek_delivers_a_frame_with_initial_mute_and_stops_clock_ticks_at_eof() {
        let path = fixture("fixture-short-loop.mkv");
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
        assert_eq!(player.position_ms(), 292);
        while receiver.try_recv().is_ok() {}
        std::thread::sleep(Duration::from_millis(350));
        assert!(
            receiver.try_recv().is_err(),
            "No perpetual UI ticks after playback ended"
        );
        player.stop();
    }
    #[test]
    fn native_player_and_thumbnail_open_mp4_mkv_webm_and_av1() {
        for name in [
            "fixture-h264.mp4",
            "fixture-hevc.mkv",
            "fixture-vp9.webm",
            "fixture-av1.mkv",
        ] {
            let path = fixture(name);
            let (events, _receiver) = async_channel::bounded(8);
            let player = Player::open_with_state(path.clone(), 0, 0., true, events)
                .unwrap_or_else(|error| panic!("{name}: {error:#}"));
            assert!(player.native_decoding(), "{name}: lecteur natif attendu");
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut frame = false;
            while Instant::now() < deadline {
                if player.take_frame().is_some() {
                    frame = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(frame, "{name}: première image absente");
            player.stop();
            let image = preview_frame(&path, 0, &AtomicBool::new(false))
                .unwrap_or_else(|error| panic!("{name}: vignette {error:#}"));
            assert!(
                u32::from(image.size(0).width) > 0 && u32::from(image.size(0).height) > 0,
                "{name}: vignette vide"
            );
        }
    }

    /// La copie allégée prend le relais à la fin d'une boucle, sans trou ni
    /// retour en arrière, et sert dès la première image au lancement suivant.
    #[cfg(target_os = "linux")]
    #[test]
    fn le_fond_passe_a_sa_copie_allegee_sans_trou() {
        let cache = tempfile::tempdir().unwrap();
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../build-scripts/fixtures/media/silent-256x128-4s.mkv");
        let copy = light::path(cache.path(), &source).unwrap();
        let reading = |file: &Path| {
            std::fs::read_dir("/proc/self/fd")
                .unwrap()
                .flatten()
                .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|target| target == file))
        };
        let (events, _receiver) = async_channel::bounded(16);
        let player =
            Player::open_background(source.clone(), events.clone(), false, Some(cache.path()))
                .unwrap();
        let started = Instant::now();
        let (mut last, mut longest) = (None::<Instant>, Duration::ZERO);
        let mut switched_at = None;
        while started.elapsed() < Duration::from_secs(9) {
            if player.take_frame().is_some() {
                if let Some(last) = last.replace(Instant::now()) {
                    longest = longest.max(last.elapsed());
                }
            }
            if switched_at.is_none() && copy.is_file() && reading(&copy) {
                switched_at = Some(started.elapsed());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let switched_at = switched_at.expect("la copie n'est jamais lue");
        assert!(
            switched_at > Duration::from_millis(3500),
            "relais avant la fin de la boucle : {switched_at:?}"
        );
        assert!(longest < Duration::from_millis(400), "trou de {longest:?}");
        assert!(player.error().is_none());
        player.stop();

        let player =
            Player::open_background(source.clone(), events.clone(), false, Some(cache.path()))
                .unwrap();
        std::thread::sleep(Duration::from_millis(500));
        assert!(player.take_frame().is_some() && reading(&copy));
        player.stop();

        // Copie abîmée : l'original reprend et la copie est retirée.
        std::fs::write(&copy, b"abime").unwrap();
        let player = Player::open_background(source, events, false, Some(cache.path())).unwrap();
        std::thread::sleep(Duration::from_millis(700));
        assert!(player.take_frame().is_some() && !copy.exists());
        assert!(player.error().is_none());
        player.stop();
    }

    #[test]
    fn animated_background_loops_silently_pauses_and_releases_its_decoder() {
        assert!(
            crate::video_loader::available().is_some(),
            "le module vidéo natif doit être construit pour ce test"
        );
        let path = fixture("fixture-short-loop.mkv");
        let (events, _receiver) = async_channel::bounded(16);
        let player = Player::open_background(path, events, true, None).unwrap();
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
            "la vidéo ne boucle pas après sa durée de 292 ms"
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
    }
}

/// Sonde media validée (dimensions, durée, présence d'audio) pour
/// `probe_video`, le shim que réclame le module partagé `meme_overlay`. Mêmes
/// bornes et mêmes messages que l'ancien chemin `ffprobe` du client Tauri.
pub(crate) fn info(path: &Path) -> Result<MediaInfo> {
    let decoder =
        crate::video_loader::available().context(t("gpui.ui.native_video_module_required"))?;
    let info = MediaInfo::from_native(
        decoder
            .info(path)
            .context(t("gpui.ui.cannot_play_this_file"))?,
    );
    anyhow::ensure!(
        info.audio || (info.width > 0 && info.height > 0),
        t("gpui.ui.no_audio_or_video_track_in_this_file")
    );
    Ok(info)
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

/// Durée annoncée à la lecture : celle du PCM admis, jamais celle du
/// conteneur. Les fixtures sont un Ogg/Opus stéréo synthétisé par le module
/// natif (`sion_audio_encode_v1`, aucun programme ffmpeg) dont on réécrit les
/// positions de granule : un muxeur interrompu n'en déclare aucune, une page
/// finale menteuse en annonce une fausse.
#[cfg(test)]
mod sound_clip_tests {
    use super::*;

    fn wav(path: &Path, seconds: f64) {
        let rate = 44_100u32;
        let frames = (seconds * f64::from(rate)) as u32;
        let data = frames as usize * 2 * 2;
        let mut bytes = Vec::with_capacity(44 + data);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data as u32).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * 4).to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(data as u32).to_le_bytes());
        for index in 0..frames {
            let time = f64::from(index) / f64::from(rate);
            for amplitude in [0.5f64, 0.25] {
                let value =
                    (amplitude * (2. * std::f64::consts::PI * 440. * time).sin() * 32767.) as i16;
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        std::fs::write(path, bytes).unwrap();
    }

    struct Clip {
        _directory: tempfile::TempDir,
        path: PathBuf,
    }

    /// Ogg/Opus stéréo 48 kHz de `seconds`, par le module natif.
    fn clip(seconds: f64) -> Clip {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("tone.wav");
        let target = directory.path().join("tone.ogg");
        wav(&source, seconds);
        let module = crate::video_loader::available()
            .expect("le module vidéo natif doit être construit pour ce test");
        module
            .encode_audio(&source, &target, "opus", 64, 0, 0, &AtomicBool::new(false))
            .unwrap();
        Clip {
            _directory: directory,
            path: target,
        }
    }

    fn ogg_pages(bytes: &[u8]) -> Vec<(usize, usize)> {
        let mut pages = Vec::new();
        let mut offset = 0;
        while offset + 27 <= bytes.len() {
            if &bytes[offset..offset + 4] != b"OggS" {
                offset += 1;
                continue;
            }
            let segments = bytes[offset + 26] as usize;
            if offset + 27 + segments > bytes.len() {
                break;
            }
            let body: usize = bytes[offset + 27..offset + 27 + segments]
                .iter()
                .map(|count| *count as usize)
                .sum();
            let size = 27 + segments + body;
            if offset + size > bytes.len() {
                break;
            }
            pages.push((offset, size));
            offset += size;
        }
        pages
    }

    fn ogg_crc(bytes: &[u8]) -> u32 {
        let mut crc = 0u32;
        for byte in bytes {
            crc ^= u32::from(*byte) << 24;
            for _ in 0..8 {
                crc = if crc & 0x8000_0000 != 0 {
                    (crc << 1) ^ 0x04c1_1db7
                } else {
                    crc << 1
                };
            }
        }
        crc
    }

    /// Réécrit la position de granule d'une page et son CRC.
    fn set_granule(bytes: &mut [u8], start: usize, size: usize, granule: u64) {
        bytes[start + 6..start + 14].copy_from_slice(&granule.to_le_bytes());
        bytes[start + 22..start + 26].fill(0);
        let crc = ogg_crc(&bytes[start..start + size]);
        bytes[start + 22..start + 26].copy_from_slice(&crc.to_le_bytes());
    }

    /// Durée déclarée par le conteneur, puis durée rendue par `play_clip` sur
    /// le même fichier après réécriture. Gain 0 : le test ne doit produire
    /// aucun son, et la durée ne dépend pas du périphérique de sortie.
    fn container_and_played(seconds: f64, patch: impl Fn(&mut Vec<u8>)) -> (u64, Option<u64>) {
        let Clip { _directory, path } = clip(seconds);
        let mut bytes = std::fs::read(&path).unwrap();
        patch(&mut bytes);
        std::fs::write(&path, &bytes).unwrap();
        let module = crate::video_loader::available().unwrap();
        let container = module.info(&path).unwrap().duration_ms;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (events, _receiver) = async_channel::bounded(8);
        let played = runtime
            .block_on(play_clip(path.clone(), 0., events))
            .unwrap();
        assert!(!path.exists(), "le clip temporaire doit être consommé");
        (container, played)
    }

    /// Une voix de synthèse livrée en `.ogx` (Ogg générique) part au lecteur
    /// de Sion, pas à l'application du système, et le décodeur la lit.
    #[test]
    fn une_voix_ogx_va_au_lecteur_et_se_decode() {
        let Clip { _directory, path } = clip(1.);
        let ogx = path.with_file_name("potJoXiS.ogx");
        std::fs::rename(&path, &ogx).unwrap();
        let mime = mime_guess::from_path(&ogx).first_or_octet_stream();
        assert_eq!(mime.essence_str(), "application/ogg");
        assert!(super::playable_mime(mime.essence_str()));
        let info = crate::video_loader::available()
            .unwrap()
            .info(&ogx)
            .unwrap();
        assert!(info.audio != 0, "le son doit être trouvé");
        assert!(
            (900..=1100).contains(&info.duration_ms),
            "{}",
            info.duration_ms
        );
    }

    #[test]
    fn clip_duration_rounds_interleaved_stereo_frames() {
        assert_eq!(clip_duration_ms(0), 0);
        assert_eq!(clip_duration_ms(2), 0);
        assert_eq!(clip_duration_ms(96_000), 1_000);
        assert_eq!(clip_duration_ms(95_999), 1_000);
        assert_eq!(clip_duration_ms(67_200), 700);
        assert_eq!(clip_duration_ms(67_201), 700);
        assert_eq!(clip_duration_ms(1_920_000), 20_000);
    }

    #[test]
    fn a_container_without_duration_still_announces_the_played_length() {
        let (container, played) = container_and_played(4., |bytes| {
            for (start, size) in ogg_pages(bytes) {
                set_granule(bytes, start, size, 0);
            }
        });
        assert_eq!(
            container, 0,
            "la fixture doit ne déclarer aucune durée (sinon le test ne prouve rien)"
        );
        let played = played.expect("un clip sous la limite est mis en lecture");
        assert!(
            played.abs_diff(4_000) <= 150,
            "durée du PCM admis : {played} ms pour 4 000 ms décodées"
        );
    }

    #[test]
    fn a_lying_container_duration_cannot_shorten_the_announced_length() {
        let (container, played) = container_and_played(4., |bytes| {
            let (start, size) = *ogg_pages(bytes).last().unwrap();
            set_granule(bytes, start, size, 48_000);
        });
        assert!(
            container.abs_diff(1_000) <= 60,
            "la fixture doit annoncer 1 s au conteneur : {container} ms"
        );
        let played = played.expect("un clip sous la limite est mis en lecture");
        assert!(
            played.abs_diff(4_000) <= 150,
            "la durée annoncée suit le PCM ({played} ms), pas le conteneur"
        );
    }

    #[test]
    fn a_short_clip_announces_its_own_length() {
        let (container, played) = container_and_played(0.8, |_| {});
        assert!(container.abs_diff(800) <= 100, "conteneur : {container} ms");
        let played = played.expect("un clip sous la limite est mis en lecture");
        assert!(
            played.abs_diff(800) <= 150,
            "durée courte annoncée : {played} ms"
        );
    }

    #[test]
    fn a_file_without_audio_track_is_refused() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/sion-video/tests/fixtures/fixture-video-h264.mp4");
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("video-only.mp4");
        std::fs::copy(&source, &path).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (events, _receiver) = async_channel::bounded(8);
        let error = runtime
            .block_on(play_clip(path.clone(), 0., events))
            .expect_err("aucune piste audio : rien ne doit être annoncé");
        // La chaîne complète : le contexte localisé seul masquerait la cause.
        let chain = format!("{error:#}");
        assert!(
            chain.contains("Audio stream missing"),
            "message inattendu : {chain}"
        );
        assert!(!path.exists(), "le fichier refusé est supprimé");
    }
}
