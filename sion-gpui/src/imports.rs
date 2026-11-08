use crate::backend::{Backend, Event};
use crate::i18n::t;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use sion_inference::MediaJob;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

fn checked_output(
    job: &MediaJob,
    command: &mut std::process::Command,
    timeout: u64,
    limit: usize,
) -> Result<Vec<u8>> {
    let output = job
        .run(command, Duration::from_secs(timeout), limit)
        .map_err(anyhow::Error::msg)?;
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

fn probe(job: &MediaJob, source: &Path) -> Result<Value> {
    let bytes = checked_output(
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
    let info: Value = serde_json::from_slice(&bytes)?;
    let seconds = info["format"]["duration"]
        .as_str()
        .and_then(|text| text.parse::<f64>().ok())
        .unwrap_or_default();
    anyhow::ensure!(
        seconds.is_finite() && seconds > 0.,
        t("gpui.ui.the_duration_of_this_media_is_unavailable")
    );
    let video = info["streams"].as_array().and_then(|streams| {
        streams
            .iter()
            .find(|stream| stream["codec_type"] == "video")
    });
    Ok(
        json!({ "source": source, "duration": seconds, "width": video.map(|stream| stream["width"].clone()), "height": video.map(|stream| stream["height"].clone()) }),
    )
}

pub fn range(start: &str, end: &str, max_seconds: f64) -> Result<(f64, f64)> {
    fn seconds(text: &str) -> Option<f64> {
        let parts: Vec<&str> = text.trim().split(':').collect();
        if parts.is_empty() || parts.len() > 3 {
            return None;
        }
        let mut total = 0.;
        for (index, part) in parts.iter().enumerate() {
            let value: f64 = part.replace(',', ".").parse().ok()?;
            if !value.is_finite() || value < 0. || (index > 0 && value >= 60.) {
                return None;
            }
            total = total * 60. + value;
        }
        Some(total)
    }
    let start = seconds(start).context(t("gpui.ui.invalid_start_enter_seconds_or_mm_ss"))?;
    let end = seconds(end).context(t("gpui.ui.invalid_end_enter_seconds_or_mm_ss"))?;
    anyhow::ensure!(
        end > start && end - start <= max_seconds,
        crate::i18n::args(
            "gpui.clipDurationLimit",
            &[("seconds", max_seconds.to_string())]
        )
    );
    Ok((start, end))
}

impl Backend {
    pub async fn media_import(
        &self,
        id: u64,
        stage: &str,
        fields: Value,
        board: Option<String>,
    ) -> Result<()> {
        let text = |key: &str| fields[key].as_str().unwrap_or_default().to_owned();
        let job = MediaJob::reserve(format!("gpui-native-{id}")).map_err(anyhow::Error::msg)?;
        let folder = self.directory.join("cache/imports");
        if stage == "choose" {
            let Some(file) = rfd::AsyncFileDialog::new()
                .set_title(t("gpui.ui.choose_media_to_trim"))
                .pick_file()
                .await
            else {
                self.events
                    .send(Event::Completed {
                        id,
                        data: json!({ "import_cancelled": true }),
                    })
                    .await?;
                return Ok(());
            };
            let path = file.path().to_path_buf();
            let mut metadata = tokio::task::spawn_blocking(move || probe(&job, &path)).await??;
            let name = file.file_name();
            metadata["name"] = json!(
                Path::new(&name)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .chars()
                    .take(40)
                    .collect::<String>()
            );
            self.events
                .send(Event::Completed {
                    id,
                    data: json!({ "import": metadata }),
                })
                .await?;
            return Ok(());
        }
        if stage == "inspect-url" {
            let url = reqwest::Url::parse(&text("url"))?;
            anyhow::ensure!(
                matches!(url.scheme(), "https" | "http"),
                t("gpui.ui.choose_an_http_or_https_address")
            );
            let metadata = tokio::task::spawn_blocking(move || -> Result<Value> {
                let bytes = checked_output(&job, crate::hidden_command("yt-dlp").args(["--no-playlist", "--skip-download", "--dump-single-json", "--no-warnings", "--socket-timeout", "15", "--"]).arg(url.as_str()), 60, 2 * 1024 * 1024).context(t("gpui.ui.yt_dlp_must_be_installed_to_import_from_a_url"))?;
                let data: Value = serde_json::from_slice(&bytes)?;
                Ok(json!({ "url": url.as_str(), "duration": data["duration"], "name": data["title"] }))
            }).await??;
            self.events
                .send(Event::Completed {
                    id,
                    data: json!({ "import": metadata }),
                })
                .await?;
            return Ok(());
        }
        let meme = fields["meme"].as_bool().unwrap_or(false);
        let (start, end) = range(&text("start"), &text("end"), if meme { 10. } else { 20. })?;
        let duration = end - start;
        std::fs::create_dir_all(&folder)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))?;
        }
        let output = folder.join(format!("{}.ogg", uuid::Uuid::new_v4()));
        if !meme {
            crate::config::private_write(&output, &[])?;
        }
        let target = output.clone();
        let fields_worker = fields.clone();
        let prepared = tokio::task::spawn_blocking(move || -> Result<Value> {
            let mut start = start;
            let download = tempfile::tempdir_in(target.parent().context(t("gpui.ui.import_folder_missing"))?)?;
            let source = if let Some(url) = fields_worker["url"].as_str().filter(|url| !url.trim().is_empty()) {
                let url = reqwest::Url::parse(url)?;
                anyhow::ensure!(matches!(url.scheme(), "https" | "http"), t("gpui.ui.an_http_or_https_address_is_required"));
                let path = download.path().join("source.mkv");
                crate::config::private_write(&path, &[])?;
                checked_output(&job, crate::hidden_command("yt-dlp")
                    .args(["--format", if meme { "bestvideo[height<=720]+bestaudio/best[height<=720]/best" } else { "bestaudio/best" }, "--postprocessor-args", "ffmpeg:-threads 1 -filter_threads 1 -filter_complex_threads 1"])
                    .args(["--no-playlist", "--force-overwrites", "--max-filesize", "256M", "--no-progress", "--no-warnings", "--socket-timeout", "15", "--concurrent-fragments", "1", "--downloader-args", "ffmpeg:-threads 1", "--download-sections"])
                    .arg(format!("*{start}-{end}"))
                    .args(["--force-keyframes-at-cuts", "--merge-output-format", "mkv", "-o"]).arg(&path)
                    .args(["--", url.as_str()]), 180, 1024 * 1024)?;
                start = 0.; path
            } else { PathBuf::from(fields_worker["source"].as_str().context(t("gpui.ui.first_choose_a_file_or_url"))?) };
            let source_info = probe(&job, &source)?;
            let source_duration = source_info["duration"].as_f64().unwrap_or_default();
            anyhow::ensure!(start < source_duration && start + duration <= source_duration + 0.1, t("gpui.importOutsideSource"));
            let convert = (|| -> Result<Value> {
                if meme {
                    let ffmpeg = crate::tools::resolve("ffmpeg");
                    let prepared = sion_inference::meme_prepare::prepare(
                        &job, &ffmpeg, &source, target.parent().unwrap(),
                        (start * 1000.).round() as u64, (duration * 1000.).round() as u64,
                        |path| {
                            let info = if path == source.as_path() { source_info.clone() } else { probe(&job, path).ok()? };
                            Some((info["width"].as_u64()? as u32, info["height"].as_u64()? as u32, info["duration"].as_f64()?))
                        },
                    ).map_err(anyhow::Error::msg)?;
                    return Ok(json!({"file":prepared.video,"mime":prepared.mime,"thumbnail":prepared.apercu,
                        "thumbnail_mime":prepared.apercu_mime,"width":prepared.largeur,"height":prepared.hauteur,
                        "duration":prepared.duree_ms as f64 / 1000.,"size":prepared.taille}));
                }
                let mut command = crate::hidden_command("ffmpeg");
                command.args(["-v", "error", "-nostdin", "-y", "-threads", "1", "-ss"]).arg(start.to_string()).arg("-i").arg(&source)
                    .arg("-t").arg(duration.to_string())
                    .args(["-vn", "-c:a", "libopus", "-b:a", "64k", "-ar", "48000", "-threads", "1"]).arg(&target);
                checked_output(&job, &mut command, 120, 1024 * 1024)?;
                let size = std::fs::metadata(&target)?.len();
                anyhow::ensure!(size <= 1024 * 1024, t("gpui.ui.the_clip_is_too_large"));
                let mut info = probe(&job, &target)?;
                info["file"] = json!(target);
                Ok(info)
            })();
            convert
        }).await?;
        let prepared = match prepared {
            Ok(value) => value,
            Err(error) => {
                let _ = tokio::fs::remove_file(&output).await;
                return Err(error);
            }
        };
        self.events.send(Event::Completed { id, data: json!({ "import_preview": prepared, "import_fields": fields, "board": board }) }).await?;
        Ok(())
    }

    pub(super) fn import_path(&self, path: &str) -> Result<PathBuf> {
        let path = PathBuf::from(path).canonicalize()?;
        anyhow::ensure!(
            path.is_file()
                && path.parent()
                    == Some(
                        self.directory
                            .join("cache/imports")
                            .canonicalize()?
                            .as_path()
                    ),
            t("gpui.ui.the_clip_does_not_belong_to_this_profile")
        );
        Ok(path)
    }
    pub async fn discard_import(&self, path: &Path) {
        let Some(text) = path.to_str() else { return };
        let Ok(path) = self.import_path(text) else {
            return;
        };
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            for extension in ["webp", "jpg"] {
                let thumbnail = path.with_file_name(format!("{stem}_apercu.{extension}"));
                if let Ok(checked) = self.import_path(thumbnail.to_string_lossy().as_ref()) {
                    let _ = tokio::fs::remove_file(checked).await;
                }
            }
        }
        let _ = tokio::fs::remove_file(path).await;
    }

    pub async fn publish_import(&self, fields: Value) -> Result<()> {
        let path = self.import_path(
            fields["file"]
                .as_str()
                .context(t("gpui.ui.no_clip_prepared"))?,
        )?;
        let meme = fields["meme"].as_bool().unwrap_or(false);
        let name = fields["name"].as_str().unwrap_or("Extrait");
        let category = fields["category"].as_str().unwrap_or("Autre");
        let board = fields["board"].as_str().filter(|value| !value.is_empty());
        anyhow::ensure!(
            !name.trim().is_empty() && name.chars().count() <= 128,
            t("gpui.ui.choose_a_name_between_1_and_128_characters")
        );
        anyhow::ensure!(
            tokio::fs::metadata(&path).await?.len()
                <= if meme {
                    sion_inference::meme_prepare::MAX_BYTES
                } else {
                    1024 * 1024
                },
            t("gpui.ui.the_clip_is_too_large")
        );
        let bytes = tokio::fs::read(&path).await?;
        let job =
            MediaJob::reserve(uuid::Uuid::new_v4().to_string()).map_err(anyhow::Error::msg)?;
        let check = path.clone();
        let info = tokio::task::spawn_blocking(move || probe(&job, &check)).await??;
        let duration = (info["duration"].as_f64().unwrap_or_default() * 1000.) as i64;
        anyhow::ensure!(
            duration > 0 && duration <= if meme { 10_100 } else { 20_100 },
            t("gpui.ui.the_clip_duration_exceeds_the_limit")
        );
        let gain = fields["gain"].as_str().unwrap_or("1").parse::<f32>()?;
        anyhow::ensure!(
            gain.is_finite() && (0. ..=3.).contains(&gain),
            t("gpui.importInvalidVolume")
        );
        let emoji = fields["emoji"].as_str().filter(|s| !s.trim().is_empty());
        if meme {
            let thumbnail = match (
                fields["thumbnail"].as_str(),
                fields["thumbnail_mime"].as_str(),
            ) {
                (Some(path), Some(mime)) => {
                    let thumbnail = self.import_path(path)?;
                    anyhow::ensure!(
                        tokio::fs::metadata(&thumbnail).await?.len() <= 3 * 1024 * 1024,
                        t("gpui.ui.the_clip_is_too_large")
                    );
                    Some((tokio::fs::read(thumbnail).await?, mime.to_owned()))
                }
                _ => None,
            };
            self.core
                .envoyer_meme_dans(
                    board,
                    bytes,
                    if path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("gif"))
                    {
                        "image/gif"
                    } else {
                        "video/mp4"
                    },
                    info["width"].as_i64().unwrap_or_default(),
                    info["height"].as_i64().unwrap_or_default(),
                    duration,
                    thumbnail,
                    name,
                    emoji,
                    Some(category),
                )
                .await?;
        } else {
            self.core
                .ajouter_son_dans(
                    board,
                    bytes,
                    "extrait.ogg",
                    "audio/ogg",
                    Some(duration),
                    name,
                    category,
                    emoji,
                    gain as f64,
                    None,
                    None,
                )
                .await?;
        }
        self.discard_import(&path).await;
        self.load_boards(board.map(str::to_owned)).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_non_finite_times_and_oversized_clips() {
        assert_eq!(range("1:30", "1:45.5", 20.).unwrap(), (90., 105.5));
        assert_eq!(range("0,5", "2,75", 10.).unwrap(), (0.5, 2.75));
        for (start, end) in [
            ("NaN", "10"),
            ("0", "inf"),
            ("0", "-1"),
            ("0", "1:99"),
            ("0", "21"),
            ("5", "4"),
        ] {
            assert!(range(start, end, 20.).is_err());
        }
    }

    #[test]
    #[ignore = "conversion réelle : nécessite ffmpeg et ffprobe"]
    fn converts_an_excerpt_without_changing_the_original() {
        use crate::config::Preferences;
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original.wav");
        let sample_bytes = 48000u32 * 2;
        let mut bytes = Vec::from(&b"RIFF"[..]);
        bytes.extend((36 + sample_bytes).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(48000u32.to_le_bytes());
        bytes.extend(96000u32.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(sample_bytes.to_le_bytes());
        bytes.resize(44 + sample_bytes as usize, 0);
        std::fs::write(&original, &bytes).unwrap();
        let (backend, events) = Backend::with_vault(
            directory.path().into(),
            &Preferences::default(),
            std::sync::Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
        backend.runtime.block_on(async {
            backend.media_import(51, "prepare", json!({ "source": original, "start": "0.1", "end": "0.6", "name": "Extrait test", "meme": false }), None).await.unwrap();
            let data = loop { if let Event::Completed { id: 51, data } = events.recv().await.unwrap() { break data } };
            let path = PathBuf::from(data["import_preview"]["file"].as_str().unwrap());
            assert_eq!(path.extension().unwrap(), "ogg");
            let duration = data["import_preview"]["duration"].as_f64().unwrap();
            assert!((0.45..0.7).contains(&duration), "durée convertie : {duration}");
            assert_eq!(std::fs::read(&original).unwrap(), bytes);
            #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; assert_eq!(std::fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600); }
        });
    }
}
