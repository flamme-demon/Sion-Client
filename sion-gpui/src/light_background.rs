//! Copie allégée d'un fond vidéo.
//!
//! Un fond s'affiche à 20 images par seconde dans 1024×576 au plus, mais le
//! décoder demande toutes les images du fichier d'origine, puis de réduire
//! chacune de celles qu'on garde : 10 % d'un cœur en continu pour un clip
//! 720p à 30 images par seconde. La copie a déjà la taille et la cadence de
//! l'affichage et se décode pour 1 à 2 % d'un cœur.
//!
//! Elle se prépare une seule fois, en priorité basse, pendant que l'original
//! joue. Le lecteur y passe à la fin d'une boucle : rien ne saute à l'image.
//! C'est un cache : absente, illisible ou effacée, l'original la remplace.
use crate::{media::MediaInfo, video_loader::Decoder};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub const MAX_WIDTH: u32 = 1024;
pub const MAX_HEIGHT: u32 = 576;
/// Au-dessous, un clip à 30 images par seconde avance tantôt d'une image, tantôt
/// de deux, et le mouvement paraît saccadé ; à 12, une sur trois manquait.
pub const FPS: u32 = 20;
/// Débit large pour cette taille : aucune perte visible sous le voile.
const KBPS: u64 = 8_000;
/// Au-delà, la copie pèserait trop sur le disque : l'original reste lu.
const MAX_BYTES: u64 = 120 * 1024 * 1024;
/// Le démarrage de Sion et les essais de fonds passent d'abord.
const DELAY: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 20_000 });
/// Surface en dessous de laquelle l'original se décode déjà pour presque rien.
const SMALL: u32 = if cfg!(test) { 160 * 90 } else { 480 * 360 };
const KEPT: usize = 8;
/// À changer avec la taille, la cadence ou le codec : les copies d'une autre
/// version ne servent plus et sont effacées.
const SUFFIX: &str = "-v2.mp4";

/// Emplacement de la copie. La taille et la date de l'original en font partie :
/// un fichier remplacé ne réutilise jamais l'ancienne copie.
pub fn path(cache: &Path, source: &Path) -> Option<PathBuf> {
    let meta = fs::metadata(source).ok()?;
    let modified = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let stem: String = source
        .file_stem()?
        .to_str()?
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(64)
        .collect();
    Some(cache.join(format!("{stem}-{}-{modified}{SUFFIX}", meta.len())))
}

/// Plus grand côté de la copie, ou `None` quand elle n'apporterait rien :
/// durée inconnue, petite vidéo, ou clip trop long pour le disque.
fn target_side(info: &MediaInfo) -> Option<u32> {
    let (width, height) = (info.width, info.height);
    if info.duration_ms == 0 || width == 0 || height == 0 || width * height <= SMALL {
        return None;
    }
    if info.duration_ms.saturating_mul(KBPS) / 8 > MAX_BYTES {
        return None;
    }
    let scale = (f64::from(MAX_WIDTH) / f64::from(width))
        .min(f64::from(MAX_HEIGHT) / f64::from(height))
        .min(1.);
    Some((f64::from(width.max(height)) * scale).round() as u32)
}

/// Prépare la copie ; `None` si elle est inutile, refusée ou interrompue.
pub fn prepare(
    decoder: &Decoder,
    source: &Path,
    target: &Path,
    info: &MediaInfo,
    stopped: &AtomicBool,
) -> Option<()> {
    let side = target_side(info)?;
    let started = Instant::now();
    while started.elapsed() < DELAY {
        if stopped.load(Ordering::Acquire) {
            return None;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    lower_priority();
    convert(decoder, source, target, side, stopped)
}

fn convert(
    decoder: &Decoder,
    source: &Path,
    target: &Path,
    side: u32,
    stopped: &AtomicBool,
) -> Option<()> {
    fs::create_dir_all(target.parent()?).ok()?;
    let started = Instant::now();
    if let Err(error) = decoder.encode(
        source,
        target,
        "mpeg4",
        KBPS as u32,
        side,
        FPS,
        0,
        0,
        "",
        0,
        stopped,
        |_, _| {},
    ) {
        log::warn!("[Sion][fond] copie allégée impossible, l'original reste lu : {error:#}");
        return None;
    }
    if stopped.load(Ordering::Acquire) || !target.is_file() {
        return None;
    }
    log::info!(
        "[Sion][fond] copie allégée prête en {} ms ({} Ko)",
        started.elapsed().as_millis(),
        fs::metadata(target).map_or(0, |meta| meta.len() / 1024)
    );
    keep_recent(target);
    Some(())
}

/// Garde les copies les plus récentes de cette version : changer souvent de
/// fond ne remplit pas le disque.
fn keep_recent(latest: &Path) {
    let Some(folder) = latest.parent() else {
        return;
    };
    let mut copies: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "mp4"))
        .filter_map(|entry| {
            if !entry.file_name().to_string_lossy().ends_with(SUFFIX) {
                let _ = fs::remove_file(entry.path());
                return None;
            }
            Some((entry.metadata().ok()?.modified().ok()?, entry.path()))
        })
        .collect();
    copies.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in copies.into_iter().skip(KEPT) {
        let _ = fs::remove_file(path);
    }
}

/// Ce fil et ceux que l'encodeur crée depuis lui cèdent le processeur à tout
/// le reste.
fn lower_priority() {
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn gettid() -> i32;
            fn setpriority(which: i32, who: u32, priority: i32) -> i32;
        }
        const PRIO_PROCESS: i32 = 0;
        // SAFETY: ne change que la priorité du fil courant (`who` = son numéro).
        unsafe {
            setpriority(PRIO_PROCESS, gettid() as u32, 19);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(width: u32, height: u32, duration_ms: u64) -> MediaInfo {
        MediaInfo {
            duration_ms,
            width,
            height,
            audio: false,
        }
    }

    #[test]
    fn la_copie_tient_dans_le_cadre_affiche() {
        assert_eq!(target_side(&info(1280, 720, 58_000)), Some(1024));
        assert_eq!(target_side(&info(1920, 1080, 58_000)), Some(1024));
        // Portrait : la hauteur commande.
        assert_eq!(target_side(&info(1080, 1920, 10_000)), Some(576));
        // Jamais agrandie.
        assert_eq!(target_side(&info(800, 450, 10_000)), Some(800));
    }

    #[test]
    fn inutile_pour_une_petite_video_une_duree_inconnue_ou_un_long_clip() {
        assert_eq!(target_side(&info(160, 90, 10_000)), None);
        assert_eq!(target_side(&info(1280, 720, 0)), None);
        assert_eq!(target_side(&info(1280, 720, 10 * 60 * 1000)), None);
    }

    #[test]
    fn un_fichier_remplace_change_de_copie() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("mon fond.mp4");
        fs::write(&source, b"un").unwrap();
        let first = path(folder.path(), &source).unwrap();
        fs::write(&source, b"deux").unwrap();
        assert_ne!(first, path(folder.path(), &source).unwrap());
        assert!(path(folder.path(), &folder.path().join("absent.mp4")).is_none());
    }

    #[test]
    fn seules_les_copies_recentes_restent() {
        let folder = tempfile::tempdir().unwrap();
        for index in 0..KEPT + 3 {
            let file = folder.path().join(format!("{index}{SUFFIX}"));
            fs::write(&file, b"x").unwrap();
            let when = std::time::SystemTime::now() - Duration::from_secs(100 - index as u64);
            fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(when)
                .unwrap();
        }
        let outdated = folder.path().join("ancienne-v1.mp4");
        fs::write(&outdated, b"x").unwrap();
        keep_recent(&folder.path().join(format!("0{SUFFIX}")));
        assert!(!outdated.exists());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), KEPT);
        assert!(!folder.path().join(format!("0{SUFFIX}")).exists());
        assert!(folder.path().join(format!("{}{SUFFIX}", KEPT + 2)).exists());
    }

    /// La copie se lit, à la taille et à la cadence du fond.
    #[test]
    fn la_copie_se_decode_a_la_cadence_du_fond() {
        let decoder = crate::video_loader::available().expect("module vidéo natif");
        let folder = tempfile::tempdir().unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../build-scripts/fixtures/media/inline-320x180-40s.mkv");
        let target = path(&folder.path().join("sous-dossier"), &source).unwrap();
        let stopped = AtomicBool::new(false);
        convert(&decoder, &source, &target, 240, &stopped).unwrap();
        let mut stamps = Vec::new();
        decoder
            .video(
                &target,
                crate::video_loader::abi::Options {
                    offset_ms: 0,
                    max_width: MAX_WIDTH,
                    max_height: MAX_HEIGHT,
                    fps: FPS,
                    blur: 0,
                    looping: 0,
                },
                &stopped,
                |frame| {
                    assert_eq!((frame.width, frame.height), (240, 134));
                    stamps.push(frame.timestamp_ms);
                    stamps.len() <= 2 * FPS as usize
                },
            )
            .unwrap();
        let second = FPS as usize;
        assert_eq!(
            (stamps[0], stamps[second], stamps[2 * second]),
            (0, 1000, 2000)
        );
    }
}
