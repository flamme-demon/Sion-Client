//! Local settings operations, never Matrix mutations.
use crate::{
    backend::{Backend, Event},
    config::{CueSettings, VOICE_CUES},
    i18n::t,
};
#[cfg(feature = "native-voice")]
use anyhow::Context;
use anyhow::Result;
use std::{path::PathBuf, time::Duration};

impl Backend {
    pub async fn local_settings_status(&self) -> Result<serde_json::Value> {
        let diagnostic = self.diagnostic.clone();
        let (tools, diagnostic) = tokio::try_join!(crate::tools::status(), async move {
            tokio::task::spawn_blocking(move || diagnostic.state()).await?
        })?;
        let mut data = serde_json::json!({"tools":tools,"diagnostic":diagnostic,"models_supported":cfg!(feature="local-inference")});
        #[cfg(feature = "local-inference")]
        {
            let models = self.inference_status().await?;
            for (key, value) in models.as_object().into_iter().flatten() {
                data[key] = value.clone();
            }
        }
        Ok(data)
    }

    pub async fn local_setting(
        &self,
        id: u64,
        command: &str,
        fields: serde_json::Value,
    ) -> Result<()> {
        let mut data = serde_json::json!({"settings_patch":true});
        match command {
            "settings-tool-pick" | "settings-tool-reset" | "settings-tool-set" => {
                let tool = fields["tool"].as_str().unwrap_or_default();
                anyhow::ensure!(matches!(tool, "ffmpeg" | "yt-dlp"), "invalid tool");
                let path = if command == "settings-tool-pick" {
                    let Some(file) = rfd::AsyncFileDialog::new()
                        .set_title(t("tts.settings.browse"))
                        .pick_file()
                        .await
                    else {
                        self.events
                            .send(Event::Completed {
                                id,
                                data: serde_json::Value::Null,
                            })
                            .await?;
                        return Ok(());
                    };
                    file.path().to_string_lossy().to_string()
                } else if command == "settings-tool-set" {
                    let path = fields["path"].as_str().unwrap_or_default();
                    anyhow::ensure!(
                        path.len() <= 4096 && !path.contains('\0'),
                        "Invalid tool path"
                    );
                    path.to_owned()
                } else {
                    String::new()
                };
                crate::tools::set(tool, path.clone());
                self.events
                    .send(Event::ToolPath {
                        tool: tool.into(),
                        path,
                    })
                    .await?;
                data["tools"] = crate::tools::status().await?;
            }
            "settings-ytdlp-install" => {
                let events = self.events.clone();
                crate::tools::install_ytdlp(&self.directory, move |percent| {
                    let _ = events.try_send(Event::Progress {
                        id,
                        operation: "yt-dlp".into(),
                        percent,
                    });
                })
                .await?;
                data["tools"] = crate::tools::status().await?;
                data["settings_message"] = t("gpui.advanced.toolInstalled").into();
            }
            "settings-tool-versions" => match fields["tool"].as_str() {
                Some("yt-dlp") => {
                    data["tools"] = crate::tools::status().await?;
                    let release = crate::tools::latest_ytdlp().await.ok();
                    data["tools"]["yt-dlp"]["latest"] =
                        release.as_ref().and_then(|r| r["tag_name"].as_str()).into();
                    data["tools"]["yt-dlp"]["checked"] = true.into();
                }
                #[cfg(feature = "local-inference")]
                Some("llama") => {
                    let context = crate::model_storage::context(self.directory.clone(), |_, _| {});
                    let versions = tokio::task::spawn_blocking(move || {
                        tokio::runtime::Handle::current()
                            .block_on(sion_inference::summarize::llama_versions(context))
                    })
                    .await?
                    .map_err(anyhow::Error::msg)?;
                    data["llama_versions"] = serde_json::from_str(&versions)?;
                    data["llama_versions"]["checked"] = true.into();
                }
                _ => anyhow::bail!(t("gpui.ui.local_tools_are_not_included_in_this_build")),
            },
            "settings-diagnostic-mode" => {
                let diagnostic = self.diagnostic.clone();
                let enabled = fields["active"].as_bool().unwrap_or(false);
                data["diagnostic"] = tokio::task::spawn_blocking(move || {
                    diagnostic.configure(enabled)?;
                    diagnostic.state()
                })
                .await??;
            }
            "settings-diagnostic-folder" => {
                open::that_detached(self.diagnostic.logs_directory())?;
            }
            "settings-diagnostic-export" => {
                if let Some(file) = rfd::AsyncFileDialog::new()
                    .set_file_name(format!(
                        "sion-gpui-diagnostic-{}.zip",
                        chrono::Local::now().format("%Y%m%d-%H%M%S")
                    ))
                    .add_filter("ZIP", &["zip"])
                    .save_file()
                    .await
                {
                    let tools = crate::tools::status().await?;
                    let mut path = file.path().to_path_buf();
                    if !path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
                    {
                        path.set_extension("zip");
                    }
                    let diagnostic = self.diagnostic.clone();
                    let include_reports = fields["reports"].as_bool().unwrap_or(false);
                    let path = tokio::task::spawn_blocking(move || diagnostic.export(&path, include_reports,
                        serde_json::json!({"native_voice":cfg!(feature="native-voice"),"local_inference":cfg!(feature="local-inference"),"tools":tools}))).await??;
                    data["settings_message"] = crate::i18n::args(
                        "diagnostic.exported",
                        &[("path", path.to_string_lossy().into())],
                    )
                    .into();
                }
            }
            "settings-cache-purge" => {
                let _cache = self.media_cache.write().await;
                let directory = self.directory.clone();
                tokio::task::spawn_blocking(move || crate::cache::purge_media(&directory))
                    .await??;
                data["media_cache_purged"] = true.into();
                data["settings_message"] = t("gpui.advanced.cachePurged").into();
            }
            _ => anyhow::bail!("invalid local setting"),
        }
        self.events.send(Event::Completed { id, data }).await?;
        Ok(())
    }
    pub async fn cue_source(&self, key: String) -> Result<()> {
        anyhow::ensure!(VOICE_CUES.contains(&key.as_str()), "invalid cue");
        let Some(file) = rfd::AsyncFileDialog::new()
            .set_title(t("settings.cueSource"))
            .add_filter("Audio", &["wav", "ogg", "mp3", "flac", "m4a"])
            .pick_file()
            .await
        else {
            return Ok(());
        };
        anyhow::ensure!(
            tokio::fs::metadata(file.path()).await?.len() <= 30 * 1024 * 1024,
            t("gpui.ui.media_too_large")
        );
        self.install_cue(key, file.path().into(), file.file_name(), 0.7)
            .await
    }
    pub async fn cue_url(&self, key: String, url: String, gain: f32) -> Result<()> {
        anyhow::ensure!(VOICE_CUES.contains(&key.as_str()), "invalid cue");
        let parsed = reqwest::Url::parse(&url)?;
        anyhow::ensure!(
            matches!(parsed.scheme(), "http" | "https"),
            t("gpui.ui.choose_an_http_or_https_address")
        );
        let bytes = tokio::time::timeout(Duration::from_secs(30), self.media(&url)).await??;
        let file = tempfile::Builder::new().suffix(".audio").tempfile()?;
        crate::config::private_write(file.path(), &bytes)?;
        self.install_cue(key, file.path().into(), "Audio".into(), gain)
            .await
    }
    async fn install_cue(
        &self,
        key: String,
        source: PathBuf,
        label: String,
        gain: f32,
    ) -> Result<()> {
        let samples = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
            let job = sion_inference::MediaJob::reserve(uuid::Uuid::new_v4().to_string())
                .map_err(anyhow::Error::msg)?;
            let output = job
                .run(
                    crate::hidden_command("ffmpeg")
                        .args(["-v", "error", "-nostdin", "-threads", "1", "-i"])
                        .arg(source)
                        .args([
                            "-t", "5", "-vn", "-ac", "1", "-ar", "48000", "-f", "s16le", "pipe:1",
                        ]),
                    Duration::from_secs(20),
                    5 * 48000 * 2 + 8192,
                )
                .map_err(anyhow::Error::msg)?;
            anyhow::ensure!(
                output.status.success() && !output.stdout.is_empty(),
                t("gpui.ui.cannot_decode_this_sound")
            );
            Ok(output.stdout)
        })
        .await??;
        let path = self
            .directory
            .join("voice-cues")
            .join(format!("{key}-{}.pcm", uuid::Uuid::new_v4()));
        crate::config::private_write(&path, &samples)?;
        self.events
            .send(Event::CueImported {
                key,
                settings: CueSettings {
                    path: Some(path.to_string_lossy().into()),
                    label: Some(label),
                    gain: if gain.is_finite() {
                        gain.clamp(0., 3.)
                    } else {
                        0.7
                    },
                },
            })
            .await?;
        Ok(())
    }
    pub fn preview_cue(&self, key: &str) -> Result<()> {
        #[cfg(feature = "native-voice")]
        {
            let cue = crate::cues::Cue::from_key(key).context("invalid cue")?;
            self.voice.preview_cue(cue);
            Ok(())
        }
        #[cfg(not(feature = "native-voice"))]
        {
            let _ = key;
            anyhow::bail!(t("gpui.ui.this_build_does_not_include_the_voice_engine"));
        }
    }
    pub async fn test_speaker(&self) -> Result<()> {
        #[cfg(feature = "native-voice")]
        {
            self.voice.test_speaker().await
        }
        #[cfg(not(feature = "native-voice"))]
        {
            anyhow::bail!(t("gpui.ui.this_build_does_not_include_the_voice_engine"));
        }
    }
}
