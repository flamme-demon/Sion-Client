use crate::i18n::t;
use crate::{
    backend::{Backend, Event},
    config,
};
use anyhow::Result;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

pub fn key(path: &str, blur: bool) -> String {
    format!("{}:{path}", if blur { "blur" } else { "veil" })
}
impl Backend {
    pub async fn theme_file(&self, data: Option<Value>) -> Result<()> {
        if let Some(data) = data {
            if let Some(file) = rfd::AsyncFileDialog::new()
                .set_file_name("sion-theme.json")
                .add_filter(t("gpui.ui.sion_theme"), &["json"])
                .save_file()
                .await
            {
                tokio::fs::write(file.path(), serde_json::to_vec_pretty(&data)?).await?;
            }
        } else if let Some(file) = rfd::AsyncFileDialog::new()
            .add_filter(t("gpui.ui.sion_theme"), &["json"])
            .pick_file()
            .await
        {
            anyhow::ensure!(
                tokio::fs::metadata(file.path()).await?.len() <= 1024 * 1024,
                t("gpui.ui.the_theme_is_too_large")
            );
            let value: Value = serde_json::from_slice(&tokio::fs::read(file.path()).await?)?;
            anyhow::ensure!(
                value["format"] == 1
                    && matches!(value["mode"].as_str(), Some("dark" | "light"))
                    && value["tokens"].is_object(),
                t("gpui.ui.unrecognized_sion_theme_format")
            );
            self.events.send(Event::ThemeImported(value)).await?;
        }
        Ok(())
    }
    pub async fn pick_panel_background(&self, scope: String) -> Result<()> {
        if let Some(file) = rfd::AsyncFileDialog::new()
            .set_title(t("gpui.ui.module_background"))
            .add_filter(
                t("gpui.ui.images_gifs_and_videos"),
                &[
                    "png", "jpg", "jpeg", "webp", "gif", "mp4", "webm", "mkv", "mov",
                ],
            )
            .pick_file()
            .await
        {
            anyhow::ensure!(
                tokio::fs::metadata(file.path()).await?.len() <= 100 * 1024 * 1024,
                t("gpui.ui.the_background_must_be_smaller_than_100_mib")
            );
            let ext = file
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("png")
                .to_ascii_lowercase();
            let path = self
                .directory
                .join("backgrounds")
                .join(format!("{}.{ext}", uuid::Uuid::new_v4()));
            let bytes = tokio::fs::read(file.path()).await?;
            config::private_write(&path, &bytes)?;
            self.events
                .send(Event::PanelBackgroundPicked {
                    scope,
                    path: path.to_string_lossy().into(),
                })
                .await?;
        }
        Ok(())
    }
    pub fn request_background(self: &Arc<Self>, path: PathBuf, blur: bool, key: String) {
        let backend = self.clone();
        self.runtime.spawn(async move {
            let Ok(_permit) = backend.image_fetches.acquire().await else {
                return;
            };
            let events = backend.events.clone();
            let light_folder = backend.directory.join("cache/backgrounds");
            let result = tokio::task::spawn_blocking(move || -> Result<_> {
                anyhow::ensure!(
                    std::fs::metadata(&path)?.len() <= 100 * 1024 * 1024,
                    t("gpui.ui.background_too_large")
                );
                let animated = match path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "gif" | "mp4" | "webm" | "mkv" | "mov" => true,
                    "webp" => image::codecs::webp::WebPDecoder::new(std::io::BufReader::new(
                        std::fs::File::open(&path)?,
                    ))
                    .map(|decoder| decoder.has_animation())
                    .unwrap_or(false),
                    _ => false,
                };
                if animated {
                    Ok((
                        None,
                        Some(crate::media::Player::open_background(
                            path,
                            events,
                            blur,
                            Some(&light_folder),
                        )?),
                    ))
                } else {
                    Ok((Some(decode(&path, blur)?), None))
                }
            })
            .await;
            let (image, player) = match result {
                Ok(Ok(value)) => value,
                Ok(Err(error)) => {
                    log::warn!("Fond animé indisponible : {error:#}");
                    (None, None)
                }
                Err(error) => {
                    log::warn!("Fond animé interrompu : {error:#}");
                    (None, None)
                }
            };
            let _ = backend
                .events
                .send(Event::BackgroundLoaded { key, image, player })
                .await;
        });
    }
}
fn decode(path: &Path, blur: bool) -> Result<Arc<gpui::RenderImage>> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    let (image, orientation) = crate::upright::decode(reader, limits)?;
    let mut image = image.thumbnail(1280, 1280);
    image.apply_orientation(orientation);
    let mut rgba = if blur { image.blur(12.) } else { image }.to_rgba8();
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(
        rgba,
    )])))
}
