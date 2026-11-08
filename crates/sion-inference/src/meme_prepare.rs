//! Local preparation shared by Tauri and GPUI. Never uploads or plays media.
use crate::{MediaJob, hidden_command};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

pub const MAX_DURATION_MS: u64 = 10_000;
pub const MAX_BYTES: u64 = 3 * 1024 * 1024;
pub const MAX_SIDE: u32 = 480;

#[derive(serde::Serialize)]
pub struct PreparedMeme {
    pub video: String,
    pub mime: String,
    pub apercu: Option<String>,
    pub apercu_mime: Option<String>,
    pub largeur: u32,
    pub hauteur: u32,
    pub duree_ms: u64,
    pub taille: u64,
}

struct Outputs {
    files: Vec<PathBuf>,
    retained: Vec<PathBuf>,
}
impl Drop for Outputs {
    fn drop(&mut self) {
        for path in &self.files {
            if !self.retained.contains(path) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

/// The caller supplies its existing metadata probe and resolved FFmpeg path.
/// Failed conversions and cancellation remove every temporary output.
pub fn prepare(
    job: &MediaJob,
    ffmpeg: &str,
    source: &Path,
    directory: &Path,
    start_ms: u64,
    duration_ms: u64,
    probe: impl Fn(&Path) -> Option<(u32, u32, f64)>,
) -> Result<PreparedMeme, String> {
    job.ensure_active()?;
    if !source.is_file() {
        return Err("Le fichier source est introuvable".into());
    }
    let (_, _, seconds) = probe(source).ok_or("Vidéo illisible, ou FFmpeg absent")?;
    let total = if seconds.is_finite() && seconds > 0. {
        (seconds * 1000.) as u64
    } else {
        0
    };
    let start = if total > 0 {
        start_ms.min(total.saturating_sub(100))
    } else {
        start_ms
    };
    let mut duration = duration_ms.clamp(300, MAX_DURATION_MS);
    if total > 0 {
        duration = duration.min(total - start).max(100);
    }
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let stem = format!(
        "meme_{timestamp:x}_{}_{}",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    );
    let gif = directory.join(format!("{stem}.gif"));
    let mp4 = directory.join(format!("{stem}.mp4"));
    let webp = directory.join(format!("{stem}_apercu.webp"));
    let jpg = directory.join(format!("{stem}_apercu.jpg"));
    let mut outputs = Outputs {
        files: vec![],
        retained: vec![],
    };
    for path in [&gif, &mp4, &webp, &jpg] {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(path).map_err(|e| e.to_string())?;
        outputs.files.push(path.clone());
    }
    let run = |input: &Path,
               start: u64,
               length: u64,
               args: &[&str],
               output: &Path|
     -> Result<bool, String> {
        let mut command = hidden_command(ffmpeg);
        command
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-threads",
                "1",
                "-filter_threads",
                "1",
                "-filter_complex_threads",
                "1",
                "-ss",
            ])
            .arg(format!("{:.3}", start as f64 / 1000.))
            .arg("-i")
            .arg(input)
            .arg("-t")
            .arg(format!("{:.3}", length as f64 / 1000.))
            .args(args)
            .args(["-threads", "1"])
            .arg(output);
        let result = job.run(&mut command, Duration::from_secs(120), 64 * 1024)?;
        job.ensure_active()?;
        Ok(result.status.success() && output.metadata().is_ok_and(|m| m.len() > 0))
    };
    let weight = |path: &Path| path.metadata().map(|m| m.len()).unwrap_or(u64::MAX);
    let scale = |side| {
        format!(
            "scale=w='min({side},iw)':h='min({side},ih)':force_original_aspect_ratio=decrease:force_divisible_by=2"
        )
    };
    let mut selected = None;
    if source
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
    {
        let filter = format!(
            "{},split[a][b];[a]palettegen=reserve_transparent=1:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:alpha_threshold=128",
            scale(360)
        );
        if run(
            source,
            start,
            duration,
            &["-vf", &filter, "-loop", "0"],
            &gif,
        )? && weight(&gif) <= MAX_BYTES
        {
            selected = Some((gif.clone(), "image/gif"));
        }
    }
    if selected.is_none() {
        let passes: [(u32, &[&str]); 6] = [
            (
                MAX_SIDE,
                &["-c:v", "libx264", "-preset", "veryfast", "-crf", "26"],
            ),
            (
                360,
                &["-c:v", "libx264", "-preset", "veryfast", "-crf", "32"],
            ),
            (MAX_SIDE, &["-c:v", "libopenh264", "-b:v", "1800k"]),
            (360, &["-c:v", "libopenh264", "-b:v", "900k"]),
            (MAX_SIDE, &["-c:v", "mpeg4", "-q:v", "6"]),
            (360, &["-c:v", "mpeg4", "-q:v", "12"]),
        ];
        for (side, codec) in passes {
            let filter = scale(side);
            let mut args = vec!["-vf", &filter];
            args.extend_from_slice(codec);
            args.extend_from_slice(&[
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
                "-c:a",
                "aac",
                "-b:a",
                "96k",
                "-ac",
                "2",
                "-ar",
                "48000",
                "-fps_mode",
                "vfr",
            ]);
            if run(source, start, duration, &args, &mp4)? && weight(&mp4) <= MAX_BYTES {
                selected = Some((mp4.clone(), "video/mp4"));
                break;
            }
        }
    }
    let (video, mime) = selected.ok_or("Impossible de ramener le mème sous 3 Mio")?;
    let (width, height, seconds) = probe(&video).ok_or("Le mème préparé est illisible")?;
    let actual_duration = (seconds * 1000.) as u64;
    if width == 0
        || width > MAX_SIDE
        || height > MAX_SIDE
        || height == 0
        || !seconds.is_finite()
        || actual_duration == 0
        || actual_duration > MAX_DURATION_MS + 100
    {
        return Err("Dimensions ou durée du mème préparé invalides".into());
    }
    // Probe/preview the prepared clip, so the thumbnail cannot include frames
    // outside the selected interval, even for an excerpt shorter than 3 s.
    let thumb_duration = actual_duration.min(3000);
    let thumbnail = if run(
        &video,
        0,
        thumb_duration,
        &[
            "-vf",
            "fps=12,scale=w='min(220,iw)':h=-2:flags=lanczos",
            "-an",
            "-loop",
            "0",
            "-c:v",
            "libwebp",
            "-quality",
            "55",
        ],
        &webp,
    )? {
        Some((webp, "image/webp"))
    } else if run(
        &video,
        0,
        thumb_duration,
        &[
            "-frames:v",
            "1",
            "-vf",
            "scale=w='min(220,iw)':h=-2",
            "-q:v",
            "4",
        ],
        &jpg,
    )? {
        Some((jpg, "image/jpeg"))
    } else {
        None
    };
    job.ensure_active()?;
    outputs.retained.push(video.clone());
    if let Some((path, _)) = &thumbnail {
        outputs.retained.push(path.clone());
    }
    Ok(PreparedMeme {
        taille: weight(&video),
        video: video.to_string_lossy().into_owned(),
        mime: mime.into(),
        apercu: thumbnail
            .as_ref()
            .map(|(p, _)| p.to_string_lossy().into_owned()),
        apercu_mime: thumbnail.map(|(_, mime)| mime.into()),
        largeur: width,
        hauteur: height,
        duree_ms: actual_duration,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(job: &MediaJob, path: &Path) -> Option<(u32, u32, f64)> {
        let output = job
            .run(
                hidden_command("ffprobe")
                    .args([
                        "-v",
                        "error",
                        "-select_streams",
                        "v:0",
                        "-show_entries",
                        "stream=width,height:format=duration",
                        "-of",
                        "json",
                    ])
                    .arg(path),
                Duration::from_secs(10),
                65536,
            )
            .ok()?;
        let info: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
        Some((
            info["streams"][0]["width"].as_u64()? as u32,
            info["streams"][0]["height"].as_u64()? as u32,
            info["format"]["duration"].as_str()?.parse().ok()?,
        ))
    }

    #[test]
    fn failed_preparation_removes_outputs_and_preserves_the_source() {
        let _gate = crate::process_output::TEST_GATE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.mp4");
        std::fs::write(&source, b"source fixture").unwrap();
        let output = directory.path().join("output");
        let job = MediaJob::reserve("meme-failure-test".into()).unwrap();
        assert!(
            prepare(
                &job,
                "sion-test-nonexistent-ffmpeg",
                &source,
                &output,
                0,
                1000,
                |_| Some((320, 240, 2.))
            )
            .is_err()
        );
        assert_eq!(std::fs::read_dir(output).unwrap().count(), 0);
        assert_eq!(std::fs::read(source).unwrap(), b"source fixture");
    }

    #[test]
    #[cfg(unix)]
    fn cancellation_stops_conversion_and_removes_partial_files() {
        use std::os::unix::fs::PermissionsExt;
        let _gate = crate::process_output::TEST_GATE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.mp4");
        std::fs::write(&source, b"fixture").unwrap();
        let converter = directory.path().join("converter.sh");
        std::fs::write(
            &converter,
            b"#!/bin/sh\nfor out in \"$@\"; do :; done\nprintf partial > \"$out\"\nsleep 30\n",
        )
        .unwrap();
        std::fs::set_permissions(&converter, std::fs::Permissions::from_mode(0o700)).unwrap();
        let output = directory.path().join("output");
        let worker_output = output.clone();
        let id = "meme-cancellation-test";
        let job = MediaJob::reserve(id.into()).unwrap();
        let worker = std::thread::spawn(move || {
            prepare(
                &job,
                converter.to_str().unwrap(),
                &source,
                &worker_output,
                0,
                1000,
                |_| Some((320, 240, 2.)),
            )
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut started = false;
        while std::time::Instant::now() < deadline {
            if std::fs::read_dir(&output).ok().is_some_and(|entries| {
                entries
                    .flatten()
                    .any(|e| e.metadata().is_ok_and(|m| m.len() > 0))
            }) {
                started = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        crate::cancel_media(id.into());
        let result = worker.join().unwrap();
        assert!(started, "the controlled conversion did not start");
        assert!(result.is_err());
        assert_eq!(std::fs::read_dir(output).unwrap().count(), 0);
    }

    #[test]
    fn video_is_bounded_and_the_source_is_preserved() {
        let _gate = crate::process_output::TEST_GATE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.mkv");
        let job = MediaJob::reserve("meme-video-test".into()).unwrap();
        let result = job
            .run(
                hidden_command("ffmpeg")
                    .args([
                        "-v",
                        "error",
                        "-nostdin",
                        "-threads",
                        "1",
                        "-f",
                        "lavfi",
                        "-i",
                        "testsrc2=size=640x360:rate=15:duration=12",
                        "-c:v",
                        "ffv1",
                        "-threads",
                        "1",
                    ])
                    .arg(&source),
                Duration::from_secs(20),
                65536,
            )
            .unwrap();
        assert!(result.status.success());
        let original = std::fs::read(&source).unwrap();
        let output = directory.path().join("output");
        let prepared = prepare(&job, "ffmpeg", &source, &output, 1000, 60_000, |p| {
            probe(&job, p)
        })
        .unwrap();
        assert_eq!(prepared.mime, "video/mp4");
        assert!((9500..=10100).contains(&prepared.duree_ms));
        assert!(prepared.largeur <= MAX_SIDE && prepared.hauteur <= MAX_SIDE);
        assert!(prepared.taille <= MAX_BYTES);
        assert!(prepared.apercu.is_some());
        assert_eq!(std::fs::read(&source).unwrap(), original);
        assert_eq!(std::fs::read_dir(&output).unwrap().count(), 2);
        // Short selections remain short, including frame padding.
        let short = prepare(&job, "ffmpeg", &source, &output, 1000, 500, |p| {
            probe(&job, p)
        })
        .unwrap();
        assert!((400..=600).contains(&short.duree_ms));
    }

    #[test]
    fn frame_accurate_60fps_excerpt_keeps_its_last_frame() {
        let _gate = crate::process_output::TEST_GATE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.mkv");
        let job = MediaJob::reserve("meme-60fps-test".into()).unwrap();
        let generated = job.run(hidden_command("ffmpeg")
            .args(["-v", "error", "-nostdin", "-threads", "1", "-f", "lavfi", "-i", "color=c=red:s=32x32:r=60:d=2,drawbox=color=blue:t=fill:enable='gte(n,106)'", "-c:v", "ffv1", "-threads", "1"]).arg(&source), Duration::from_secs(20), 65536).unwrap();
        assert!(generated.status.success());
        let prepared = prepare(
            &job,
            "ffmpeg",
            &source,
            &directory.path().join("output"),
            517,
            1257,
            |p| probe(&job, p),
        )
        .unwrap();
        let frames = job
            .run(
                hidden_command("ffmpeg")
                    .args(["-v", "error", "-nostdin", "-threads", "1", "-i"])
                    .arg(&prepared.video)
                    .args([
                        "-an",
                        "-vf",
                        "scale=2:2",
                        "-fps_mode",
                        "passthrough",
                        "-pix_fmt",
                        "rgb24",
                        "-f",
                        "rawvideo",
                        "-threads",
                        "1",
                        "pipe:1",
                    ]),
                Duration::from_secs(10),
                65536,
            )
            .unwrap();
        assert!(frames.status.success());
        assert_eq!(
            frames.stdout.len() / 12,
            76,
            "the original frame rate must be preserved"
        );
        let last = &frames.stdout[frames.stdout.len() - 12..];
        assert!(
            last[2] > 200 && last[0] < 30,
            "the selected final blue frame is missing: {last:?}"
        );
    }

    #[test]
    fn gif_stays_animated_and_preserves_transparency() {
        let _gate = crate::process_output::TEST_GATE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let raw = directory.path().join("source.rgba");
        let mut pixels = Vec::new();
        for frame in 0..10 {
            for y in 0..64 {
                for x in 0..64 {
                    pixels.extend(if (10..30).contains(&x) && (10..30).contains(&y) {
                        [(frame * 20) as u8, 0, 255, 255]
                    } else {
                        [0, 0, 0, 0]
                    });
                }
            }
        }
        std::fs::write(&raw, pixels).unwrap();
        let source = directory.path().join("source.gif");
        let job = MediaJob::reserve("meme-gif-test".into()).unwrap();
        let result = job.run(hidden_command("ffmpeg").args(["-v", "error", "-nostdin", "-threads", "1", "-filter_threads", "1", "-f", "rawvideo", "-pixel_format", "rgba", "-video_size", "64x64", "-framerate", "10", "-i"]).arg(raw)
            .args(["-vf", "split[a][b];[a]palettegen=reserve_transparent=1[p];[b][p]paletteuse=alpha_threshold=128", "-loop", "0", "-threads", "1"]).arg(&source), Duration::from_secs(20), 65536).unwrap();
        assert!(result.status.success());
        let prepared = prepare(
            &job,
            "ffmpeg",
            &source,
            &directory.path().join("output"),
            0,
            1000,
            |p| probe(&job, p),
        )
        .unwrap();
        assert_eq!(prepared.mime, "image/gif");
        assert!(prepared.duree_ms >= 900);
        let decoded = job
            .run(
                hidden_command("ffmpeg")
                    .args(["-v", "error", "-nostdin", "-threads", "1", "-i"])
                    .arg(&prepared.video)
                    .args([
                        "-frames:v",
                        "1",
                        "-pix_fmt",
                        "rgba",
                        "-f",
                        "rawvideo",
                        "-threads",
                        "1",
                        "pipe:1",
                    ]),
                Duration::from_secs(10),
                64 * 64 * 4,
            )
            .unwrap();
        assert!(decoded.status.success());
        assert_eq!(decoded.stdout[3], 0, "corner lost transparency");
        assert_eq!(
            decoded.stdout[(15 * 64 + 15) * 4 + 3],
            255,
            "opaque patch lost its alpha"
        );
    }
}
