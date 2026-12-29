//! Material shared by the tests and by the debug-only preview.

/// 16-bit PCM WAV file. `sample` gives the value (-1 to 1) of one channel at a
/// time in seconds.
pub(crate) fn wav(
    rate: u32,
    channels: u16,
    seconds: f64,
    sample: impl Fn(f64, u16) -> f64,
) -> Vec<u8> {
    let frames = (f64::from(rate) * seconds).round() as u32;
    let data = frames * u32::from(channels) * 2;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&channels.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    bytes.extend_from_slice(&(channels * 2).to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for frame in 0..frames {
        let time = f64::from(frame) / f64::from(rate);
        for channel in 0..channels {
            let value = (sample(time, channel) * 32_767.) as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

/// Sine of `amplitude`, for a file that really sounds.
pub(crate) fn tone(frequency: f64, amplitude: f64, time: f64) -> f64 {
    amplitude * (std::f64::consts::TAU * frequency * time).sin()
}

#[cfg(test)]
mod for_tests {
    use crate::backend::{Backend, Event};
    use crate::config::Preferences;
    use std::path::Path;
    use std::sync::Arc;

    type Started = (Arc<Backend>, async_channel::Receiver<Event>);

    /// A signed-out backend in `directory`, away from the system keyring and
    /// from the global shortcuts.
    pub(crate) fn backend(directory: &Path) -> Started {
        let preferences = Preferences {
            global_shortcuts: false,
            ..Default::default()
        };
        backend_with(directory, &preferences)
    }

    pub(crate) fn backend_with(directory: &Path, preferences: &Preferences) -> Started {
        let vault = Arc::new(sion_matrix::CoffreMemoire::refusant());
        Backend::with_vault(directory.into(), preferences, vault).unwrap()
    }

    /// A fake yt-dlp serving `media` (one path for each kind), and the journal
    /// of its calls.
    #[cfg(unix)]
    pub(crate) fn fake_downloader(
        directory: &Path,
        mut media: serde_json::Value,
    ) -> (std::path::PathBuf, std::path::PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let program = directory.join("yt-dlp.py");
        let calls = directory.join("calls.jsonl");
        std::fs::write(
            &program,
            include_str!("../../build-scripts/fixtures/chat-video-ytdlp.py"),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
        media["log"] = calls.to_str().unwrap().into();
        std::fs::write(program.with_extension("json"), media.to_string()).unwrap();
        (program, calls)
    }

    /// Sound and video samples of `crates/sion-video`.
    pub(crate) fn video_fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/sion-video/tests/fixtures")
            .join(name)
    }
}
#[cfg(test)]
pub(crate) use for_tests::*;
