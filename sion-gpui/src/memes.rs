//! GPUI adapter for the same native meme windows used by Tauri.
use crate::{backend::Event, meme_overlay::Requete};
use anyhow::Result;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

struct StopDecoder(Arc<AtomicBool>);
impl Drop for StopDecoder {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn integrated_source(
    path: &std::path::Path,
    token: crate::meme_overlay::Jeton,
    interrupted: Arc<dyn Fn() -> bool + Send + Sync>,
) -> Result<Option<crate::meme_overlay::SourceDecodee>> {
    use crate::meme_overlay::{ImageDecodee, SourceDecodee};
    use std::{sync::mpsc, time::Duration};
    let Some(decoder) = crate::video_loader::available() else {
        return Ok(None);
    };
    if !decoder.supports_vfr() {
        return Ok(None);
    }
    let info = decoder.info(path)?;
    anyhow::ensure!(
        info.width > 0 && info.height > 0,
        "Ce mème ne contient pas de vidéo"
    );
    let stopped = Arc::new(AtomicBool::new(false));
    let mut audio = Vec::new();
    let max_samples = (crate::meme_overlay::DUREE_MAX_S * 48000.) as usize;
    if info.audio != 0 {
        decoder.audio(path, 0, &stopped, |samples, _| {
            if token.annule() || interrupted() {
                return false;
            }
            // Same stereo -> mono matrix as FFmpeg's default mono layout.
            for pair in samples.chunks_exact(2) {
                if audio.len() >= max_samples {
                    return false;
                }
                audio.push(
                    ((f32::from(pair[0]) + f32::from(pair[1])) * std::f32::consts::FRAC_1_SQRT_2)
                        .round()
                        .clamp(i16::MIN as f32, i16::MAX as f32) as i16,
                );
            }
            true
        })?;
    }
    let (sender, receiver) = mpsc::sync_channel(1);
    let worker_stopped = stopped.clone();
    let source_path = path.to_owned();
    std::thread::Builder::new()
        .name("sion-meme-native-decode".into())
        .spawn(move || {
            let result = decoder.video(
                &source_path,
                crate::video_loader::abi::Options {
                    offset_ms: 0,
                    max_width: 420,
                    max_height: 320,
                    fps: 0,
                    blur: 0,
                    looping: 0,
                },
                &worker_stopped,
                |frame| {
                    if token.annule()
                        || interrupted()
                        || frame.timestamp_ms >= (crate::meme_overlay::DUREE_MAX_S * 1000.) as u64
                    {
                        return false;
                    }
                    let mut rgba =
                        Vec::with_capacity(frame.width as usize * frame.height as usize * 4);
                    for row in frame.bytes.chunks(frame.stride).take(frame.height as usize) {
                        for pixel in row[..frame.width as usize * 4].chunks_exact(4) {
                            let a = u16::from(pixel[3]);
                            rgba.extend_from_slice(&[
                                ((u16::from(pixel[2]) * a + 127) / 255) as u8,
                                ((u16::from(pixel[1]) * a + 127) / 255) as u8,
                                ((u16::from(pixel[0]) * a + 127) / 255) as u8,
                                pixel[3],
                            ]);
                        }
                    }
                    let Some(size) = tiny_skia::IntSize::from_wh(frame.width, frame.height) else {
                        return false;
                    };
                    let Some(image) = tiny_skia::Pixmap::from_vec(rgba, size) else {
                        return false;
                    };
                    sender
                        .send(Ok(ImageDecodee {
                            image,
                            temps: crate::video_timing::ImageTemps {
                                position: Duration::from_millis(frame.timestamp_ms),
                                duree: Duration::from_secs_f64(1. / 30.),
                            },
                        }))
                        .is_ok()
                },
            );
            if let Err(error) = result {
                let _ = sender.send(Err(format!("Décodage du mème : {error:#}")));
            }
        })?;
    let guard = StopDecoder(stopped);
    Ok(Some(SourceDecodee {
        largeur: info.width,
        hauteur: info.height,
        duree: info.duration_ms as f64 / 1000.,
        son: audio,
        suivante: Box::new(move |retire| {
            let _guard = &guard;
            loop {
                if retire() {
                    return Ok(None);
                }
                match receiver.recv_timeout(Duration::from_millis(10)) {
                    Ok(value) => return value.map(Some),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(None),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        }),
    }))
}

fn font() -> Option<&'static ab_glyph::FontRef<'static>> {
    static FONT: OnceLock<Option<ab_glyph::FontRef<'static>>> = OnceLock::new();
    FONT.get_or_init(|| {
        ab_glyph::FontRef::try_from_slice(include_bytes!("../assets/fonts/roboto-medium.ttf")).ok()
    })
    .as_ref()
}

struct CachedFile(PathBuf);
impl Drop for CachedFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub fn play(
    request: Requete,
    path: PathBuf,
    sender: Option<String>,
    gain: f32,
    interrupted: impl Fn() -> bool + Send + Sync + 'static,
    events: async_channel::Sender<Event>,
) -> Result<()> {
    let file = CachedFile(path);
    std::thread::Builder::new()
        .name("sion-meme".into())
        .spawn(move || {
            let token = request.jeton();
            let interrupted: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(interrupted);
            let audio_interrupted = interrupted.clone();
            let source =
                integrated_source(&file.0, token, interrupted.clone()).unwrap_or_else(|error| {
                    log::warn!("Lecture intégrée du mème indisponible, repli externe : {error:#}");
                    None
                });
            let play_audio = move |samples| {
                if let Err(error) = crate::media::play_short_audio(samples, gain, move || {
                    !token.annule() && !audio_interrupted()
                }) {
                    log::warn!("Son du mème : {error:#}");
                }
            };
            let result = if let Some(source) = source {
                request.lire_decodee(
                    source,
                    sender.as_deref(),
                    font(),
                    || interrupted(),
                    play_audio,
                )
            } else {
                request.lire(
                    "ffmpeg",
                    &file.0.to_string_lossy(),
                    sender.as_deref(),
                    font(),
                    || interrupted(),
                    play_audio,
                )
            };
            if let Err(error) = result {
                let _ = events.try_send(Event::Failed {
                    id: None,
                    message: format!("Overlay du mème : {error}"),
                });
            }
            drop(file);
        })?;
    Ok(())
}

/// Local, silent GUI smoke test; no profile, account, call or network.
#[cfg(debug_assertions)]
pub fn check_preview() -> bool {
    let Some(path) = std::env::args()
        .find_map(|arg| arg.strip_prefix("--check-meme-overlay=").map(str::to_owned))
    else {
        return false;
    };
    let _ = env_logger::try_init();
    let cancellation = std::env::args().find_map(|arg| {
        arg.strip_prefix("--cancel-meme-after=")
            .and_then(|value| value.parse::<u64>().ok())
    });
    let request = Requete::prendre().expect("place du mème");
    if let Some(ms) = cancellation {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            crate::meme_overlay::arreter();
        });
    }
    let started = std::time::Instant::now();
    let mut samples = 0;
    let source = integrated_source(
        std::path::Path::new(&path),
        request.jeton(),
        Arc::new(|| false),
    );
    let (source, native_error) = match source {
        Ok(source) => (source, None),
        Err(error) => (None, Some(error.to_string())),
    };
    let native = source.is_some();
    let callback = |audio: Vec<i16>| {
        samples = audio.len();
    };
    let result = if let Some(source) = source {
        request.lire_decodee(
            source,
            Some("Aperçu local GPUI"),
            font(),
            || false,
            callback,
        )
    } else {
        request.lire(
            "ffmpeg",
            &path,
            Some("Aperçu local GPUI"),
            font(),
            || false,
            callback,
        )
    };
    println!(
        "{}",
        serde_json::json!({
            "elapsed_ms": started.elapsed().as_millis(), "audio_samples": samples,
            "native":native,"native_error":native_error,
            "ok": result.is_ok(), "error": result.err(),
        })
    );
    true
}
