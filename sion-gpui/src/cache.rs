//! Only downloaded playback media is disposable. Matrix/crypto, models,
//! backgrounds, cues, logs and working import files live outside this target.
use anyhow::{Context, Result};
use std::{fs, path::Path};

pub fn purge_media(directory: &Path) -> Result<()> {
    let cache = directory.join("cache");
    let media = cache.join("media");
    for path in [&cache, &media] {
        match fs::symlink_metadata(path) {
            Ok(meta) => anyhow::ensure!(
                meta.is_dir() && !meta.file_type().is_symlink(),
                "Cache directory is not an ordinary directory"
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        }
    }
    // Detach first; a future playback request cannot observe a partial purge.
    let retired = cache.join(format!(".purge-{}", uuid::Uuid::new_v4()));
    fs::rename(&media, &retired).context("Cannot detach media cache")?;
    if let Err(error) = fs::create_dir(&media) {
        let _ = fs::rename(&retired, &media);
        return Err(error.into());
    }
    // remove_dir_all does not follow symlinks within the detached directory.
    fs::remove_dir_all(retired)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn purge_removes_only_playback_media_and_preserves_profile_and_imports() {
        let directory = tempfile::tempdir().unwrap();
        for path in [
            "cache/media/a/video.mp4",
            "cache/imports/clip.mp4",
            "matrix/session",
            "models/large.bin",
            "backgrounds/a",
            "voice-cues/a",
            "preferences.json",
        ] {
            let path = directory.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"keep").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            directory.path().join("matrix"),
            directory.path().join("cache/media/link"),
        )
        .unwrap();
        purge_media(directory.path()).unwrap();
        assert_eq!(
            fs::read_dir(directory.path().join("cache/media"))
                .unwrap()
                .count(),
            0
        );
        for path in [
            "cache/imports/clip.mp4",
            "matrix/session",
            "models/large.bin",
            "backgrounds/a",
            "voice-cues/a",
            "preferences.json",
        ] {
            assert_eq!(fs::read(directory.path().join(path)).unwrap(), b"keep");
        }
        purge_media(directory.path()).unwrap();
    }
    #[cfg(unix)]
    #[test]
    fn purge_refuses_a_cache_redirected_to_another_directory() {
        let directory = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        fs::write(other.path().join("precious"), b"keep").unwrap();
        std::os::unix::fs::symlink(other.path(), directory.path().join("cache")).unwrap();
        assert!(purge_media(directory.path()).is_err());
        assert!(other.path().join("precious").exists());
    }
}
