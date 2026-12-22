//! `yt-dlp` downloads without a single ffmpeg option.
//!
//! The client used to ask yt-dlp to merge and cut with the external program.
//! Without it, yt-dlp downloads the streams as files on disk (a combined format
//! when the host offers one, otherwise one video-only and one audio-only
//! download), and `sion_video_remux_v1` joins and cuts them. The files really
//! written are discovered by scanning the work directory: yt-dlp can exit 0
//! while printing a merged path that does not exist, so neither the exit code
//! nor an `after_move` marker is trusted.
use crate::i18n::t;
use anyhow::{Context, Result};
use sion_inference::MediaJob;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

pub(crate) use crate::video_browser::{Browser, BrowserAccess};

pub type PercentCallback = Arc<dyn Fn(u64) + Send + Sync>;

pub struct Streams {
    pub video: PathBuf,
    /// `None` when the video carries its own audio, or when the source is
    /// silent (no audio track anywhere).
    pub audio: Option<PathBuf>,
}

struct Percent {
    pending: Vec<u8>,
    last: Option<u64>,
    send: PercentCallback,
}

impl Percent {
    fn chunk(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte == b'\n' || byte == b'\r' {
                let text = String::from_utf8_lossy(&self.pending);
                if let Some(value) = text
                    .strip_prefix("SION_PROGRESS:")
                    .and_then(|value| serde_json::from_str::<serde_json::Value>(value).ok())
                {
                    let total = value["total"]
                        .as_f64()
                        .filter(|total| *total > 0.)
                        .or_else(|| value["estimate"].as_f64().filter(|total| *total > 0.));
                    if let (Some(done), Some(total)) = (value["bytes"].as_f64(), total) {
                        let percent = ((done / total).clamp(0., 1.) * 100.).floor() as u64;
                        if self.last != Some(percent) {
                            self.last = Some(percent);
                            (self.send)(percent);
                        }
                    }
                }
                self.pending.clear();
            } else if self.pending.len() < 16 * 1024 {
                self.pending.push(byte);
            }
        }
    }
}

fn stream_command(
    executable: &str,
    url: &str,
    format: &str,
    output: &Path,
    max_size: &str,
    progress: bool,
    browser: Option<&BrowserAccess>,
) -> std::process::Command {
    let mut command = crate::hidden_command(executable);
    command.args(["--ignore-config"]);
    // Uniquement sur relance explicitement consentie. Les arguments restent
    // avant `--` et `-o`, donc la valeur ne peut jamais être lue comme une
    // option ou comme l'URL.
    if let Some(browser) = browser {
        command.args(browser.arguments());
    }
    command.args([
        "--no-playlist",
        "--playlist-items",
        "1",
        "--no-simulate",
        "--no-warnings",
        "--socket-timeout",
        "20",
        "--retries",
        "3",
        "--max-filesize",
        max_size,
        // HLS must stay in yt-dlp's native downloader: the ffmpeg downloader
        // would reintroduce the external program.
        "--hls-prefer-native",
        "--force-overwrites",
        "-S",
        crate::chat_video::formats::TRI_FORMATS,
        "-f",
        format,
    ]);
    if progress {
        command.args([
            "--progress",
            "--newline",
            "--progress-template",
            "download:SION_PROGRESS:{\"bytes\":%(progress.downloaded_bytes)j,\"total\":%(progress.total_bytes)j,\"estimate\":%(progress.total_bytes_estimate)j}",
        ]);
    } else {
        command.args(["--no-progress", "--quiet"]);
    }
    command.arg("-o").arg(output);
    command.arg("--").arg(url);
    command
}

fn run(
    job: &MediaJob,
    mut command: std::process::Command,
    progress: Option<PercentCallback>,
    browser: Option<&BrowserAccess>,
) -> Result<()> {
    let output = match progress {
        Some(send) => {
            let mut percent = Percent {
                pending: Vec::new(),
                last: None,
                send,
            };
            job.run_observed(
                &mut command,
                Duration::from_secs(1800),
                4 * 1024 * 1024,
                move |bytes| percent.chunk(bytes),
            )
        }
        None => job.run(
            &mut command,
            Duration::from_secs(1800),
            4 * 1024 * 1024,
        ),
    }
    // An `os error 2` alone does not say which tool is missing: name it.
    .map_err(|message| anyhow::anyhow!("yt-dlp : {message}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        // Une relance navigateur ne rend jamais le stderr brut : il peut
        // contenir des chemins, des noms de profil ou des valeurs de cookies.
        if let Some(access) = browser {
            anyhow::bail!("{}", crate::video_browser::failure_message(&stderr, access));
        }
        anyhow::bail!(
            "yt-dlp ({}) : {}",
            output.status.code().unwrap_or(-1),
            stderr.chars().take(2000).collect::<String>()
        );
    }
    Ok(())
}

/// The file yt-dlp actually wrote for `prefix` (`video.` / `audio.`), ignoring
/// partial downloads. A merged path printed by yt-dlp may not exist.
fn written(work: &Path, prefix: &str) -> Result<PathBuf> {
    let mut best: Option<(u64, PathBuf)> = None;
    for entry in std::fs::read_dir(work)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(prefix) || name.ends_with(".part") || name.ends_with(".ytdl") {
            continue;
        }
        let metadata = entry.metadata()?;
        if !metadata.is_file() || metadata.len() == 0 {
            continue;
        }
        if best.as_ref().is_none_or(|(size, _)| metadata.len() > *size) {
            best = Some((metadata.len(), entry.path()));
        }
    }
    best.map(|(_, path)| path).with_context(|| t("gpui.videoNoFile"))
}

fn has_audio(path: &Path) -> Result<bool> {
    let module = crate::video_loader::available()
        .context(t("gpui.ui.native_video_module_required"))?;
    Ok(module
        .info(path)
        .with_context(|| t("gpui.videoNoFile"))?
        .audio
        != 0)
}

/// A silent video is a valid source; a file with neither stream is not.
fn has_video(path: &Path) -> Result<bool> {
    let module = crate::video_loader::available()
        .context(t("gpui.ui.native_video_module_required"))?;
    let info = module.info(path).with_context(|| t("gpui.videoNoFile"))?;
    Ok(info.width != 0 && info.height != 0)
}

/// Downloads a video (combined when the host has one, else video + audio).
/// `height == 0` keeps the original resolution.
pub fn media(
    job: &MediaJob,
    executable: &str,
    address: &str,
    work: &Path,
    max_size: &str,
    height: u32,
    progress: Option<PercentCallback>,
) -> Result<Streams> {
    media_with(
        job, executable, address, work, max_size, height, progress, None,
    )
}

/// Identique à [`media`], avec une source de cookies explicitement choisie
/// pour cette tentative. Les deux sous-processus (vidéo puis audio) reçoivent
/// exactement la même sélection.
pub(crate) fn media_with(
    job: &MediaJob,
    executable: &str,
    address: &str,
    work: &Path,
    max_size: &str,
    height: u32,
    progress: Option<PercentCallback>,
    browser: Option<&BrowserAccess>,
) -> Result<Streams> {
    let video_format = if height == 0 {
        "b/bv*".to_owned()
    } else {
        // Combined formats win: one download, no join. YouTube only exposes
        // separate DASH streams, where the second alternative matches.
        format!("b[height<={height}]/bv*[height<={height}]")
    };
    run(
        job,
        stream_command(
            executable,
            address,
            &video_format,
            &work.join("video.%(ext)s"),
            max_size,
            progress.is_some(),
            browser,
        ),
        progress.clone(),
        browser,
    )?;
    let video = written(work, "video.")?;
    anyhow::ensure!(
        has_video(&video)?,
        "{}",
        t("gpui.ui.no_audio_or_video_track_in_this_file")
    );
    if has_audio(&video)? {
        return Ok(Streams {
            video,
            audio: None,
        });
    }
    job.ensure_active().map_err(anyhow::Error::msg)?;
    run(
        job,
        stream_command(
            executable,
            address,
            "ba/b",
            &work.join("audio.%(ext)s"),
            max_size,
            progress.is_some(),
            browser,
        ),
        progress,
        browser,
    )?;
    let audio = written(work, "audio.")?;
    if !has_audio(&audio)? {
        // Vidéo muette : `ba/b` a réécrit la même vidéo sans audio, parité
        // Tauri où `bv*+ba/b` retombe sur `b`. Aucune piste à joindre.
        let _ = std::fs::remove_file(&audio);
        return Ok(Streams {
            video,
            audio: None,
        });
    }
    Ok(Streams {
        video,
        audio: Some(audio),
    })
}

/// Downloads the best audio stream only (soundboard imports).
pub fn audio(
    job: &MediaJob,
    executable: &str,
    address: &str,
    work: &Path,
    max_size: &str,
    progress: Option<PercentCallback>,
) -> Result<PathBuf> {
    audio_with(job, executable, address, work, max_size, progress, None)
}

/// Like [`audio`], with an explicitly consented browser (Instagram).
pub(crate) fn audio_with(
    job: &MediaJob,
    executable: &str,
    address: &str,
    work: &Path,
    max_size: &str,
    progress: Option<PercentCallback>,
    browser: Option<&BrowserAccess>,
) -> Result<PathBuf> {
    run(
        job,
        stream_command(
            executable,
            address,
            "ba/b",
            &work.join("audio.%(ext)s"),
            max_size,
            progress.is_some(),
            browser,
        ),
        progress,
        browser,
    )?;
    let audio = written(work, "audio.")?;
    anyhow::ensure!(
        has_audio(&audio)?,
        "{}",
        t("gpui.ui.no_audio_or_video_track_in_this_file")
    );
    Ok(audio)
}

/// Message d'erreur yt-dlp lisible : la première ligne `ERROR:`, sans son
/// préfixe d'extracteur ni les conseils destinés aux développeurs (FAQ,
/// rapport de bogue, `yt-dlp -U`) que l'interface remplace par ses actions.
pub(crate) fn readable_error(stderr: &str) -> String {
    let line = stderr
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("ERROR:"))
        .or_else(|| stderr.lines().map(str::trim).find(|line| !line.is_empty()))
        .unwrap_or_default();
    let mut message = line.trim_start_matches("ERROR:").trim();
    // « [Instagram] DdUOy2HRo4L: … » : l'extracteur et l'identifiant.
    if message.starts_with('[') {
        if let Some((_, rest)) = message.split_once("]") {
            message = rest.trim_start();
            if let Some((head, rest)) = message.split_once(": ") {
                if !head.contains(' ') {
                    message = rest;
                }
            }
        }
    }
    let mut end = message.len();
    for marker in [
        " Check if ",
        " If it is not",
        " See https://",
        " See  https://",
        " please report",
        " Please report",
        " Confirm you are on",
        "; please report",
    ] {
        if let Some(index) = message.find(marker) {
            end = end.min(index);
        }
    }
    let message = message[..end].trim();
    if message.chars().count() > 240 {
        format!("{}…", message.chars().take(240).collect::<String>())
    } else {
        message.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable_error_keeps_the_cause_without_developer_advice() {
        let instagram = "ERROR: [Instagram] DdUOy2HRo4L: Instagram sent an empty media response. Check if this post is accessible in your browser without being logged-in. If it is not, then use --cookies-from-browser or --cookies for the authentication. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies. Otherwise, if the post is accessible in browser without being logged-in, please report this issue on  https://github.com/yt-dlp/yt-dlp/issues?q= , filling out the appropriate issue template. Confirm you are on the latest version using  yt-dlp -U";
        assert_eq!(readable_error(instagram), "Instagram sent an empty media response.");
        assert_eq!(
            readable_error("WARNING: x\nERROR: [youtube] abc123: Video unavailable. This video is private"),
            "Video unavailable. This video is private"
        );
        assert_eq!(readable_error("ERROR: Unsupported URL: https://example.com/"), "Unsupported URL: https://example.com/");
    }

    fn arguments(command: &std::process::Command) -> Vec<String> {
        command
            .get_args()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn authenticated_options_reach_both_streams_before_the_url() {
        let browser = BrowserAccess::new(crate::video_browser::Site::Instagram, Browser::Vivaldi, Some("Profil 1")).unwrap();
        for output in ["video.%(ext)s", "audio.%(ext)s"] {
            let command = stream_command(
                "yt-dlp",
                "https://www.instagram.com/reel/Abc/",
                "b/bv*",
                Path::new(output),
                "2G",
                false,
                Some(&browser),
            );
            let arguments = arguments(&command);
            let source = arguments
                .iter()
                .position(|argument| argument == "--cookies-from-browser")
                .unwrap_or_else(|| panic!("option absente : {arguments:?}"));
            assert_eq!(arguments[source + 1], "vivaldi:Profil 1");
            assert!(arguments.iter().any(|argument| argument == "--no-cache-dir"));
            let end = arguments
                .iter()
                .position(|argument| argument == "--")
                .expect("séparateur --");
            assert!(source < end, "{arguments:?}");
            assert_eq!(arguments[end + 1], "https://www.instagram.com/reel/Abc/");
            assert_eq!(arguments[0], "--ignore-config");
            assert!(!arguments.iter().any(|argument| argument == "--cookies"));
            assert!(!arguments
                .iter()
                .any(|argument| argument == "--write-info-json"));
        }
    }

    #[test]
    fn anonymous_commands_never_ask_for_browser_cookies() {
        let command = stream_command(
            "yt-dlp",
            "https://sion.test/video",
            "b/bv*",
            Path::new("video.%(ext)s"),
            "2G",
            false,
            None,
        );
        let arguments = arguments(&command);
        for forbidden in ["--cookies-from-browser", "--no-cache-dir", "--cookies"] {
            assert!(
                !arguments.iter().any(|argument| argument == forbidden),
                "{forbidden} dans {arguments:?}"
            );
        }
    }
}
