use crate::{
    backend::{Backend, Event},
    composer::{self, Compression, DraftFile},
    i18n::{args, t},
};
use anyhow::{Context as _, Result};
use std::io::{Read as _, Write as _};
use gpui::RenderImage;
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};
use tokio::io::AsyncReadExt;

/// Plus grand côté de la miniature jointe à une vidéo envoyée.
const POSTER_SIDE: u32 = 960;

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
    /// Fil ouvert à l'envoi : fichiers et texte y partent.
    pub thread: Option<String>,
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
                too_large(image.bytes.len() as u64, 64 * 1024 * 1024)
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
            if metadata.len() > limit {
                return Err(TooLarge {
                    size: metadata.len(),
                    limit,
                }
                .into());
            }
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
                let info = decoder.as_ref().and_then(|decoder| {
                    decoder
                        .info(&file.path)
                        .ok()
                        .map(crate::media::MediaInfo::from_native)
                });
                if let Some(info) = info {
                    file.width = (info.width > 0).then_some(info.width);
                    file.height = (info.height > 0).then_some(info.height);
                    file.duration_ms = (info.duration_ms > 0).then_some(info.duration_ms);
                    if decoder.is_some() && file.mime.starts_with("video/") {
                        // Miniature jointe au message : l'aperçu du fil fait
                        // jusqu'à 480×340, net aussi sur un écran 2x. L'image
                        // de survol (224×126) donnait 71×126 pour une vidéo
                        // verticale, floue une fois agrandie chez les autres.
                        let poster = crate::media::video_frame(
                            &file.path,
                            0,
                            POSTER_SIDE,
                            POSTER_SIDE,
                            &AtomicBool::new(false),
                        )
                        .ok();
                        if let Some(poster) = poster {
                            let (width, height) = poster.dimensions();
                            let scale = (224. / width as f32).min(126. / height as f32).min(1.);
                            thumbnail = Some(Arc::new(RenderImage::new(vec![image::Frame::new(
                                image::imageops::resize(
                                    &poster,
                                    ((width as f32 * scale).round() as u32).max(1),
                                    ((height as f32 * scale).round() as u32).max(1),
                                    image::imageops::FilterType::Triangle,
                                ),
                            )])));
                            let mut pixels = poster.into_raw();
                            for p in pixels.chunks_exact_mut(4) {
                                p.swap(0, 2);
                            }
                            if let Some(bitmap) = image::RgbaImage::from_raw(width, height, pixels)
                            {
                                let mut jpeg = Vec::new();
                                if image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80)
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
            anyhow::ensure!(metadata.len() <= limit, "{}", too_large(metadata.len(), limit));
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
            match &batch.thread {
                Some(root) => {
                    self.core
                        .envoyer_fichier_dans_fil_transaction(
                            &batch.room,
                            root,
                            bytes,
                            &file.name,
                            &file.mime,
                            infos,
                            Some(&transaction),
                        )
                        .await?;
                }
                None => {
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
                }
            }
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
            } else if let Some(root) = &batch.thread {
                self.core
                    .envoyer_dans_fil_transaction(
                        &batch.room,
                        root,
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

/// Refus typé d'une pièce jointe trop lourde : l'interface y lit la taille
/// et la limite pour proposer une compression.
#[derive(Debug)]
pub(crate) struct TooLarge {
    pub size: u64,
    pub limit: u64,
}

impl std::fmt::Display for TooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&too_large(self.size, self.limit))
    }
}

impl std::error::Error for TooLarge {}

/// Taille et compression possible d'une pièce jointe refusée car trop
/// lourde. La vidéo n'est proposée que si le module vidéo natif est là.
pub(crate) fn oversize(error: &anyhow::Error, file: &DraftFile) -> Option<composer::Oversize> {
    let refused = error.downcast_ref::<TooLarge>()?;
    let compression = composer::compression_for(&file.name, &file.mime).filter(|kind| {
        *kind != Compression::Video || crate::video_loader::available().is_some()
    });
    Some(composer::Oversize {
        size: refused.size,
        limit: refused.limit,
        compression,
    })
}

impl Backend {
    /// Compresse une pièce jointe trop lourde sous la limite du serveur, sans
    /// toucher à l'original : la copie, sous le même identifiant, remplace la
    /// pièce jointe du brouillon puis repasse par la préparation habituelle.
    pub(crate) async fn compress_draft_file(
        &self,
        file: DraftFile,
        compression: Compression,
        progress: impl Fn(u8) + Send + Sync + Clone + 'static,
    ) -> Result<PreparedFile> {
        let limit = self.draft_limit().await;
        let directory = self.directory.clone();
        let source = file.clone();
        let compressed = tokio::task::spawn_blocking(move || {
            compress_file(&directory, &source, compression, limit, progress)
        })
        .await??;
        let prepared = self.prepare_draft_file(compressed, None).await?;
        // Seule une copie déjà propre au brouillon (image collée) est
        // supprimée ; un fichier de l'utilisateur n'est jamais touché.
        if file.owned
            && file.path != prepared.file.path
            && managed(&self.directory, &file.path, &file.id)
        {
            let _ = tokio::fs::remove_file(&file.path).await;
        }
        Ok(prepared)
    }
}

/// Nom de la tâche média d'une compression, pour pouvoir l'annuler.
pub(crate) fn compression_job(id: &str) -> String {
    format!("gpui-attachment-{id}")
}

fn compress_file(
    directory: &Path,
    file: &DraftFile,
    compression: Compression,
    limit: u64,
    progress: impl Fn(u8) + Send + Sync + Clone + 'static,
) -> Result<DraftFile> {
    checked_draft_directory(directory)?;
    let drafts = directory.join("drafts");
    std::fs::create_dir_all(&drafts)?;
    let stem = Path::new(&file.name)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| file.id.clone());
    let too_large_even_compressed =
        || args("gpui.attachmentCompressTooLarge", &[("size", format!("{:.0}", limit as f64 / 1048576.))]);
    let (path, name, mime) = match compression {
        Compression::Video => {
            let job = sion_inference::MediaJob::reserve(compression_job(&file.id))
                .map_err(anyhow::Error::msg)?;
            let work = tempfile::Builder::new()
                .prefix(".compression-")
                .tempdir_in(&drafts)?;
            let send = progress.clone();
            let converted = crate::chat_video::convert(
                &job,
                &file.path,
                work.path(),
                limit,
                None,
                move |_, percent| send(percent.min(99) as u8),
            )
            .map_err(|error| {
                if error.to_string() == t("gpui.videoCannotFit") {
                    anyhow::anyhow!(too_large_even_compressed())
                } else {
                    error
                }
            })?;
            let target = drafts.join(format!("{}.compressed.mp4", file.id));
            std::fs::rename(&converted, &target)?;
            (target, format!("{stem}.mp4"), "video/mp4".to_owned())
        }
        Compression::Image => {
            let bytes = shrink_image(&file.path, limit, &progress)?
                .ok_or_else(|| anyhow::anyhow!(too_large_even_compressed()))?;
            let target = drafts.join(format!("{}.compressed.jpg", file.id));
            crate::config::private_write(&target, &bytes)?;
            (target, format!("{stem}.jpg"), "image/jpeg".to_owned())
        }
        Compression::Archive => {
            let target = drafts.join(format!("{}.compressed.zip", file.id));
            zip_file(&file.path, &file.name, &target, &progress)?;
            (target, format!("{}.zip", file.name), "application/zip".to_owned())
        }
    };
    let size = std::fs::metadata(&path)?.len();
    if size > limit {
        let _ = std::fs::remove_file(&path);
        anyhow::bail!(too_large_even_compressed());
    }
    progress(100);
    Ok(DraftFile {
        id: file.id.clone(),
        owner: file.owner.clone(),
        path,
        name,
        mime,
        size,
        modified_ns: None,
        owned: true,
        width: None,
        height: None,
        duration_ms: None,
        thumbnail: None,
    })
}

/// Image réduite puis encodée en JPEG jusqu'à tenir sous la limite (2 % de
/// marge). La transparence est posée sur du blanc, le JPEG n'en ayant pas.
/// `None` si même la plus petite version dépasse.
fn shrink_image(path: &Path, limit: u64, progress: &impl Fn(u8)) -> Result<Option<Vec<u8>>> {
    let decoded = image::ImageReader::open(path)?
        .with_guessed_format()?
        .decode()
        .context(t("gpui.attachmentImageUnreadable"))?;
    let rgba = decoded.to_rgba8();
    let mut flat = image::RgbImage::new(rgba.width(), rgba.height());
    for (x, y, pixel) in rgba.enumerate_pixels() {
        let alpha = u32::from(pixel[3]);
        let blend = |channel: u8| ((u32::from(channel) * alpha + 255 * (255 - alpha)) / 255) as u8;
        flat.put_pixel(x, y, image::Rgb([blend(pixel[0]), blend(pixel[1]), blend(pixel[2])]));
    }
    drop(rgba);
    let budget = limit.saturating_sub(limit / 50);
    const STEPS: [(f32, u8); 8] = [
        (1.0, 88),
        (1.0, 75),
        (0.75, 80),
        (0.6, 75),
        (0.5, 72),
        (0.35, 70),
        (0.25, 68),
        (0.15, 65),
    ];
    for (index, (scale, quality)) in STEPS.iter().enumerate() {
        progress((index * 100 / STEPS.len()) as u8);
        let mut encoded = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, *quality);
        if *scale < 1.0 {
            let width = ((flat.width() as f32 * scale).round() as u32).max(1);
            let height = ((flat.height() as f32 * scale).round() as u32).max(1);
            let resized = image::imageops::resize(
                &flat,
                width,
                height,
                image::imageops::FilterType::Lanczos3,
            );
            encoder.encode_image(&resized)?;
        } else {
            encoder.encode_image(&flat)?;
        }
        if encoded.len() as u64 <= budget {
            return Ok(Some(encoded));
        }
    }
    Ok(None)
}

/// Archive `.zip` (deflate) contenant le seul fichier, sous son nom.
fn zip_file(source: &Path, name: &str, target: &Path, progress: &impl Fn(u8)) -> Result<()> {
    let total = std::fs::metadata(source)?.len().max(1);
    let mut input = std::fs::File::open(source)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut writer = zip::ZipWriter::new(options.open(target)?);
    let entry = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(total >= u64::from(u32::MAX));
    writer.start_file(name, entry)?;
    let mut buffer = vec![0; 1 << 20];
    let (mut done, mut reported) = (0u64, 0u8);
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        writer.write_all(&buffer[..read])?;
        done += read as u64;
        let percent = (done * 99 / total) as u8;
        if percent != reported {
            reported = percent;
            progress(percent);
        }
    }
    writer.finish()?;
    Ok(())
}

/// Refus d'une pièce jointe trop lourde : sa taille et la limite, en Mio
/// entiers (la taille arrondie au-dessus, pour ne jamais sembler tenir).
fn too_large(size: u64, limit: u64) -> String {
    args(
        "gpui.attachmentLimit",
        &[
            ("file", format!("{:.0}", (size as f64 / 1048576.).ceil())),
            ("size", format!("{:.0}", limit as f64 / 1048576.)),
        ],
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
        gpui::ImageFormat::Ico => "ico",
        gpui::ImageFormat::Pnm => "pnm",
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn une_video_part_avec_une_miniature_entiere_et_non_celle_du_survol() {
        use crate::config::Preferences;
        if crate::video_loader::available().is_none() {
            return;
        }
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
        let path = source.path().join("balade.mkv");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../build-scripts/fixtures/media/inline-320x180-40s.mkv"),
            &path,
        )
        .unwrap();
        backend.runtime.block_on(async {
            let prepared = backend
                .prepare_draft_file(DraftFile::placeholder("@one:test".into(), path.clone()), None)
                .await
                .unwrap();
            assert_eq!((prepared.file.width, prepared.file.height), (Some(320), Some(180)));
            let jpeg = prepared.file.thumbnail.clone().expect("miniature jointe");
            let size = image::ImageReader::open(&jpeg)
                .unwrap()
                .with_guessed_format()
                .unwrap()
                .into_dimensions()
                .unwrap();
            // Toute l'image, pas les 224×126 de l'aperçu au survol.
            assert_eq!(size, (320, 180));
            let small = prepared.thumbnail.expect("vignette du compositeur");
            assert_eq!(
                (u32::from(small.size(0).width), u32::from(small.size(0).height)),
                (224, 126)
            );
            backend.discard_draft_file(&prepared.file).await;
        });
    }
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
                thread: None,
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
            // Trop lourd : le refus est typé et propose la compression
            // adaptée ; la copie compressée garde l'identifiant, l'original
            // n'est pas touché.
            let placeholder = DraftFile::placeholder("@one:test".into(), large.clone());
            let error = backend
                .prepare_draft_file(placeholder.clone(), None)
                .await
                .err()
                .unwrap();
            let refused = oversize(&error, &placeholder).expect("refus pour la taille");
            assert_eq!(refused.size, composer::MEMORY_LIMIT + 1);
            assert_eq!(refused.compression, Some(Compression::Archive));
            let compressed = backend
                .compress_draft_file(placeholder.clone(), Compression::Archive, |_| {})
                .await
                .unwrap();
            assert_eq!(compressed.file.id, placeholder.id);
            assert_eq!(compressed.file.name, "large.bin.zip");
            assert_eq!(compressed.file.mime, "application/zip");
            assert!(compressed.file.owned && compressed.file.size < 4 * 1024 * 1024);
            assert!(managed(directory.path(), &compressed.file.path, &compressed.file.id));
            assert_eq!(std::fs::metadata(&large).unwrap().len(), composer::MEMORY_LIMIT + 1);
            let mut archive =
                zip::ZipArchive::new(std::fs::File::open(&compressed.file.path).unwrap()).unwrap();
            assert_eq!(archive.len(), 1);
            let entry = archive.by_index(0).unwrap();
            assert_eq!(entry.name().unwrap(), "large.bin");
            assert_eq!(entry.size(), composer::MEMORY_LIMIT + 1);
            drop(entry);
            backend.discard_draft_file(&compressed.file).await;
            assert!(!compressed.file.path.exists() && large.exists());
        });
    }
    #[test]
    fn a_text_file_is_zipped_losslessly_under_its_own_name() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("sion.log");
        let text = "2026-12-02 15:19 INFO voix connectée\n".repeat(20_000);
        std::fs::write(&source, &text).unwrap();
        let target = directory.path().join("sortie.zip");
        let reported = std::sync::Mutex::new(Vec::new());
        zip_file(&source, "sion.log", &target, &|percent| reported.lock().unwrap().push(percent))
            .unwrap();
        assert!(std::fs::metadata(&target).unwrap().len() * 20 < text.len() as u64);
        assert!(reported.lock().unwrap().iter().all(|percent| *percent < 100));
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&target).unwrap()).unwrap();
        let mut entry = archive.by_name("sion.log").unwrap();
        let mut back = String::new();
        entry.read_to_string(&mut back).unwrap();
        assert_eq!(back, text);
    }
    #[test]
    fn an_image_shrinks_under_the_limit_with_its_transparency_on_white() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("capture.png");
        // Du bruit, pour qu'une capture PNG dépasse vraiment la limite ;
        // le coin haut gauche est transparent.
        let mut picture = image::RgbaImage::new(1200, 900);
        let mut seed = 7u32;
        for (x, y, pixel) in picture.enumerate_pixels_mut() {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let value = (seed >> 16) as u8;
            let alpha = if x < 160 && y < 160 { 0 } else { 255 };
            *pixel = image::Rgba([value, value.wrapping_mul(3), value ^ 0x5a, alpha]);
        }
        picture.save(&path).unwrap();
        let limit = 300 * 1024;
        assert!(std::fs::metadata(&path).unwrap().len() > limit);
        let jpeg = shrink_image(&path, limit, &|_| {}).unwrap().expect("sous la limite");
        assert!(jpeg.len() as u64 <= limit);
        let decoded = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
            .unwrap()
            .to_rgb8();
        let corner = decoded.get_pixel(4, 4);
        assert!(corner.0.iter().all(|channel| *channel > 220), "{corner:?}");
        // Limite impossible : refus clair plutôt qu'une image illisible.
        assert!(shrink_image(&path, 100, &|_| {}).unwrap().is_none());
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
