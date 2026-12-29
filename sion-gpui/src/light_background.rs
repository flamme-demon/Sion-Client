//! Light copy of a video background.
//!
//! A background is shown at 20 frames per second in 1024×576 at most, but
//! decoding it means asking for all the frames of the original file, then
//! reducing each of those that are kept: 10 % of a core continuously for a 720p
//! clip at 30 frames per second. The copy already has the size and the frame
//! rate of the display and is decoded for 1 to 2 % of a core.
//!
//! It is prepared only once, at low priority, while the original plays. The
//! player switches to it at the end of a loop: nothing jumps on screen. It is a
//! cache: when missing, unreadable or erased, the original replaces it.
use crate::{media::MediaInfo, video_loader::Decoder};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub const MAX_WIDTH: u32 = 1024;
pub const MAX_HEIGHT: u32 = 576;
/// A clip at 30 frames per second loses one frame out of three; at 12, it lost
/// three out of five and the movement looked jerky.
pub const FPS: u32 = 20;
/// Generous bitrate for this size: no visible loss under the veil.
const KBPS: u64 = 8_000;
/// Beyond this, the copy would weigh too much on the disk: the original is
/// still played.
const MAX_BYTES: u64 = 120 * 1024 * 1024;
/// The startup of Sion and the tries of backgrounds go first.
const DELAY: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 20_000 });
/// Area below which the original is already decoded for almost nothing.
const SMALL: u32 = if cfg!(test) { 160 * 90 } else { 480 * 360 };
const KEPT: usize = 8;
/// To change with the size, the frame rate or the codec: the copies of another
/// version are no longer used and are erased.
const SUFFIX: &str = "-v2.mp4";

/// Location of the copy. The size and the date of the original are part of it:
/// a replaced file never reuses the old copy.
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

/// Largest side of the copy, or `None` when it would bring nothing: unknown
/// duration, small video, or clip too long for the disk.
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

/// Prepares the copy; `None` when it is useless, refused or interrupted.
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

/// Keeps the most recent copies of this version: changing the background often
/// does not fill the disk.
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

/// This thread and those the encoder creates from it give way to everything
/// else on the processor.
fn lower_priority() {
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn gettid() -> i32;
            fn setpriority(which: i32, who: u32, priority: i32) -> i32;
        }
        const PRIO_PROCESS: i32 = 0;
        // SAFETY: only changes the priority of the current thread (`who` = its
        // number).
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
        // Portrait: the height decides.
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

    /// The copy can be played, at the size and frame rate of the background.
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
