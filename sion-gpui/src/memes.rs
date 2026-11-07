//! GPUI adapter for the same native meme windows used by Tauri.
use crate::{backend::Event, meme_overlay::Requete};
use anyhow::Result;
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
};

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
            let interrupted = Arc::new(interrupted);
            let audio_interrupted = interrupted.clone();
            let result = request.lire(
                "ffmpeg",
                &file.0.to_string_lossy(),
                sender.as_deref(),
                font(),
                || interrupted(),
                move |samples| {
                    if let Err(error) = crate::media::play_short_audio(samples, gain, move || {
                        !token.annule() && !audio_interrupted()
                    }) {
                        log::warn!("Son du mème : {error:#}");
                    }
                },
            );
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
    let cancellation = std::env::args().find_map(|arg| {
        arg.strip_prefix("--cancel-meme-after=")
            .and_then(|value| value.parse::<u64>().ok())
    });
    if let Some(ms) = cancellation {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            crate::meme_overlay::arreter();
        });
    }
    let started = std::time::Instant::now();
    let mut samples = 0;
    let result = Requete::prendre().expect("place du mème").lire(
        "ffmpeg",
        &path,
        Some("Aperçu local GPUI"),
        font(),
        || false,
        |audio| {
            samples = audio.len();
        },
    );
    println!(
        "{}",
        serde_json::json!({
            "elapsed_ms": started.elapsed().as_millis(), "audio_samples": samples,
            "ok": result.is_ok(), "error": result.err(),
        })
    );
    true
}
