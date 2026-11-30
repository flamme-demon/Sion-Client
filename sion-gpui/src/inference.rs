use crate::backend::{Backend, Event};
use crate::i18n::t;
use anyhow::{Context as _, Result};
use serde_json::{Value, json};
use sion_inference::{asr_assets, summarize, tts};

impl Backend {
    fn inference_context(&self, id: u64) -> sion_inference::Context {
        let events = self.events.clone();
        crate::model_storage::context(self.directory.clone(), move |operation, value| {
            // Une étape de résumé porte deux nombres : elle voyage dans le nom
            // de l'opération (`summary-stage:2/4`), que seul le compte-rendu
            // corrélé à cet id lit.
            let operation = match (
                operation,
                value["stage"].as_u64(),
                value["total"].as_u64(),
            ) {
                ("summary-stage", Some(stage), Some(total)) => {
                    format!("summary-stage:{stage}/{total}")
                }
                _ => operation.to_owned(),
            };
            let _ = events.try_send(Event::Progress {
                id,
                operation,
                percent: value.as_u64().unwrap_or_default().min(100),
            });
        })
    }

    pub async fn inference_status(&self) -> Result<Value> {
        let context = self.inference_context(0);
        let preferences = self.preferences_snapshot();
        let summary = summarize::detect_summary_assets(context.clone())
            .await
            .map_err(anyhow::Error::msg)?;
        let asr = ["whisper-base", "whisper-small", "whisper-medium", "parakeet-v3"].map(|id| {
            json!({ "id": id, "path": crate::model_storage::asr_path(&context, &preferences, id) })
        });
        let engine = tts::detect_tts_engine(context.clone(), preferences.tts_engine).await;
        Ok(
            json!({"models_ready":true,"models_supported":true,"summary": summary, "tts": tts::list_tts_models(context), "tts_engine":engine,"asr": asr }),
        )
    }

    pub async fn native_inference(&self, id: u64, command: &str, fields: Value) -> Result<()> {
        let context = self.inference_context(id);
        let text = |key: &str| fields[key].as_str().unwrap_or_default().to_owned();
        let request_id = format!("gpui-native-{id}");
        let data = match command {
            "cancel" => {
                let request_id = text("request");
                tts::cancel_tts_generation(request_id.clone());
                summarize::cancel_summary_generation(request_id);
                return Ok(());
            }
            "tts-pick-engine" => {
                if let Some(path) = tts::pick_tts_engine_path().await {
                    let path = tts::detect_tts_engine(context, Some(path))
                        .await
                        .context(t("gpui.ui.this_file_is_not_a_usable_audio_cpp_engine"))?;
                    self.events.send(Event::TtsEngine(path)).await?;
                }
                self.inference_status().await?
            }
            "tts-generate" => {
                let reference_directory = tempfile::tempdir()?;
                let reference = if let Some(mxc) = fields["reference_mxc"]
                    .as_str()
                    .filter(|url| url.starts_with("mxc://"))
                {
                    let path = reference_directory.path().join("reference.audio");
                    let bytes = self.core.media(mxc, false).await?;
                    crate::config::private_write(&path, &bytes)?;
                    path
                } else {
                    let Some(reference) = rfd::AsyncFileDialog::new()
                        .set_title(t("gpui.ui.choose_the_reference_voice_clip"))
                        .add_filter("Audio", &["wav", "ogg", "mp3", "flac", "m4a"])
                        .pick_file()
                        .await
                    else {
                        self.events
                            .send(Event::Failed {
                                id: Some(id),
                                message: t("gpui.ui.reference_clip_selection_canceled").into(),
                            })
                            .await?;
                        return Ok(());
                    };
                    reference.path().to_path_buf()
                };
                let path = tts::tts_generate(
                    context,
                    text("model"),
                    text("text"),
                    reference.to_string_lossy().into(),
                    Some(text("reference")),
                    Some(text("language")),
                    fields["engine"].as_str().map(str::to_owned),
                    Some(request_id),
                )
                .await
                .map_err(anyhow::Error::msg)?;
                json!({ "local_audio": path, "label": text("name"), "model": text("model") })
            }
            "summary-generate" => {
                let transcript = text("transcript");
                anyhow::ensure!(
                    !transcript.trim().is_empty(),
                    t("gpui.ui.no_transcript_to_summarize")
                );
                let summary = summarize::summarize_transcript(
                    context,
                    transcript,
                    "fr".into(),
                    Some(request_id),
                )
                .await
                .map_err(anyhow::Error::msg)?;
                json!({ "summary_text": summary })
            }
            "transcript-summarize" => {
                // Le corpus entier part au moteur : une longue réunion est
                // résumée par parties, plus rien n'est tronqué ici.
                let transcript = text("transcript");
                anyhow::ensure!(
                    !transcript.trim().is_empty(),
                    t("gpui.ui.no_transcript_to_summarize")
                );
                let lang = fields["lang"]
                    .as_str()
                    .filter(|lang| !lang.is_empty())
                    .unwrap_or("fr");
                let summary = summarize::summarize_transcript_with_assets(
                    context,
                    transcript,
                    lang.into(),
                    Some(request_id),
                )
                .await
                .map_err(anyhow::Error::msg)?;
                json!({ "summary_text": summary })
            }
            "tts-publish" => {
                let source = std::path::PathBuf::from(text("local_audio")).canonicalize()?;
                anyhow::ensure!(
                    source.starts_with(self.directory.join("tts-out").canonicalize()?),
                    t("gpui.ui.this_file_is_not_a_voice_generated_by_this_profile")
                );
                let output = source.with_extension("ogg");
                let encode_source = source.clone();
                let encode_output = output.clone();
                tokio::task::spawn_blocking(move || -> Result<()> {
                    let module = crate::video_loader::available()
                        .context(t("gpui.ui.native_video_module_required"))?;
                    let stopped = std::sync::atomic::AtomicBool::new(false);
                    module
                        .encode_audio(&encode_source, &encode_output, "opus", 64, 0, 20_000, &stopped)
                        .context("Conversion du son impossible")
                })
                .await??;
                let bytes = tokio::fs::read(&output).await?;
                let board = fields["board"].as_str().filter(|value| !value.is_empty());
                self.core
                    .ajouter_son_dans(
                        board,
                        bytes,
                        "voix.ogg",
                        "audio/ogg",
                        None,
                        &text("label"),
                        t("tts.settings.title"),
                        Some("🗣️"),
                        1.,
                        None,
                        Some(&text("model")),
                    )
                    .await?;
                self.load_boards(board.map(str::to_owned)).await?;
                self.events
                    .send(Event::Notice(
                        t("gpui.ui.voice_added_to_the_soundboard").into(),
                    ))
                    .await?;
                Value::Null
            }
            _ => {
                // Installations can target the same model directory; serialize
                // them so repeated clicks never race on a .part file.
                static INSTALL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
                let _install = INSTALL.lock().await;
                match command {
                    "summary-engine" => {
                        summarize::download_llama(context)
                            .await
                            .map_err(anyhow::Error::msg)?;
                    }
                    "summary-model" => {
                        summarize::download_summary_model(context)
                            .await
                            .map_err(anyhow::Error::msg)?;
                    }
                    "summary-delete" => {
                        crate::model_storage::remove(
                            &context,
                            &self.inference_status().await?,
                            "summary",
                            "",
                            fields["confirmed_external"] == true,
                        )?;
                    }
                    "summary-model-delete" | "summary-engine-delete" | "tts-engine-delete" => {
                        let kind = command.trim_end_matches("-delete");
                        crate::model_storage::remove(
                            &context,
                            &self.inference_status().await?,
                            kind,
                            "",
                            fields["confirmed_external"] == true,
                        )?;
                        if kind == "tts-engine" {
                            self.events.send(Event::TtsEngine(String::new())).await?;
                        }
                    }
                    "tts-engine" => {
                        let path = tts::download_tts_engine(context)
                            .await
                            .map_err(anyhow::Error::msg)?;
                        self.events.send(Event::TtsEngine(path)).await?;
                    }
                    "tts-model" => {
                        tts::download_tts_model(context, text("model"))
                            .await
                            .map_err(anyhow::Error::msg)?;
                    }
                    "tts-delete" => {
                        crate::model_storage::remove(
                            &context,
                            &self.inference_status().await?,
                            "tts",
                            &text("model"),
                            fields["confirmed_external"] == true,
                        )?;
                    }
                    "asr-model" => {
                        let path = if let Some(path) = crate::model_storage::asr_path(
                            &context,
                            &self.preferences_snapshot(),
                            &text("model"),
                        ) {
                            path
                        } else {
                            asr_assets::download_asr_model(context, text("model"))
                                .await
                                .map_err(anyhow::Error::msg)?
                        };
                        self.events
                            .send(Event::AsrInstalled {
                                preset: text("model"),
                                path: Some(path),
                            })
                            .await?;
                    }
                    "asr-select" => {
                        let path = crate::model_storage::asr_path(
                            &context,
                            &self.preferences_snapshot(),
                            &text("model"),
                        )
                        .context(t("gpui.ui.model_not_installed"))?;
                        self.events
                            .send(Event::AsrInstalled {
                                preset: text("model"),
                                path: Some(path),
                            })
                            .await?;
                    }
                    "asr-delete" => {
                        crate::model_storage::remove(
                            &context,
                            &self.inference_status().await?,
                            "asr",
                            &text("model"),
                            fields["confirmed_external"] == true,
                        )?;
                        self.events
                            .send(Event::AsrInstalled {
                                preset: text("model"),
                                path: crate::model_storage::asr_path(
                                    &context,
                                    &self.preferences_snapshot(),
                                    &text("model"),
                                ),
                            })
                            .await?;
                    }
                    "summary-assets" => {
                        summarize::download_llama(context.clone())
                            .await
                            .map_err(anyhow::Error::msg)?;
                        summarize::download_summary_model(context)
                            .await
                            .map_err(anyhow::Error::msg)?;
                    }
                    _ => anyhow::bail!("Action locale inconnue"),
                }
                self.inference_status().await?
            }
        };
        self.events.send(Event::Completed { id, data }).await?;
        Ok(())
    }
}
