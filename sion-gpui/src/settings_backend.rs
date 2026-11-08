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
    pub async fn local_setting(
        &self,
        id: u64,
        command: &str,
        fields: serde_json::Value,
    ) -> Result<()> {
        match command {
            "settings-tool-pick" | "settings-tool-reset" => {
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
            }
            "settings-diagnostic-export" => {
                let tools = crate::tools::status().await?;
                if let Some(file) = rfd::AsyncFileDialog::new()
                    .set_file_name("sion-diagnostic.json")
                    .save_file()
                    .await
                {
                    file.write(&serde_json::to_vec_pretty(&serde_json::json!({"format":1,"client":"Sion GPUI","version":env!("CARGO_PKG_VERSION"),"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"native_voice":cfg!(feature="native-voice"),"local_inference":cfg!(feature="local-inference"),"tools":tools}))?).await?;
                }
            }
            _ => anyhow::bail!("invalid local setting"),
        }
        let data = serde_json::json!({"tools":crate::tools::status().await?});
        #[cfg(feature = "local-inference")]
        let data = {
            let mut data = data;
            let models = self.inference_status().await?;
            for (key, value) in models.as_object().into_iter().flatten() {
                data[key] = value.clone();
            }
            data
        };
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
