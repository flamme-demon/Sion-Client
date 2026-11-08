use super::*;

impl SionApp {
    pub(super) fn render_advanced_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let data = self
            .overlay
            .as_ref()
            .map(|o| o.data.clone())
            .unwrap_or_default();
        let p = self.palette;
        let mut body = div().flex().flex_col().gap(px(16.));
        for (tool, label, hint, path) in [
            (
                "ffmpeg",
                "gpui.settings.ffmpegPath",
                "gpui.settings.ffmpegHint",
                &self.preferences.ffmpeg_path,
            ),
            (
                "yt-dlp",
                "gpui.settings.ytdlpPath",
                "gpui.settings.ytdlpHint",
                &self.preferences.ytdlp_path,
            ),
        ] {
            let status = &data["tools"][tool];
            let mut card = self
                .settings_card()
                .gap(px(8.))
                .child(div().text_size(px(13.)).child(t(label)))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.outline)
                        .line_height(relative(1.4))
                        .child(t(hint)),
                )
                .child(
                    div()
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(p.outline_variant)
                        .bg(p.high)
                        .text_size(px(12.))
                        .text_ellipsis()
                        .child(if path.is_empty() {
                            t("settings.defaultDevice").to_owned()
                        } else {
                            path.clone()
                        }),
                )
                .child(self.settings_small_button(
                    SharedString::from(format!("settings-pick-{tool}")),
                    t("tts.settings.browse"),
                    UiAction::Native("settings-tool-pick", json!({"tool":tool})),
                    cx,
                ));
            if !path.is_empty() {
                card = card.child(self.settings_small_button(
                    SharedString::from(format!("settings-reset-{tool}")),
                    t("common.reset"),
                    UiAction::Native("settings-tool-reset", json!({"tool":tool})),
                    cx,
                ));
            }
            if let Some(available) = status["available"].as_bool() {
                card = card.child(
                    div()
                        .text_size(px(11.))
                        .text_color(if available { p.green } else { p.error })
                        .child(if available {
                            status["version"].as_str().unwrap_or(tool).to_owned()
                        } else {
                            t("gpui.settings.toolMissing").into()
                        }),
                );
            }
            body = body.child(card);
        }
        let mut tts = self
            .settings_card()
            .gap(px(8.))
            .child(div().text_size(px(13.)).child(t("tts.settings.title")))
            .child(self.caption(t("tts.settings.hint")))
            .child(
                div().text_size(px(11.)).text_color(p.outline).child(
                    self.preferences
                        .tts_engine
                        .clone()
                        .or_else(|| data["tts_engine"].as_str().map(str::to_owned))
                        .unwrap_or_else(|| t("gpui.ui.no_audio_cpp_engine_selected").into()),
                ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        self.settings_small_button(
                            "advanced-tts-pick",
                            t("tts.settings.browse"),
                            UiAction::Native("tts-pick-engine", Value::Null),
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(
                        self.settings_small_button(
                            "advanced-tts-engine",
                            t("gpui.ui.install_audio_cpp"),
                            UiAction::Native("tts-engine", Value::Null),
                            cx,
                        )
                        .flex_1(),
                    ),
            );
        if let Some(models) = data["tts"].as_array() {
            for model in models {
                let id = model["id"].as_str().unwrap_or_default();
                let installed = model["installed"].as_bool() == Some(true);
                let shared = installed && !self.owns_model(model["path"].as_str());
                tts = tts.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .child(id.to_owned()),
                        )
                        .child(
                            self.settings_small_button(
                                SharedString::from(format!("advanced-tts-{id}")),
                                t(if installed {
                                    if shared {
                                        "settings.assetDownloaded"
                                    } else {
                                        "tts.settings.delete"
                                    }
                                } else {
                                    "update.download"
                                }),
                                if shared {
                                    UiAction::Noop
                                } else {
                                    UiAction::Native(
                                        if installed { "tts-delete" } else { "tts-model" },
                                        json!({"model":id}),
                                    )
                                },
                                cx,
                            )
                            .flex_none(),
                        ),
                );
            }
        }
        body = body.child(tts).child(
            self.settings_card()
                .gap(px(8.))
                .child(div().text_size(px(13.)).child(t("gpui.ui.summaries")))
                .child(self.caption(t(
                    "gpui.ui.the_summary_model_uses_about_2_5_gb_generation_runs_on_this_computer",
                )))
                .child(self.settings_small_button(
                    "advanced-summary-engine",
                    t(if data["summary"]["llama"].is_string() {
                        "gpui.ui.llama_cpp_engine_installed_update"
                    } else {
                        "gpui.ui.install_llama_cpp"
                    }),
                    UiAction::Native("summary-engine", Value::Null),
                    cx,
                ))
                .child(self.settings_small_button(
                    "advanced-summary-model",
                    t(if data["summary"]["model"].is_string() {
                        "gpui.ui.model_installed"
                    } else {
                        "gpui.ui.download_the_summary_model"
                    }),
                    if data["summary"]["model"].is_string() {
                        UiAction::Noop
                    } else {
                        UiAction::Native("summary-model", Value::Null)
                    },
                    cx,
                ))
                .child(self.settings_small_button(
                    "advanced-models",
                    t("gpui.ui.manage_models"),
                    UiAction::Page(Page::Models),
                    cx,
                )),
        );
        body = body.child(
            self.settings_card()
                .gap(px(10.))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t("diagnostic.title")),
                )
                .child(self.caption(t("gpui.settings.diagnosticHint")))
                .child(self.settings_small_button(
                    "advanced-diagnostic",
                    t("diagnostic.export"),
                    UiAction::Native("settings-diagnostic-export", Value::Null),
                    cx,
                )),
        );
        body.child(
            div()
                .text_size(px(11.))
                .text_color(p.outline)
                .text_center()
                .child(t_args(
                    "gpui.gpuiVersion",
                    &[("version", env!("CARGO_PKG_VERSION").into())],
                )),
        )
        .into_any_element()
    }
}
