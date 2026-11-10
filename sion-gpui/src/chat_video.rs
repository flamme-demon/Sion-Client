//! Chat URL imports keep paths on disk and use the same owned, cancellable
//! process tree as board imports. Playback never uses this import job.
use crate::{
    backend::{Backend, Event},
    composer::DraftFile,
    i18n::t,
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sion_inference::MediaJob;
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Duration,
};

#[allow(dead_code)]
#[path = "../../src-tauri/src/encodage_av1.rs"]
mod encoding;
#[path = "../../src-tauri/src/video_import_formats.rs"]
mod formats;

#[derive(Clone)]
pub enum Step {
    Detect,
    Install,
    Probe {
        url: String,
    },
    Download {
        url: String,
        height: u32,
        range: Option<(f64, f64)>,
        title: String,
        duration: f64,
    },
}
pub enum Imported {
    Ready { installed: bool, limit: u64 },
    Info(Info),
    File(OwnedVideo),
}

/// Dropping a cancelled or unclaimed result removes its private staged file.
/// Only the composer may take ownership after checking room/account/request.
pub struct OwnedVideo {
    file: DraftFile,
    keep: bool,
}
impl OwnedVideo {
    pub fn adopt(mut self) -> DraftFile {
        self.keep = true;
        self.file.clone()
    }
}
impl Drop for OwnedVideo {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.file.path);
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Format {
    pub height: u32,
    pub codec: String,
    pub ext: String,
    pub size: u64,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Info {
    pub title: String,
    pub duration: f64,
    pub options: Vec<Format>,
}
impl Info {
    pub fn preferred(&self, limit: u64) -> Option<u32> {
        self.options
            .iter()
            .rev()
            .find(|f| f.size > 0 && f.size <= limit)
            .or_else(|| self.options.last())
            .map(|f| f.height)
    }
    pub fn range(&self, start: &str, end: &str) -> Result<Option<(f64, f64)>> {
        if self.duration <= 300. {
            return Ok(None);
        }
        let range = crate::imports::range(start, end, self.duration)
            .map_err(|_| anyhow::anyhow!(t("extVideo.rangeRequired")))?;
        anyhow::ensure!(range.1 <= self.duration, "{}", t("extVideo.rangeRequired"));
        Ok(Some(range))
    }
}

fn url(value: &str) -> Result<String> {
    let url = reqwest::Url::parse(value.trim()).context(t("gpui.invalidVideoUrl"))?;
    anyhow::ensure!(
        matches!(url.scheme(), "http" | "https") && url.host_str().is_some(),
        "{}",
        t("gpui.invalidVideoUrl")
    );
    Ok(url.to_string())
}
fn checked(output: Output) -> Result<Vec<u8>> {
    anyhow::ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(2000)
            .collect::<String>()
    );
    Ok(output.stdout)
}
fn run(job: &MediaJob, command: &mut Command, seconds: u64, cap: usize) -> Result<Vec<u8>> {
    checked(
        job.run(command, Duration::from_secs(seconds), cap)
            .map_err(anyhow::Error::msg)?,
    )
}

/// A template line may arrive split across pipe reads. Keep a bounded partial
/// line, ignore diagnostic lines, and publish at most one event per percent.
struct Progress {
    pending: Vec<u8>,
    phase: &'static str,
    duration: f64,
    last: Option<u64>,
    send: Box<dyn FnMut(u64) + Send>,
}
impl Progress {
    fn new(phase: &'static str, duration: f64, send: impl FnMut(u64) + Send + 'static) -> Self {
        Self {
            pending: Vec::new(),
            phase,
            duration,
            last: None,
            send: Box::new(send),
        }
    }
    fn chunk(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte == b'\n' || byte == b'\r' {
                let text = String::from_utf8_lossy(&self.pending);
                let ratio = if self.phase == "download" {
                    text.strip_prefix("SION_PROGRESS:")
                        .and_then(|s| serde_json::from_str::<Value>(s).ok())
                        .and_then(|v| {
                            let total = v["total"]
                                .as_f64()
                                .filter(|v| *v > 0.)
                                .or_else(|| v["estimate"].as_f64().filter(|v| *v > 0.))?;
                            Some(v["bytes"].as_f64()? / total)
                        })
                } else {
                    text.strip_prefix("out_time_us=")
                        .and_then(|v| v.parse::<f64>().ok())
                        .filter(|_| self.duration > 0.)
                        .map(|v| v / 1_000_000. / self.duration)
                };
                if let Some(percent) = ratio
                    .filter(|v| v.is_finite())
                    .map(|v| (v.clamp(0., 1.) * 100.).floor() as u64)
                {
                    if self.last != Some(percent) {
                        (self.send)(percent);
                        self.last = Some(percent);
                    }
                }
                self.pending.clear();
            } else if self.pending.len() < 16 * 1024 {
                self.pending.push(byte);
            }
        }
    }
}

fn probe(job: &MediaJob, address: &str, executable: &str) -> Result<Info> {
    let bytes = run(
        job,
        crate::hidden_command(executable)
            .args([
                "--ignore-config",
                "--dump-json",
                "--no-playlist",
                "--playlist-items",
                "1",
                "--no-warnings",
                "--socket-timeout",
                "20",
                "-S",
                formats::TRI_FORMATS,
                "--",
            ])
            .arg(url(address)?),
        60,
        8 * 1024 * 1024,
    )?;
    let line = bytes
        .split(|b| *b == b'\n')
        .find(|line| line.first() == Some(&b'{'))
        .context(t("gpui.videoFormatsUnavailable"))?;
    let metadata: Value = serde_json::from_slice(line)?;
    let info: Info = serde_json::from_value(formats::resume(&metadata))?;
    anyhow::ensure!(
        !info.options.is_empty(),
        "{}",
        t("gpui.videoFormatsUnavailable")
    );
    Ok(info)
}

fn convert(
    job: &MediaJob,
    source: &Path,
    work: &Path,
    limit: u64,
    ffmpeg: &str,
    progress: impl Fn(&'static str, u64) + Send + Sync + Clone + 'static,
) -> Result<PathBuf> {
    let bytes = run(
        job,
        crate::hidden_command("ffprobe")
            .args([
                "-v",
                "error",
                "-show_format",
                "-show_streams",
                "-of",
                "json",
            ])
            .arg(source),
        20,
        1024 * 1024,
    )?;
    let metadata: Value = serde_json::from_slice(&bytes)?;
    let duration = metadata["format"]["duration"]
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.)
        .context(t("gpui.ui.the_duration_of_this_media_is_unavailable"))?;
    let stream = metadata["streams"]
        .as_array()
        .and_then(|s| s.iter().find(|s| s["codec_type"] == "video"))
        .context(t("gpui.videoFormatsUnavailable"))?;
    let side = stream["width"]
        .as_u64()
        .unwrap_or(720)
        .min(stream["height"].as_u64().unwrap_or(720)) as u32;
    // Reserve room for audio, the container and bitrate variation. Verify the
    // actual output after each attempt; never truncate a file to meet the cap.
    let audio = if limit as f64 * 8. / duration > 256_000. {
        96
    } else {
        32
    };
    let budget = ((limit as f64 * 8. * 0.86 / duration / 1000.) as u64)
        .saturating_sub(audio)
        .max(24)
        .min(encoding::debit_selon_resolution(side));
    let listing = run(
        job,
        crate::hidden_command(ffmpeg).args(["-hide_banner", "-encoders"]),
        10,
        1024 * 1024,
    )?;
    let listing = String::from_utf8_lossy(&listing);
    let mut hardware = Vec::new();
    if !cfg!(test) && std::env::var_os("SION_GPUI_HEADLESS").is_none() {
        for encoder in encoding::candidats_materiels(ffmpeg, &listing) {
            job.ensure_active().map_err(anyhow::Error::msg)?;
            if run(
                job,
                crate::hidden_command(ffmpeg)
                    .args(["-hide_banner", "-loglevel", "error", "-threads", "4"])
                    .args(encoder.arguments_essai()),
                5,
                1024,
            )
            .is_ok()
            {
                hardware.push(encoder);
                break;
            }
        }
    }
    let target = work.join("converted.mp4");
    let tail: Vec<String> = [
        "-map",
        "0:v:0",
        "-map",
        "0:a:0?",
        "-c:a",
        "aac",
        "-b:a",
        &format!("{audio}k"),
        "-movflags",
        "+faststart",
        "-threads",
        "4",
        "-progress",
        "pipe:1",
        "-nostats",
    ]
    .into_iter()
    .map(str::to_owned)
    .chain(std::iter::once(target.to_string_lossy().into_owned()))
    .collect();
    for bitrate in [budget, budget * 2 / 3] {
        for candidate in encoding::tentatives_avec_materiels(
            ffmpeg,
            &source.to_string_lossy(),
            bitrate.max(24),
            &tail,
            &hardware,
        ) {
            if !listing
                .lines()
                .any(|l| l.split_whitespace().nth(1) == Some(candidate.nom.as_str()))
            {
                continue;
            }
            job.ensure_active().map_err(anyhow::Error::msg)?;
            progress("convert", 0);
            let send = progress.clone();
            let mut observer = Progress::new("convert", duration, move |p| send("convert", p));
            let mut arguments = candidate.arguments;
            if candidate.nom == "libsvtav1" {
                let output = arguments.pop().context("Missing encoder output")?;
                arguments.extend(["-svtav1-params".into(), "lp=4".into(), output]);
            }
            let mut command = crate::hidden_command(&candidate.ffmpeg);
            command
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-threads",
                    "4",
                    "-filter_threads",
                    "1",
                ])
                .args(arguments);
            let result = job.run_observed(
                &mut command,
                Duration::from_secs(1800),
                4 * 1024 * 1024,
                move |b| observer.chunk(b),
            );
            job.ensure_active().map_err(anyhow::Error::msg)?;
            if result.is_ok_and(|o| o.status.success())
                && std::fs::metadata(&target).is_ok_and(|m| m.len() > 0 && m.len() <= limit)
            {
                progress("convert", 100);
                return Ok(target);
            }
            let _ = std::fs::remove_file(&target);
        }
    }
    anyhow::bail!(t("gpui.videoCannotFit"))
}

fn download(
    job: &MediaJob,
    directory: &Path,
    owner: String,
    step: Step,
    limit: u64,
    executable: &str,
    ffmpeg: &str,
    progress: impl Fn(&'static str, u64) + Send + Sync + Clone + 'static,
) -> Result<OwnedVideo> {
    let Step::Download {
        url: address,
        height,
        range,
        title,
        duration,
    } = step
    else {
        unreachable!()
    };
    anyhow::ensure!(
        duration.is_finite() && duration >= 0.,
        "{}",
        t("extVideo.rangeRequired")
    );
    if duration > 300. {
        anyhow::ensure!(range.is_some(), "{}", t("extVideo.rangeRequired"));
    }
    if let Some((start, end)) = range {
        anyhow::ensure!(
            start.is_finite()
                && end.is_finite()
                && start >= 0.
                && end > start
                && (duration == 0. || end <= duration),
            "{}",
            t("extVideo.rangeRequired")
        );
    }
    crate::composer_backend::checked_draft_directory(directory)?;
    let drafts = directory.join("drafts");
    std::fs::create_dir_all(&drafts)?;
    let work = tempfile::Builder::new()
        .prefix("video-import-")
        .tempdir_in(&drafts)?;
    let mut command = crate::hidden_command(executable);
    command.args(["--ignore-config", "--no-playlist", "--playlist-items", "1", "--no-warnings", "--no-simulate", "--quiet", "--progress", "--newline", "--progress-delta", "0.5", "--socket-timeout", "20", "--retries", "3", "--max-filesize", "2G", "--merge-output-format", "mkv", "-S", formats::TRI_FORMATS, "-f"])
        .arg(if height == 0 { "bv*+ba/b".into() } else { format!("bv*[height<={height}]+ba/b[height<={height}]") })
        .args(["--ffmpeg-location", ffmpeg, "--progress-template", "download:SION_PROGRESS:{\"bytes\":%(progress.downloaded_bytes)j,\"total\":%(progress.total_bytes)j,\"estimate\":%(progress.total_bytes_estimate)j}", "--print", "after_move:SION_FILE:%(filepath)j", "-o"])
        .arg(work.path().join("source.%(ext)s"));
    if let Some((start, end)) = range {
        command.args([
            "--download-sections",
            &format!("*{start}-{end}"),
            "--force-keyframes-at-cuts",
        ]);
    }
    command.args([
        "--downloader-args",
        "ffmpeg_i:-threads 4",
        "--downloader-args",
        "ffmpeg_o:-threads 4 -filter_threads 1",
        "--postprocessor-args",
        "ffmpeg_i:-threads 4",
        "--postprocessor-args",
        "ffmpeg_o:-threads 4 -filter_threads 1",
    ]);
    command.arg("--").arg(url(&address)?);
    progress("download", 0);
    let send = progress.clone();
    let mut observer = Progress::new("download", 0., move |p| send("download", p));
    let bytes = checked(
        job.run_observed(
            &mut command,
            Duration::from_secs(1800),
            4 * 1024 * 1024,
            move |b| observer.chunk(b),
        )
        .map_err(anyhow::Error::msg)?,
    )?;
    job.ensure_active().map_err(anyhow::Error::msg)?;
    let source: PathBuf = String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(|l| l.strip_prefix("SION_FILE:"))
        .last()
        .and_then(|s| serde_json::from_str(s).ok())
        .context(t("gpui.videoNoFile"))?;
    let metadata = std::fs::symlink_metadata(&source)?;
    anyhow::ensure!(
        metadata.is_file()
            && !metadata.file_type().is_symlink()
            && source.parent().and_then(|p| p.canonicalize().ok())
                == Some(work.path().canonicalize()?),
        "{}",
        t("gpui.videoNoFile")
    );
    let source = if metadata.len() > limit {
        convert(job, &source, work.path(), limit, ffmpeg, progress.clone())?
    } else {
        source
    };
    let metadata = std::fs::metadata(&source)?;
    anyhow::ensure!(
        metadata.len() > 0 && metadata.len() <= limit,
        "{}",
        t("gpui.videoCannotFit")
    );
    let ext = source
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| s.len() <= 8 && s.chars().all(|c| c.is_ascii_alphanumeric()))
        .context(t("gpui.videoNoFile"))?;
    let id = uuid::Uuid::new_v4().to_string();
    let destination = drafts.join(format!("{id}.{ext}"));
    let mut file = DraftFile::placeholder(owner, destination.clone());
    file.id = id;
    file.owned = true;
    let title: String = title
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\'))
        .take(160)
        .collect();
    file.name = format!(
        "{}.{}",
        if title.trim().is_empty() {
            t("extVideo.original").to_owned()
        } else {
            title
        },
        ext
    );
    file.size = metadata.len();
    file.modified_ns = crate::composer::modified(&metadata);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&source, &destination)?;
    let owned = OwnedVideo { file, keep: false };
    job.ensure_active().map_err(anyhow::Error::msg)?;
    progress("download", 100);
    Ok(owned)
}

impl Backend {
    pub(crate) fn cancel_chat_videos(&self) {
        let mut pending = self
            .chat_video_cancellations
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        for (id, _) in pending.drain() {
            sion_inference::cancel_media(format!("gpui-chat-video-{id}"));
        }
    }
    pub(crate) async fn chat_video(&self, id: u64, owner: String, step: Step) -> Result<()> {
        let limit = self.draft_limit().await;
        let result: Result<Imported> = async {
            if matches!(step, Step::Install) {
                let tx = self.events.clone();
                crate::tools::install_ytdlp(&self.directory, move |percent| {
                    let _ = tx.try_send(Event::ChatVideoProgress {
                        id,
                        phase: "install",
                        percent,
                    });
                })
                .await?;
                return Ok(Imported::Ready {
                    installed: true,
                    limit,
                });
            }
            if matches!(step, Step::Detect) {
                // A five-second version check must remain available while a
                // board import owns the media slot (or finishes cancellation).
                let executable = crate::tools::resolve("yt-dlp");
                let installed = tokio::task::spawn_blocking(move || {
                    sion_inference::decode_media(
                        crate::hidden_command(executable).arg("--version"),
                        Duration::from_secs(5),
                        4096,
                    )
                    .is_ok_and(|output| output.status.success())
                })
                .await?;
                return Ok(Imported::Ready { installed, limit });
            }
            let job =
                MediaJob::reserve(format!("gpui-chat-video-{id}")).map_err(anyhow::Error::msg)?;
            let directory = self.directory.clone();
            let tx = self.events.clone();
            let executable = crate::tools::resolve("yt-dlp");
            let ffmpeg = crate::tools::resolve("ffmpeg");
            tokio::task::spawn_blocking(move || match step {
                Step::Detect => unreachable!(),
                Step::Probe { url } => probe(&job, &url, &executable).map(Imported::Info),
                step @ Step::Download { .. } => download(
                    &job,
                    &directory,
                    owner,
                    step,
                    limit,
                    &executable,
                    &ffmpeg,
                    move |phase, percent| {
                        let _ = tx.try_send(Event::ChatVideoProgress { id, phase, percent });
                    },
                )
                .map(Imported::File),
                Step::Install => unreachable!(),
            })
            .await?
        }
        .await;
        self.events
            .send(Event::ChatVideo {
                id,
                result: result.map_err(|e| e.to_string()),
            })
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oversized_video_is_encoded_to_a_valid_bounded_file_using_its_actual_duration() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.mkv");
        let job = MediaJob::reserve("chat-video-compress-test".into()).unwrap();
        run(
            &job,
            crate::hidden_command("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-nostdin",
                    "-threads",
                    "1",
                    "-filter_threads",
                    "1",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=256x128:rate=12",
                    "-t",
                    "4",
                    "-an",
                    "-c:v",
                    "ffv1",
                    "-threads",
                    "1",
                    "-y",
                ])
                .arg(&source),
            30,
            4096,
        )
        .unwrap();
        let original_size = std::fs::metadata(&source).unwrap().len();
        let limit = 48 * 1024;
        assert!(original_size > limit);
        let output = convert(&job, &source, directory.path(), limit, "ffmpeg", |_, _| {}).unwrap();
        assert!(std::fs::metadata(&output).unwrap().len() <= limit);
        assert_eq!(std::fs::metadata(&source).unwrap().len(), original_size);
        let bytes = run(
            &job,
            crate::hidden_command("ffprobe")
                .args([
                    "-v",
                    "error",
                    "-show_format",
                    "-show_streams",
                    "-of",
                    "json",
                ])
                .arg(&output),
            10,
            65536,
        )
        .unwrap();
        let metadata: Value = serde_json::from_slice(&bytes).unwrap();
        let duration = metadata["format"]["duration"]
            .as_str()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!((3.9..4.1).contains(&duration));
        assert_eq!(metadata["streams"][0]["width"], 256);
        assert_eq!(metadata["streams"][0]["height"], 128);
    }
    #[test]
    fn ranges_formats_and_fragmented_progress_preserve_unknowns_and_reject_invalid_times() {
        let info = Info {
            title: "Longue vidéo".into(),
            duration: 900.,
            options: vec![
                Format {
                    height: 360,
                    size: 1000,
                    codec: "H.264".into(),
                    ext: "mp4".into(),
                },
                Format {
                    height: 720,
                    size: 2000,
                    codec: "VP9".into(),
                    ext: "webm".into(),
                },
                Format {
                    height: 1080,
                    size: 0,
                    codec: "AV1".into(),
                    ext: "mp4".into(),
                },
            ],
        };
        assert_eq!(info.preferred(1500), Some(360));
        assert_eq!(info.preferred(500), Some(1080));
        assert_eq!(info.range("10:00", "10:35").unwrap(), Some((600., 635.)));
        for (start, end) in [
            ("", ""),
            ("NaN", "40"),
            ("20", "19"),
            ("0", "16:00"),
            ("1:70", "2:30"),
        ] {
            assert!(info.range(start, end).is_err());
        }
        for value in ["file:///tmp/video", "--exec=touch", "ftp://sion.test/video"] {
            assert!(url(value).is_err());
        }
        let values = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let clone = values.clone();
        let mut reader = Progress::new("download", 0., move |v| clone.lock().unwrap().push(v));
        let bytes = b"diagnostic\nSION_PROGRESS:{\"bytes\":20,\"total\":null,\"estimate\":100}\nSION_PROGRESS:{\"bytes\":20,\"total\":100}\nSION_PROGRESS:{\"bytes\":120,\"total\":100}\n";
        for part in bytes.chunks(3) {
            reader.chunk(part);
        }
        assert_eq!(*values.lock().unwrap(), vec![20, 100]);
        reader.chunk(&vec![b'x'; 100_000]);
        assert_eq!(reader.pending.len(), 16 * 1024);
    }

    #[cfg(unix)]
    #[test]
    fn url_import_keeps_fitting_bytes_cleans_unclaimed_results_and_reaps_cancelled_downloads() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("yt-dlp.py");
        std::fs::write(
            &bin,
            include_str!("../../build-scripts/fixtures/chat-video-ytdlp.py"),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
        let source = directory.path().join("original.mkv");
        let log = directory.path().join("calls.jsonl");
        let bytes = b"unchanged video contents, no needless conversion";
        std::fs::write(&source, bytes).unwrap();
        std::fs::write(
            bin.with_extension("json"),
            serde_json::json!({"source":source,"log":log}).to_string(),
        )
        .unwrap();
        let job = MediaJob::reserve("chat-video-test-fit".into()).unwrap();
        let info = probe(&job, "https://sion.test/long", bin.to_str().unwrap()).unwrap();
        assert_eq!(info.duration, 900.);
        assert_eq!(info.options.last().unwrap().size, 0);
        let step = |url: &str| Step::Download {
            url: url.into(),
            height: 720,
            range: Some((600., 635.)),
            title: "Titre / vidéo".into(),
            duration: 900.,
        };
        let result = download(
            &job,
            directory.path(),
            "@test:sion.test".into(),
            step("https://sion.test/long"),
            1024,
            bin.to_str().unwrap(),
            "ffmpeg-must-not-be-used",
            |_, _| {},
        )
        .unwrap();
        let path = result.file.path.clone();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(result.file.name, "Titre  vidéo.mkv");
        drop(result);
        assert!(!path.exists());
        let result = download(
            &job,
            directory.path(),
            "@test:sion.test".into(),
            step("https://sion.test/long"),
            1024,
            bin.to_str().unwrap(),
            "ffmpeg-must-not-be-used",
            |_, _| {},
        )
        .unwrap();
        let file = result.adopt();
        assert!(file.path.exists());
        drop(job);
        let calls = std::fs::read_to_string(&log).unwrap();
        assert!(calls.contains("*600-635") && calls.contains("height<=720"));
        assert!(
            std::fs::read_dir(directory.path().join("drafts"))
                .unwrap()
                .all(|e| e.unwrap().path() == file.path)
        );
        let id = "chat-video-test-cancel".to_owned();
        let job = MediaJob::reserve(id.clone()).unwrap();
        let folder = directory.path().to_path_buf();
        let bin_path = bin.clone();
        let (send, receive) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            download(
                &job,
                &folder,
                "@test:sion.test".into(),
                step("https://sion.test/slow"),
                1024,
                bin_path.to_str().unwrap(),
                "ffmpeg-must-not-be-used",
                move |_, p| {
                    if p == 25 {
                        let _ = send.send(());
                    }
                },
            )
        });
        receive.recv_timeout(Duration::from_secs(5)).unwrap();
        sion_inference::cancel_media(id);
        assert!(worker.join().unwrap().is_err());
        assert!(
            std::fs::read_dir(directory.path().join("drafts"))
                .unwrap()
                .all(|e| e.unwrap().path() == file.path)
        );
        assert_eq!(std::fs::read(&source).unwrap(), bytes);
    }
}
