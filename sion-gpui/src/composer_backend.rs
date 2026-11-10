use crate::{
    backend::{Backend, Event},
    composer::{self, DraftFile},
    i18n::{args, t},
};
use anyhow::Result;
use gpui::RenderImage;
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};
use tokio::io::AsyncReadExt;

pub struct PreparedFile {
    pub file: DraftFile,
    pub thumbnail: Option<Arc<RenderImage>>,
}

#[derive(Clone)]
pub struct DraftBatch {
    pub owner: String,
    pub request: u64,
    pub room: String,
    pub files: Vec<DraftFile>,
    pub text: String,
    pub reply: Option<String>,
    pub caption: bool,
    pub text_transaction: String,
}

impl Backend {
    pub(crate) async fn draft_limit(&self) -> u64 {
        tokio::time::timeout(Duration::from_secs(4), self.core.taille_max_envoi())
            .await
            .ok()
            .and_then(Result::ok)
            .filter(|size| *size > 0)
            .unwrap_or(composer::FALLBACK_LIMIT)
            .min(composer::MEMORY_LIMIT)
    }

    pub(crate) async fn prepare_draft_file(
        &self,
        mut file: DraftFile,
        clipboard: Option<gpui::Image>,
    ) -> Result<PreparedFile> {
        let directory = self.directory.clone();
        // Release clipboard bytes before waiting for a network limit or a
        // decoder slot. The queue itself retains only the private staged path.
        if let Some(image) = clipboard {
            anyhow::ensure!(
                image.bytes.len() <= 64 * 1024 * 1024,
                "{}",
                too_large(64 * 1024 * 1024)
            );
            anyhow::ensure!(
                uuid::Uuid::parse_str(&file.id).is_ok(),
                "Invalid draft identifier"
            );
            let extension = clipboard_extension(image.format);
            file.path = directory
                .join("drafts")
                .join(format!("{}.{}", file.id, extension));
            file.owned = true;
            file.name = format!("{}.{}", t("gpui.clipboardImage"), extension);
            file.mime = image.format.mime_type().into();
            checked_draft_directory(&directory)?;
            let path = file.path.clone();
            tokio::task::spawn_blocking(move || crate::config::private_write(&path, &image.bytes))
                .await??;
        }
        let _permit = self.draft_reads.acquire().await?;
        let limit = self.draft_limit().await;
        tokio::task::spawn_blocking(move || {
            let metadata = std::fs::metadata(&file.path)?;
            anyhow::ensure!(metadata.is_file(), "{}", t("gpui.attachmentRegularFile"));
            anyhow::ensure!(metadata.len() <= limit, "{}", too_large(limit));
            file.size = metadata.len();
            file.modified_ns = composer::modified(&metadata);
            file.width = None;
            file.height = None;
            file.duration_ms = None;
            let mut thumbnail = None;
            if file.mime.starts_with("image/") {
                if let Ok((width, height)) = image::ImageReader::open(&file.path)?
                    .with_guessed_format()?
                    .into_dimensions()
                {
                    file.width = Some(width);
                    file.height = Some(height);
                }
                if file.size <= 20 * 1024 * 1024 {
                    thumbnail = std::fs::read(&file.path)
                        .ok()
                        .and_then(|bytes| crate::media::decode_image(bytes, 192).ok());
                }
            } else if file.mime.starts_with("video/") || file.mime.starts_with("audio/") {
                let decoder = crate::video_loader::available();
                let info = if let Some(decoder) = &decoder {
                    decoder
                        .info(&file.path)
                        .ok()
                        .map(|i| crate::media::MediaInfo {
                            width: i.width,
                            height: i.height,
                            duration_ms: i.duration_ms,
                            audio: i.audio != 0,
                        })
                } else {
                    probe(&file.path, &file.id).ok()
                };
                if let Some(info) = info {
                    file.width = (info.width > 0).then_some(info.width);
                    file.height = (info.height > 0).then_some(info.height);
                    file.duration_ms = (info.duration_ms > 0).then_some(info.duration_ms);
                    if decoder.is_some() && file.mime.starts_with("video/") {
                        thumbnail = crate::media::preview_frame(
                            &file.path,
                            &info,
                            0,
                            &AtomicBool::new(false),
                        )
                        .ok();
                        if let Some(image) = &thumbnail {
                            let width = u32::from(image.size(0).width);
                            let height = u32::from(image.size(0).height);
                            let mut pixels = image.as_bytes(0).unwrap_or_default().to_vec();
                            for p in pixels.chunks_exact_mut(4) {
                                p.swap(0, 2);
                            }
                            if let Some(bitmap) = image::RgbaImage::from_raw(width, height, pixels)
                            {
                                let mut jpeg = Vec::new();
                                if image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 75)
                                    .encode_image(
                                        &image::DynamicImage::ImageRgba8(bitmap).into_rgb8(),
                                    )
                                    .is_ok()
                                {
                                    let path = directory
                                        .join("drafts")
                                        .join(format!("{}-preview.jpg", file.id));
                                    if crate::config::private_write(&path, &jpeg).is_ok() {
                                        file.thumbnail = Some(path);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Ok(PreparedFile { file, thumbnail })
        })
        .await?
    }

    /// Local paths are opened once and read one at a time, with another size
    /// check on the open descriptor. A file changed since preview is retained.
    pub(crate) async fn send_draft(&self, batch: &DraftBatch) -> Result<()> {
        let _permit = self.draft_sends.acquire().await?;
        let limit = self.draft_limit().await;
        for (index, file) in batch.files.iter().enumerate() {
            let mut opened = tokio::fs::File::open(&file.path).await?;
            let metadata = opened.metadata().await?;
            anyhow::ensure!(file.unchanged(&metadata), "{}", t("gpui.attachmentChanged"));
            anyhow::ensure!(metadata.len() <= limit, "{}", too_large(limit));
            let mut bytes = Vec::with_capacity(metadata.len() as usize);
            (&mut opened)
                .take(limit + 1)
                .read_to_end(&mut bytes)
                .await?;
            anyhow::ensure!(
                file.unchanged(&opened.metadata().await?),
                "{}",
                t("gpui.attachmentChanged")
            );
            anyhow::ensure!(
                bytes.len() as u64 == file.size && bytes.len() as u64 <= limit,
                "{}",
                t("gpui.attachmentChanged")
            );
            let caption = batch.caption && index == 0;
            let mut infos = sion_matrix::InfosMedia {
                largeur: file.width,
                hauteur: file.height,
                duree_ms: file.duration_ms,
                legende: caption.then(|| batch.text.clone()),
                miniature: None,
            };
            if let Some(path) = file
                .thumbnail
                .as_ref()
                .filter(|p| managed(&self.directory, p, &file.id))
            {
                if let Ok(bytes) = tokio::fs::read(path).await {
                    if bytes.len() <= 1024 * 1024 {
                        if let Ok((w, h)) = image::ImageReader::new(std::io::Cursor::new(&bytes))
                            .with_guessed_format()
                            .and_then(|r| r.into_dimensions().map_err(std::io::Error::other))
                        {
                            infos.miniature = Some(sion_matrix::MiniatureMedia {
                                octets: bytes,
                                largeur: w,
                                hauteur: h,
                            });
                        }
                    }
                }
            }
            anyhow::ensure!(
                matches!(self.core.etat_actuel(),sion_matrix::EtatConnexion::Connecte{utilisateur,..} if utilisateur == batch.owner),
                "{}",
                t("gpui.attachmentSessionChanged")
            );
            let transaction = file.transaction_with_caption(infos.legende.as_deref());
            self.core
                .envoyer_fichier_transaction(
                    &batch.room,
                    bytes,
                    &file.name,
                    &file.mime,
                    infos,
                    Some(&transaction),
                )
                .await?;
            self.events
                .send(Event::AttachmentSent {
                    request: batch.request,
                    room: batch.room.clone(),
                    id: file.id.clone(),
                    caption,
                })
                .await?;
        }
        if !batch.caption && !batch.text.trim().is_empty() {
            anyhow::ensure!(
                matches!(self.core.etat_actuel(),sion_matrix::EtatConnexion::Connecte{utilisateur,..} if utilisateur == batch.owner),
                "{}",
                t("gpui.attachmentSessionChanged")
            );
            if let Some(target) = &batch.reply {
                self.core
                    .repondre_transaction(
                        &batch.room,
                        target,
                        &batch.text,
                        Some(&batch.text_transaction),
                    )
                    .await?;
            } else {
                self.core
                    .envoyer_texte_transaction(
                        &batch.room,
                        &batch.text,
                        Some(&batch.text_transaction),
                    )
                    .await?;
            }
        }
        Ok(())
    }

    pub(crate) async fn discard_draft_file(&self, file: &DraftFile) {
        for path in file
            .thumbnail
            .iter()
            .chain(file.owned.then_some(&file.path))
        {
            if managed(&self.directory, path, &file.id) {
                let _ = tokio::fs::remove_file(path).await;
            }
        }
    }
}

fn too_large(limit: u64) -> String {
    args(
        "gpui.attachmentLimit",
        &[("size", format!("{:.0}", limit as f64 / 1048576.))],
    )
}

pub(crate) fn clipboard_extension(format: gpui::ImageFormat) -> &'static str {
    match format {
        gpui::ImageFormat::Png => "png",
        gpui::ImageFormat::Jpeg => "jpg",
        gpui::ImageFormat::Webp => "webp",
        gpui::ImageFormat::Gif => "gif",
        gpui::ImageFormat::Svg => "svg",
        gpui::ImageFormat::Bmp => "bmp",
        gpui::ImageFormat::Tiff => "tiff",
    }
}

fn managed(directory: &Path, path: &Path, id: &str) -> bool {
    std::fs::symlink_metadata(directory.join("drafts")).is_ok_and(|m| m.file_type().is_dir())
        && uuid::Uuid::parse_str(id).is_ok()
        && path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|name| {
                name.starts_with(&format!("{id}.")) || name == format!("{id}-preview.jpg")
            })
        && path
            .parent()
            .and_then(|p| p.canonicalize().ok())
            .zip(directory.join("drafts").canonicalize().ok())
            .is_some_and(|(parent, root)| parent == root)
        && !std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

pub(crate) fn checked_draft_directory(directory: &Path) -> Result<()> {
    let path = directory.join("drafts");
    if let Ok(metadata) = std::fs::symlink_metadata(path) {
        anyhow::ensure!(
            metadata.file_type().is_dir(),
            "Draft storage is not a directory"
        );
    }
    Ok(())
}

fn probe(path: &Path, id: &str) -> Result<crate::media::MediaInfo> {
    let job = sion_inference::MediaJob::reserve(format!("gpui-draft-{id}"))
        .map_err(anyhow::Error::msg)?;
    let output = job
        .run(
            crate::hidden_command("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-show_format",
                    "-show_streams",
                    "-of",
                    "json",
                ])
                .arg(path),
            Duration::from_secs(15),
            1024 * 1024,
        )
        .map_err(anyhow::Error::msg)?;
    anyhow::ensure!(output.status.success(), "Invalid media");
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let video = value["streams"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["codec_type"] == "video"));
    let seconds = value["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.);
    Ok(crate::media::MediaInfo {
        width: video
            .and_then(|v| v["width"].as_u64())
            .unwrap_or(0)
            .min(16384) as u32,
        height: video
            .and_then(|v| v["height"].as_u64())
            .unwrap_or(0)
            .min(16384) as u32,
        duration_ms: if seconds.is_finite() && seconds > 0. {
            (seconds * 1000.) as u64
        } else {
            0
        },
        audio: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preparation_is_read_only_for_originals_stages_clipboard_and_rejects_changed_or_oversized_files()
     {
        use crate::config::Preferences;
        let directory = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let preferences = Preferences {
            global_shortcuts: false,
            ..Default::default()
        };
        let (backend, _) = Backend::with_vault(
            directory.path().into(),
            &preferences,
            Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
        let path = source.path().join("été.png");
        image::RgbaImage::from_pixel(120, 60, image::Rgba([80, 90, 100, 255]))
            .save(&path)
            .unwrap();
        backend.runtime.block_on(async {
            let prepared = backend
                .prepare_draft_file(
                    DraftFile::placeholder("@one:test".into(), path.clone()),
                    None,
                )
                .await
                .unwrap();
            assert_eq!(
                (prepared.file.width, prepared.file.height),
                (Some(120), Some(60))
            );
            assert_eq!(
                prepared.thumbnail.as_ref().unwrap().size(0).width,
                gpui::DevicePixels(120)
            );
            backend.discard_draft_file(&prepared.file).await;
            assert!(path.is_file());
            let image =
                gpui::Image::from_bytes(gpui::ImageFormat::Png, std::fs::read(&path).unwrap());
            let pasted = backend
                .prepare_draft_file(
                    DraftFile::placeholder("@one:test".into(), path.clone()),
                    Some(image),
                )
                .await
                .unwrap();
            assert!(
                pasted.file.owned
                    && pasted
                        .file
                        .path
                        .starts_with(directory.path().join("drafts"))
            );
            backend.discard_draft_file(&pasted.file).await;
            assert!(!pasted.file.path.exists());
            assert!(path.exists());
            std::fs::write(&path, b"changed").unwrap();
            let batch = DraftBatch {
                owner: "@one:test".into(),
                request: 1,
                room: "!test:local".into(),
                files: vec![prepared.file],
                text: String::new(),
                reply: None,
                caption: false,
                text_transaction: "one".into(),
            };
            let error = backend.send_draft(&batch).await.err().unwrap().to_string();
            assert_eq!(error, t("gpui.attachmentChanged"));
            let large = source.path().join("large.bin");
            std::fs::File::create(&large)
                .unwrap()
                .set_len(composer::MEMORY_LIMIT + 1)
                .unwrap();
            assert!(
                backend
                    .prepare_draft_file(DraftFile::placeholder("@one:test".into(), large), None)
                    .await
                    .is_err()
            );
        });
    }
    #[test]
    fn cleanup_owns_only_its_staged_files_and_never_follows_redirects() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("drafts")).unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let local = root.path().join("drafts").join(format!("{id}.png"));
        std::fs::write(&local, b"x").unwrap();
        assert!(managed(root.path(), &local, &id));
        let external = other.path().join(format!("{id}.png"));
        std::fs::write(&external, b"user").unwrap();
        assert!(!managed(root.path(), &external, &id));
        assert!(!managed(root.path(), &local, "../bad"));
        #[cfg(unix)]
        {
            let link = root.path().join("drafts").join(format!("{id}.jpg"));
            std::os::unix::fs::symlink(&external, &link).unwrap();
            assert!(!managed(root.path(), &link, &id));
            std::fs::remove_file(&link).unwrap();
            std::fs::remove_file(&local).unwrap();
            std::fs::remove_dir(root.path().join("drafts")).unwrap();
            std::os::unix::fs::symlink(other.path(), root.path().join("drafts")).unwrap();
            let redirected = root.path().join("drafts").join(format!("{id}.png"));
            assert!(!managed(root.path(), &redirected, &id));
            assert!(checked_draft_directory(root.path()).is_err());
        }
    }
}
