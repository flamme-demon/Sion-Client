//! Import des fonds caméra : images, GIF et vidéos natives (parité L6).
//!
//! La référence Tauri accepte `png/jpg/jpeg/webp/gif` et `mp4/webm/mov`
//! (40 Mio), convertit les vidéos en GIF 320×320 au plus, 10 im/s, 6 s, puis
//! valide le GIF obtenu avec le crate d'effets. GPUI fait la même chose sans
//! processus : `sion-video` décode les trames, `image` encode le GIF en flux.
//!
//! Ce module est volontairement pur (aucune dépendance GPUI/UI) pour que les
//! règles de sûreté soient testables seules :
//! - lecture bornée (jamais de stat suivie d'une lecture non bornée) ;
//! - travail dans un dossier temporaire privé, supprimé sur toute erreur ;
//! - validation réelle avant promotion et avant ACK ;
//! - promotion sans écrasement (un GIF original et une vidéo ne partagent
//!   jamais le même nom final) ;
//! - les anciens fonds valides restent en place : on ne nettoie que les
//!   artefacts temporaires ou invalides appartenant à la requête.

use image::{
    Delay, Frame, RgbaImage,
    codecs::gif::{GifEncoder, Repeat},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

/// Même limite que `voice_native_camera_background_import` chez Tauri.
pub const MAX_BYTES: u64 = 40 * 1024 * 1024;
pub const MAX_FRAMES: usize = 60;
pub const FRAME_DELAY_MS: u64 = 100;
pub const MAX_DURATION_MS: u64 = MAX_FRAMES as u64 * FRAME_DELAY_MS;
pub const MAX_DIMENSION: u32 = 320;
/// Tauri borne la conversion à 30 s puis tue ffmpeg.
pub const CONVERSION_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Gif,
    Video,
}

impl Kind {
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "png" | "jpg" | "jpeg" | "webp" => Some(Self::Image),
            "gif" => Some(Self::Gif),
            "mp4" | "webm" | "mov" => Some(Self::Video),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// L'utilisateur a fermé la modale ou une demande plus récente a pris la
    /// main : rien n'est promu.
    Cancelled,
    /// Clé de traduction : le backend la résout dans la langue courante.
    Message(&'static str),
}

pub const TOO_LARGE: &str = "gpui.ui.the_background_must_be_smaller_than_40_mib";
pub const UNSUPPORTED: &str = "gpui.ui.choose_an_image_gif_or_video";
pub const UNREADABLE: &str = "gpui.ui.cannot_read_this_media";
pub const INVALID_VIDEO: &str = "gpui.ui.this_video_cannot_be_used_as_a_background";
pub const NO_FRAME: &str = "gpui.ui.the_video_contains_no_readable_frame";
pub const TIMEOUT: &str = "gpui.ui.the_video_conversion_took_too_long";
pub const SAVE_FAILED: &str = "gpui.ui.the_background_could_not_be_saved";
pub const MODULE_REQUIRED: &str = "gpui.ui.native_video_module_required";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    pub path: PathBuf,
    pub name: String,
}

/// Requêtes d'import corrélées de l'UI : l'identifiant croît même après une
/// annulation, et seul le dernier peut appliquer son résultat.
#[derive(Default)]
pub struct Requests {
    next: u64,
    pending: Option<u64>,
}

impl Requests {
    pub fn start(&mut self) -> u64 {
        self.next = self.next.wrapping_add(1).max(1);
        self.pending = Some(self.next);
        self.next
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    pub fn pending(&self) -> Option<u64> {
        self.pending
    }

    /// Consomme le résultat s'il appartient à la demande courante.
    pub fn accept(&mut self, request: u64) -> bool {
        if self.pending == Some(request) {
            self.pending = None;
            true
        } else {
            false
        }
    }
}

pub fn import(root: &Path, source: &Path, stopped: &AtomicBool) -> Result<Imported, Failure> {
    if stopped.load(Ordering::Acquire) {
        return Err(Failure::Cancelled);
    }
    let metadata = fs::symlink_metadata(source).map_err(|_| Failure::Message(UNREADABLE))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(Failure::Message(UNREADABLE));
    }
    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(Failure::Message(UNREADABLE))?
        .to_owned();
    let extension = source
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let kind = Kind::from_extension(&extension).ok_or(Failure::Message(UNSUPPORTED))?;

    let folder = root.join("camera-backgrounds");
    ensure_folder(&folder)?;
    let work = WorkDir::create(&folder)?;
    let (hash, temporary, invalid_key) = match kind {
        Kind::Video => (
            import_video(source, &work, stopped)?,
            work.join("background.gif"),
            INVALID_VIDEO,
        ),
        Kind::Image | Kind::Gif => (
            import_image(source, &work, &extension, stopped)?,
            work.join(&format!("background.{extension}")),
            "gpui.ui.image_unreadable",
        ),
    };
    if stopped.load(Ordering::Acquire) {
        return Err(Failure::Cancelled);
    }
    // Valider le temporaire avant toute promotion et avant l'ACK.
    sion_camera_effects::validate_background(&temporary)
        .map_err(|_| Failure::Message(invalid_key))?;

    // Un GIF d'origine et une vidéo de même empreinte ne partagent jamais le
    // même nom : le suffixe `-video` évite d'écraser l'original.
    let final_name = match kind {
        Kind::Video => format!("{}-video.gif", &hash[..24]),
        Kind::Image | Kind::Gif => format!("{}.{}", &hash[..24], extension),
    };
    let final_path = folder.join(final_name);
    promote(&temporary, &final_path, stopped)?;
    Ok(Imported {
        path: final_path,
        name,
    })
}

fn ensure_folder(folder: &Path) -> Result<(), Failure> {
    fs::create_dir_all(folder).map_err(|_| Failure::Message(SAVE_FAILED))?;
    let metadata = fs::symlink_metadata(folder).map_err(|_| Failure::Message(SAVE_FAILED))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(Failure::Message(SAVE_FAILED));
    }
    Ok(())
}

struct WorkDir {
    path: PathBuf,
}

impl WorkDir {
    fn create(folder: &Path) -> Result<Self, Failure> {
        let path = folder.join(format!(".camera-import-{}", uuid::Uuid::new_v4()));
        // `mode` (0700) n'existe que sous Unix.
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(&path)
            .map_err(|_| Failure::Message(SAVE_FAILED))?;
        Ok(Self { path })
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn import_image(
    source: &Path,
    work: &WorkDir,
    extension: &str,
    stopped: &AtomicBool,
) -> Result<String, Failure> {
    let (file, length) = open_source(source)?;
    let mut bytes = Vec::with_capacity(length as usize);
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::Message(UNREADABLE))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Failure::Message(TOO_LARGE));
    }
    if stopped.load(Ordering::Acquire) {
        return Err(Failure::Cancelled);
    }
    let hash = digest(&bytes);
    let temporary = work.join(&format!("background.{extension}"));
    write_private(&temporary, &bytes)?;
    Ok(hash)
}

fn import_video(
    source: &Path,
    work: &WorkDir,
    stopped: &AtomicBool,
) -> Result<String, Failure> {
    let (mut file, _) = open_source(source)?;
    let hash = hash_stream(&mut file)?;
    drop(file);
    if stopped.load(Ordering::Acquire) {
        return Err(Failure::Cancelled);
    }
    let module = crate::video_loader::available().ok_or(Failure::Message(MODULE_REQUIRED))?;
    let temporary = work.join("background.gif");
    let output = create_private(&temporary)?;
    let mut encoder = GifEncoder::new_with_speed(output, 15);
    encoder
        .set_repeat(Repeat::Infinite)
        .map_err(|_| Failure::Message(INVALID_VIDEO))?;

    let started = Instant::now();
    let done = AtomicBool::new(false);
    let cancel = AtomicBool::new(false);
    let expired = AtomicBool::new(false);
    let mut count = 0usize;
    let mut encode_error = false;
    let mut frame_invalid = false;
    let options = crate::video_loader::abi::Options {
        offset_ms: 0,
        max_width: MAX_DIMENSION,
        max_height: MAX_DIMENSION,
        fps: 10,
        blur: 0,
        looping: 0,
    };
    let result = std::thread::scope(|scope| {
        let watchdog = scope.spawn(|| {
            while !done.load(Ordering::Acquire) {
                if stopped.load(Ordering::Acquire) {
                    cancel.store(true, Ordering::Release);
                    return;
                }
                if started.elapsed() >= CONVERSION_TIMEOUT {
                    expired.store(true, Ordering::Release);
                    cancel.store(true, Ordering::Release);
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        let result = module.video(source, options, &cancel, |frame| {
            if cancel.load(Ordering::Acquire) {
                return false;
            }
            // Tauri coupe à 6 s : la 61e trame (timestamp 6000 ms) est refusée.
            if count >= MAX_FRAMES || frame.timestamp_ms >= MAX_DURATION_MS {
                return false;
            }
            if frame.width == 0
                || frame.height == 0
                || frame.width > MAX_DIMENSION
                || frame.height > MAX_DIMENSION
                || frame.stride < frame.width as usize * 4
                || frame.bytes.len() < frame.stride.saturating_mul(frame.height as usize)
            {
                frame_invalid = true;
                return false;
            }
            let width = frame.width as usize;
            let height = frame.height as usize;
            let mut rgba = Vec::with_capacity(width * height * 4);
            for row in frame.bytes.chunks_exact(frame.stride).take(height) {
                for pixel in row[..width * 4].chunks_exact(4) {
                    // sion-video livre du BGRA (format=bgra) ; le GIF attend RGBA.
                    rgba.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
                }
            }
            let Some(image) = RgbaImage::from_raw(frame.width, frame.height, rgba) else {
                frame_invalid = true;
                return false;
            };
            match encoder.encode_frame(Frame::from_parts(
                image,
                0,
                0,
                Delay::from_numer_denom_ms(FRAME_DELAY_MS as u32, 1),
            )) {
                Ok(()) => {
                    count += 1;
                    true
                }
                Err(error) => {
                    log::warn!("Fond caméra : encodage GIF impossible ({error})");
                    encode_error = true;
                    false
                }
            }
        });
        done.store(true, Ordering::Release);
        let _ = watchdog.join();
        result
    });
    drop(encoder);

    if stopped.load(Ordering::Acquire) {
        return Err(Failure::Cancelled);
    }
    if expired.load(Ordering::Acquire) {
        return Err(Failure::Message(TIMEOUT));
    }
    if encode_error || frame_invalid {
        return Err(Failure::Message(INVALID_VIDEO));
    }
    if let Err(error) = result {
        log::warn!("Fond caméra : décodage vidéo impossible ({error:#})");
        return Err(Failure::Message(INVALID_VIDEO));
    }
    if count == 0 {
        return Err(Failure::Message(NO_FRAME));
    }
    Ok(hash)
}

/// Pas d'écrasement : `hard_link` échoue si le nom existe. Un fichier
/// existant n'est réutilisé qu'après validation ; invalide, il appartient à
/// la requête (même empreinte) et peut être remplacé. Un lien symbolique n'est
/// jamais suivi.
fn promote(temporary: &Path, final_path: &Path, stopped: &AtomicBool) -> Result<(), Failure> {
    for _ in 0..2 {
        if stopped.load(Ordering::Acquire) {
            return Err(Failure::Cancelled);
        }
        match fs::symlink_metadata(final_path) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() || !metadata.is_file() {
                    return Err(Failure::Message(SAVE_FAILED));
                }
                match sion_camera_effects::validate_background(final_path) {
                    Ok(()) => return Ok(()),
                    Err(_) => fs::remove_file(final_path)
                        .map_err(|_| Failure::Message(SAVE_FAILED))?,
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(Failure::Message(SAVE_FAILED)),
        }
        match fs::hard_link(temporary, final_path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                // Certains systèmes de fichiers refusent les liens durs :
                // renommer reste sûr ici, la cible vient d'être vérifiée absente.
                if fs::symlink_metadata(final_path).is_err() {
                    fs::rename(temporary, final_path)
                        .map_err(|_| Failure::Message(SAVE_FAILED))?;
                    return Ok(());
                }
                return Err(Failure::Message(SAVE_FAILED));
            }
        }
    }
    Err(Failure::Message(SAVE_FAILED))
}

fn open_source(source: &Path) -> Result<(File, u64), Failure> {
    let file = File::open(source).map_err(|_| Failure::Message(UNREADABLE))?;
    let metadata = file
        .metadata()
        .map_err(|_| Failure::Message(UNREADABLE))?;
    if !metadata.is_file() {
        return Err(Failure::Message(UNREADABLE));
    }
    if metadata.len() > MAX_BYTES {
        return Err(Failure::Message(TOO_LARGE));
    }
    Ok((file, metadata.len()))
}

fn hash_stream(file: &mut File) -> Result<String, Failure> {
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|_| Failure::Message(UNREADABLE))?;
        if read == 0 {
            break;
        }
        total += read as u64;
        // La taille du descripteur peut mentir (fichier qui grandit) : la
        // limite est appliquée aux octets réellement lus.
        if total > MAX_BYTES {
            return Err(Failure::Message(TOO_LARGE));
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn create_private(path: &Path) -> Result<File, Failure> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .open(path)
        .map_err(|_| Failure::Message(SAVE_FAILED))
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), Failure> {
    let mut file = create_private(path)?;
    file.write_all(bytes)
        .map_err(|_| Failure::Message(SAVE_FAILED))?;
    file.sync_all()
        .map_err(|_| Failure::Message(SAVE_FAILED))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{AnimationDecoder, Delay, Rgba, RgbaImage};

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/sion-video/tests/fixtures")
            .join(name)
    }

    fn frame_of(path: &Path) -> Vec<(RgbaImage, u32)> {
        let decoder = image::codecs::gif::GifDecoder::new(std::io::BufReader::new(
            File::open(path).expect("ouvrir le GIF importé"),
        ))
        .expect("décoder le GIF importé");
        decoder
            .into_frames()
            .map(|frame| {
                let frame = frame.expect("trame GIF");
                let (n, d) = frame.delay().numer_denom_ms();
                (frame.into_buffer(), n / d.max(1))
            })
            .collect()
    }

    fn count_entries(path: &Path) -> usize {
        fs::read_dir(path).map(|entries| entries.count()).unwrap_or(0)
    }

    fn assert_clean(root: &Path) {
        let folder = root.join("camera-backgrounds");
        if folder.is_dir() {
            assert_eq!(count_entries(&folder), 0, "un artefact survit : {folder:?}");
        }
    }

    #[test]
    fn video_background_converts_bgra_rows_to_rgba_and_keeps_aspect() {
        let root = tempfile::tempdir().expect("dossier test");
        let source = fixture("camera-background-asymmetric.mp4");
        let imported = import(root.path(), &source, &AtomicBool::new(false))
            .expect("importer la vidéo asymétrique");
        assert_eq!(imported.name, "camera-background-asymmetric.mp4");
        assert!(
            imported.path.starts_with(root.path().join("camera-backgrounds")),
            "chemin final hors du dossier privé : {:?}",
            imported.path
        );

        let frames = frame_of(&imported.path);
        assert_eq!(frames.len(), MAX_FRAMES, "la vidéo de 7 s doit être coupée à 60 trames");
        let (image, delay) = &frames[0];
        assert_eq!(image.dimensions(), (160, 80), "l'aspect 2:1 doit être conservé");
        assert!(image.width() <= MAX_DIMENSION && image.height() <= MAX_DIMENSION);
        assert_eq!(*delay, FRAME_DELAY_MS as u32);
        assert_eq!(
            frames.iter().map(|(_, delay)| *delay as u64).sum::<u64>(),
            MAX_DURATION_MS,
            "durée totale du GIF"
        );

        // Rouge à gauche, bleu à droite : une trame lue sans respecter le
        // stride décale la moitié droite et fait échouer une de ces assertions.
        let left = image.get_pixel(20, 40);
        let right = image.get_pixel(140, 40);
        assert!(left[0] > 180 && left[1] < 90 && left[2] < 90, "gauche = {left:?}");
        assert!(right[2] > 180 && right[0] < 90 && right[1] < 90, "droite = {right:?}");
        sion_camera_effects::validate_background(&imported.path)
            .expect("le fond importé doit être validé pour le moteur");
    }

    #[test]
    fn webm_and_mov_sources_use_the_same_native_path() {
        let root = tempfile::tempdir().expect("dossier test");
        for name in [
            "camera-background-asymmetric.webm",
            "camera-background-asymmetric.mov",
        ] {
            let source = fixture(name);
            assert!(source.is_file(), "fixture absente : {name}");
            let imported = import(root.path(), &source, &AtomicBool::new(false))
                .unwrap_or_else(|error| panic!("{name} : {error:?}"));
            let frames = frame_of(&imported.path);
            assert_eq!(frames.len(), MAX_FRAMES, "{name}");
            assert_eq!(frames[0].0.dimensions(), (160, 80), "{name}");
            assert!(imported.path.ends_with(format!(
                "{}-video.gif",
                &file_hash(&source)[..24]
            )));
        }
    }

    #[test]
    fn video_is_validated_reused_without_rewrite_and_other_choice_preserves_it() {
        let root = tempfile::tempdir().expect("dossier test");
        let first = fixture("camera-background-asymmetric.mp4");
        let imported = import(root.path(), &first, &AtomicBool::new(false)).expect("premier import");
        let modified = fs::metadata(&imported.path).unwrap().modified().unwrap();
        let bytes = fs::read(&imported.path).unwrap();

        std::thread::sleep(Duration::from_millis(30));
        let again = import(root.path(), &first, &AtomicBool::new(false)).expect("réimport");
        assert_eq!(again.path, imported.path, "même contenu = même chemin");
        assert_eq!(
            fs::metadata(&again.path).unwrap().modified().unwrap(),
            modified,
            "le réimport ne doit pas réécrire le fond validé"
        );
        assert_eq!(fs::read(&again.path).unwrap(), bytes);
        assert_eq!(count_entries(&root.path().join("camera-backgrounds")), 1);

        let second = fixture("camera-background-asymmetric.webm");
        let other = import(root.path(), &second, &AtomicBool::new(false)).expect("second import");
        assert_ne!(other.path, imported.path, "deux contenus = deux chemins");
        assert!(imported.path.is_file(), "l'ancien fond a été supprimé");
        assert_eq!(fs::read(&imported.path).unwrap(), bytes, "l'ancien fond a changé");
    }

    #[test]
    fn video_and_original_gif_names_do_not_collide() {
        let root = tempfile::tempdir().expect("dossier test");
        let folder = root.path().join("camera-backgrounds");
        fs::create_dir_all(&folder).unwrap();
        let source = fixture("camera-background-asymmetric.mp4");
        let hash = file_hash(&source);
        let gif = folder.join(format!("{}.gif", &hash[..24]));
        write_gif(&gif, 32, 16);
        let original = fs::read(&gif).unwrap();

        let imported = import(root.path(), &source, &AtomicBool::new(false)).expect("import vidéo");
        assert_eq!(imported.path, folder.join(format!("{}-video.gif", &hash[..24])));
        assert_eq!(fs::read(&gif).unwrap(), original, "le GIF original a été écrasé");
        assert_eq!(count_entries(&folder), 2);
    }

    #[test]
    fn decode_failure_leaves_no_temporary_and_keeps_the_original() {
        let root = tempfile::tempdir().expect("dossier test");
        let source = root.path().join("broken.mp4");
        fs::write(&source, b"not a video").unwrap();
        let original = fs::read(&source).unwrap();
        let error = import(root.path(), &source, &AtomicBool::new(false)).expect_err("doit échouer");
        assert_eq!(error, Failure::Message(INVALID_VIDEO));
        assert_eq!(fs::read(&source).unwrap(), original, "l'original a changé");
        assert_clean(root.path());
    }

    #[test]
    fn oversized_sparse_file_is_rejected_without_being_read() {
        let root = tempfile::tempdir().expect("dossier test");
        let source = root.path().join("huge.mp4");
        let file = File::create(&source).unwrap();
        file.set_len(MAX_BYTES + 1).unwrap();
        drop(file);
        let started = Instant::now();
        let error = import(root.path(), &source, &AtomicBool::new(false)).expect_err("trop gros");
        assert_eq!(error, Failure::Message(TOO_LARGE));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "un fichier creux de 40 Mio a été lu en entier"
        );
        assert_clean(root.path());
    }

    #[test]
    fn cancelled_import_leaves_nothing() {
        let root = tempfile::tempdir().expect("dossier test");
        let source = fixture("camera-background-asymmetric.mp4");
        let original = file_hash(&source);
        let stopped = AtomicBool::new(true);
        assert_eq!(import(root.path(), &source, &stopped), Err(Failure::Cancelled));
        assert_eq!(file_hash(&source), original, "l'original a changé");
        assert_clean(root.path());
    }

    #[test]
    fn symlinked_source_is_rejected() {
        #[cfg(unix)]
        {
            let root = tempfile::tempdir().expect("dossier test");
            let target = root.path().join("real.mp4");
            fs::write(&target, b"peu importe").unwrap();
            let link = root.path().join("link.mp4");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            assert_eq!(
                import(root.path(), &link, &AtomicBool::new(false)),
                Err(Failure::Message(UNREADABLE))
            );
        }
    }

    #[test]
    fn symlinked_destination_is_never_followed() {
        #[cfg(unix)]
        {
            let root = tempfile::tempdir().expect("dossier test");
            let source = fixture("camera-background-asymmetric.mp4");
            let hash = file_hash(&source);
            let folder = root.path().join("camera-backgrounds");
            fs::create_dir_all(&folder).unwrap();
            let outside = root.path().join("outside.gif");
            write_gif(&outside, 32, 16);
            let before = fs::read(&outside).unwrap();
            let destination = folder.join(format!("{}-video.gif", &hash[..24]));
            std::os::unix::fs::symlink(&outside, &destination).unwrap();
            let error = import(root.path(), &source, &AtomicBool::new(false)).expect_err("symlink");
            assert_eq!(error, Failure::Message(SAVE_FAILED));
            assert_eq!(fs::read(&outside).unwrap(), before, "la cible du lien a été écrite");
            assert!(fs::symlink_metadata(&destination).unwrap().file_type().is_symlink());
        }
    }

    #[test]
    fn png_jpeg_and_gif_still_import_and_validate() {
        let root = tempfile::tempdir().expect("dossier test");
        let png = root.path().join("still.png");
        RgbaImage::from_fn(64, 32, |x, _| {
            if x < 32 { Rgba([255, 0, 0, 255]) } else { Rgba([0, 0, 255, 255]) }
        })
        .save(&png)
        .unwrap();
        let jpeg = root.path().join("still.jpg");
        image::RgbImage::from_fn(48, 24, |x, _| {
            if x < 24 { image::Rgb([10, 200, 10]) } else { image::Rgb([200, 180, 10]) }
        })
        .save(&jpeg)
        .unwrap();
        let gif = root.path().join("animated.gif");
        write_gif(&gif, 40, 20);

        for source in [png, jpeg, gif] {
            let imported = import(root.path(), &source, &AtomicBool::new(false))
                .unwrap_or_else(|error| panic!("{:?} : {error:?}", source));
            assert!(imported.path.is_file());
            assert_eq!(imported.name, source.file_name().unwrap().to_string_lossy());
            sion_camera_effects::validate_background(&imported.path)
                .unwrap_or_else(|error| panic!("{:?} : {error}", source));
        }
    }

    #[test]
    fn stale_or_cancelled_results_are_not_applied() {
        let mut requests = Requests::default();
        let first = requests.start();
        let second = requests.start();
        assert!(!requests.accept(first), "l'ancienne demande a été appliquée");
        assert!(requests.accept(second));
        assert_eq!(requests.pending(), None);

        let third = requests.start();
        requests.cancel();
        assert!(!requests.accept(third), "un résultat tardif a été appliqué après fermeture");
        let fourth = requests.start();
        assert!(fourth > third, "les identifiants doivent rester monotones");
        assert!(requests.accept(fourth));
    }

    fn file_hash(path: &Path) -> String {
        let mut hasher = Sha256::new();
        let mut file = File::open(path).unwrap();
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = file.read(&mut buffer).unwrap();
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn write_gif(path: &Path, width: u32, height: u32) {
        let file = File::create(path).unwrap();
        let mut encoder = image::codecs::gif::GifEncoder::new_with_speed(file, 15);
        encoder
            .set_repeat(image::codecs::gif::Repeat::Infinite)
            .unwrap();
        for frame in 0..2 {
            let image = RgbaImage::from_fn(width, height, |x, _| {
                Rgba([(x * 4) as u8, (frame * 120) as u8, 40, 255])
            });
            encoder
                .encode_frame(image::Frame::from_parts(
                    image,
                    0,
                    0,
                    Delay::from_numer_denom_ms(FRAME_DELAY_MS as u32, 1),
                ))
                .unwrap();
        }
    }
}
