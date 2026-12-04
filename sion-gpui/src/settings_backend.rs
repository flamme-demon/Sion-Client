//! Local settings operations, never Matrix mutations.
use crate::{
    backend::{Backend, Event},
    config::{CueSettings, VOICE_CUES},
    i18n::t,
};
use anyhow::{Context, Result};
use std::{path::PathBuf, time::Duration};

impl Backend {
    pub async fn local_settings_status(&self) -> Result<serde_json::Value> {
        let diagnostic = self.diagnostic.clone();
        let (tools, diagnostic) = tokio::try_join!(crate::tools::settings_status(), async move {
            tokio::task::spawn_blocking(move || diagnostic.state()).await?
        })?;
        // The media module is not a tool: it has no path and no update. Its
        // state is read from the module itself (same `check_v1` gate as
        // playback) and shown read-only in Settings > Advanced.
        let video_module = tokio::task::spawn_blocking(crate::video_loader::status)
            .await
            .unwrap_or_else(|error| {
                serde_json::json!({"ok":false,"error":format!("Video module status failed: {error}")})
            });
        // La reprise 2.0 ne s'offre que tant qu'un profil 2.0 existe ici sans
        // avoir jamais été repris (automatiquement ou à la main).
        let directory = self.directory.clone();
        let tauri_import_offered = tokio::task::spawn_blocking(move || {
            crate::tauri_import::TauriProfile::locate().is_some()
                && !directory.join(crate::tauri_import::MARQUEUR).is_file()
        })
        .await
        .unwrap_or(false);
        let mut data = serde_json::json!({"tools":tools,"video_module":video_module,"diagnostic":diagnostic,"models_supported":cfg!(feature = "local-inference"),"tauri_import_offered":tauri_import_offered});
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
                anyhow::ensure!(matches!(tool, "yt-dlp"), "invalid tool");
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
                data["tools"] = crate::tools::settings_status().await?;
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
                data["tools"] = crate::tools::settings_status().await?;
                data["settings_message"] = t("gpui.advanced.toolInstalled").into();
            }
            "settings-tool-versions" => match fields["tool"].as_str() {
                Some("yt-dlp") => {
                    data["tools"] = crate::tools::settings_status().await?;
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
                    let tools = crate::tools::settings_status().await?;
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
            "settings-tauri-import" => {
                let outcome = crate::tauri_import::reprise_manuelle(
                    &self.directory,
                    self.preferences_snapshot(),
                )
                .await?;
                data["tauri_import"] = serde_json::to_value(&outcome.report)?;
                data["settings_message"] = outcome.report.banner_message().into();
                self.events
                    .send(Event::TauriImported {
                        preferences: Box::new(outcome.preferences),
                        report: outcome.report,
                    })
                    .await?;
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
        // Adresse tapée par l'utilisateur lui-même : son propre réseau local
        // (NAS, serveur maison) reste permis, contrairement aux médias venus
        // des messages des autres.
        let bytes = tokio::time::timeout(
            Duration::from_secs(30),
            crate::backend::download_http(&url, true),
        )
        .await??;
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
            let module = crate::video_loader::available()
                .context(t("gpui.ui.native_video_module_required"))?;
            let stopped = std::sync::atomic::AtomicBool::new(false);
            let mut pcm = Vec::new();
            module
                .decode_audio(&source, 0, 5_000, 1, 48_000, &stopped, |samples, _| {
                    pcm.extend_from_slice(samples);
                    true
                })
                .context(t("gpui.ui.cannot_decode_this_sound"))?;
            anyhow::ensure!(!pcm.is_empty(), t("gpui.ui.cannot_decode_this_sound"));
            let mut bytes = Vec::with_capacity(pcm.len() * 2);
            for sample in pcm {
                bytes.extend_from_slice(&sample.to_le_bytes());
            }
            Ok(bytes)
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
