use super::*;

impl SionApp {
    pub(super) fn advanced_section(command: &str, fields: &Value) -> &'static str {
        if command.starts_with("settings-diagnostic-") {
            "diagnostic"
        } else if command == "settings-cache-purge" {
            "purge"
        } else if command == "settings-tauri-import" {
            "tauri-import"
        } else if command.starts_with("settings-ytdlp-") || fields["tool"] == "yt-dlp" {
            "yt-dlp"
        } else if command.starts_with("tts-") {
            "tts"
        } else {
            "summary"
        }
    }

    pub(super) fn local_advanced_response(&self, event: &Event) -> bool {
        if matches!(event, Event::ToolPath { .. }) {
            return self
                .overlay
                .as_ref()
                .is_some_and(|o| matches!(o.kind, OverlayKind::Page(Page::About)));
        }
        let id = match event {
            Event::Completed { id, data } if data["settings_patch"] == true => Some(*id),
            Event::Failed { id: Some(id), .. } | Event::Progress { id, .. } => Some(*id),
            _ => None,
        };
        id.is_some_and(|id| {
            self.overlay.as_ref().is_some_and(|o| {
                o.request == Some(id) && matches!(o.kind, OverlayKind::Page(Page::About))
            })
        })
    }
    pub(super) fn preview_advanced_action(
        &mut self,
        command: &str,
        fields: &Value,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        #[cfg(debug_assertions)]
        {
            if !self
                .overlay
                .as_ref()
                .is_some_and(|o| matches!(o.kind, OverlayKind::Page(Page::About)))
            {
                return;
            }
            if matches!(command, "settings-tool-set" | "settings-tool-reset") {
                let path = if command == "settings-tool-reset" {
                    String::new()
                } else {
                    fields["path"].as_str().unwrap_or_default().into()
                };
                self.receive(
                    Event::ToolPath {
                        tool: fields["tool"].as_str().unwrap_or_default().into(),
                        path,
                    },
                    _window,
                    _cx,
                );
            }
            let id = self.next_request();
            let mut data = json!({"settings_patch":true});
            let mut failure = false;
            let Some(overlay) = &mut self.overlay else {
                return;
            };
            match command {
                "settings-tool-set" | "settings-tool-reset" => {
                    data["tools"] = overlay.data["tools"].clone();
                }
                "settings-diagnostic-mode" => {
                    data["diagnostic"] = overlay.data["diagnostic"].clone();
                    data["diagnostic"]["actif"] = fields["active"].clone();
                    data["diagnostic"]["expire_a"] = if fields["active"] == true {
                        json!(chrono::Utc::now().timestamp() + 3600)
                    } else {
                        json!(0)
                    };
                }
                "settings-tool-versions" => {
                    if fields["tool"] == "llama" {
                        data["llama_versions"] =
                            json!({"current":"b10000","latest":"b10001","checked":true});
                    } else {
                        data["tools"] = overlay.data["tools"].clone();
                        data["tools"]["yt-dlp"]["latest"] = "2026.02.01".into();
                        data["tools"]["yt-dlp"]["checked"] = true.into();
                    }
                }
                "settings-ytdlp-install" => {
                    let retried = overlay.flags.entry("fixture-install-retried").or_default();
                    failure = !*retried;
                    *retried = true;
                    data["settings_message"] = t("gpui.advanced.toolInstalled").into();
                }
                "settings-diagnostic-export" => {
                    data["settings_message"] = "ZIP — aperçu simulé".into();
                }
                "settings-cache-purge" => {
                    overlay.data["settings_section"] = "purge".into();
                    overlay.request = Some(id);
                    overlay.error = None;
                    overlay.success = None;
                    self.backend.dispatch(Action::Native {
                        id,
                        command: command.into(),
                        fields: fields.clone(),
                    });
                    return;
                }
                _ => return,
            }
            overlay.request = Some(id);
            overlay.error = None;
            overlay.success = Some("50 %".into());
            overlay.data["settings_section"] = Self::advanced_section(command, fields).into();
            overlay
                .data
                .as_object_mut()
                .unwrap()
                .remove("settings_message");
            let command = command.to_owned();
            let fields = fields.clone();
            let directory = self.backend.directory.clone();
            let events = self.backend.events.clone();
            self.backend.runtime.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(350)).await;
                let _ = crate::config::private_write(
                    &directory.join("preview-advanced-action.json"),
                    json!({"command":command,"fields":fields})
                        .to_string()
                        .as_bytes(),
                );
                let _ = events
                    .send(if failure {
                        Event::Failed {
                            id: Some(id),
                            message: "Installation — erreur simulée".into(),
                        }
                    } else {
                        Event::Completed { id, data }
                    })
                    .await;
            });
        }
        #[cfg(not(debug_assertions))]
        let _ = (command, fields);
    }
    pub(super) fn render_advanced_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let data = self
            .overlay
            .as_ref()
            .map(|o| o.data.clone())
            .unwrap_or_default();
        let p = self.palette;
        let busy = self.overlay.as_ref().is_some_and(|o| o.request.is_some());
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                self.settings_card()
                    .gap(px(14.))
                    .child(
                        img("sion/logo-texte.webp")
                            .w(px(180.))
                            .h(px(60.))
                            .object_fit(ObjectFit::Contain),
                    )
                    .child(self.advanced_title("update.title"))
                    .child(self.caption(t_args(
                        "update.current",
                        &[("version", env!("CARGO_PKG_VERSION").into())],
                    )))
                    .child(self.caption(t("gpui.advanced.updateUnavailable")))
                    .child(self.record_bounds("advanced-update-card")),
            )
            .child(self.render_diagnostic_card(&data, busy, cx))
            .child(self.render_video_module_card(&data));
        let mut tts = self
            .settings_card()
            .gap(px(8.))
            .child(self.advanced_title("tts.settings.title"))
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
                        self.asset_control("advanced-tts-engine", "tts-engine", "", cx)
                            .flex_1(),
                    ),
            );
        if let Some(models) = data["tts"].as_array() {
            for model in models {
                let id = model["id"].as_str().unwrap_or_default();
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
                            self.asset_control(
                                SharedString::from(format!("advanced-tts-{id}")),
                                "tts",
                                id,
                                cx,
                            )
                            .flex_none(),
                        ),
                );
            }
        }
        body = body.child(tts.child(self.record_bounds("advanced-tts-card")).child(self.advanced_feedback_for("tts")))
            .child(self.render_tool_card("yt-dlp", &data, busy, cx)).child(
            self.settings_card()
                .gap(px(8.))
                .child(self.advanced_title("gpui.ui.summaries"))
                .child(self.record_bounds("advanced-summary-card"))
                .child(self.advanced_feedback_for("summary"))
                .child(self.render_tool_versions("llama", &data["llama_versions"], busy, cx))
                .child(self.caption(t(
                    "gpui.ui.the_summary_model_uses_about_2_5_gb_generation_runs_on_this_computer",
                )))
                .child(self.asset_control("advanced-summary-engine", "summary-engine", "", cx))
                .child(self.asset_control("advanced-summary-model", "summary-model", "", cx))
                .child(self.settings_small_button(
                    "advanced-models",
                    t("gpui.ui.manage_models"),
                    UiAction::Page(Page::Models),
                    cx,
                )),
        );
        let confirm = self
            .overlay
            .as_ref()
            .is_some_and(|o| o.flags.get("purge-confirm") == Some(&true));
        let mut purge = self
            .settings_card()
            .gap(px(10.))
            .child(self.advanced_title("settings.purgeCache"))
            .child(self.caption(t("gpui.advanced.cacheHint")))
            .child(self.record_bounds("advanced-purge-card"));
        if confirm {
            purge = purge
                .child(self.caption(t("settings.purgeCacheConfirm")))
                .child(
                    self.advanced_button(
                        "advanced-purge-confirm",
                        "settings.purgeCache",
                        UiAction::Native("settings-cache-purge", Value::Null),
                        busy,
                        cx,
                    )
                    .bg(p.error_container)
                    .text_color(p.error),
                )
                .child(self.advanced_button(
                    "advanced-purge-cancel",
                    "common.cancel",
                    UiAction::Check("purge-confirm"),
                    busy,
                    cx,
                ));
        } else {
            purge = purge.child(
                self.advanced_button(
                    "advanced-purge",
                    "settings.purgeCache",
                    UiAction::Check("purge-confirm"),
                    busy,
                    cx,
                )
                .bg(p.error_container)
                .text_color(p.error),
            );
        }
        body = body
            .child(self.render_tauri_import_card(busy, cx))
            .child(purge.child(self.advanced_feedback_for("purge")))
            // « Disposition avancée » : les trois cartes de l'ancienne page
            // Disposition, repliées en bas de l'onglet, état gardé pour la
            // session.
            .child(self.layout_advanced_section(self.disposition_advanced_open, cx));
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
    fn advanced_title(&self, key: &'static str) -> Div {
        div()
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(relative(1.4))
            .child(t(key))
    }
    fn advanced_button(
        &self,
        id: &'static str,
        label: &'static str,
        action: UiAction,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.settings_small_button(id, t(label), if busy { UiAction::Noop } else { action }, cx)
            .rounded(px(10.))
            .text_size(px(13.))
            .when(busy, |d| d.opacity(0.5))
    }
    fn advanced_feedback_for(&self, section: &str) -> Div {
        let mut feedback = div().flex().flex_col().gap(px(8.)).flex_shrink_0();
        if let Some(overlay) = self
            .overlay
            .as_ref()
            .filter(|o| o.data["settings_section"] == section)
        {
            if let Some(error) = &overlay.error {
                feedback = feedback.child(
                    div()
                        .text_size(px(12.))
                        .text_color(self.palette.error)
                        .child(error.clone()),
                );
            }
            if overlay.request.is_some() {
                feedback = feedback.child(
                    self.caption(
                        overlay
                            .success
                            .clone()
                            .unwrap_or_else(|| t("gpui.ui.loading").into()),
                    ),
                );
            } else if let Some(message) = overlay.data["settings_message"].as_str() {
                feedback = feedback.child(
                    div()
                        .text_size(px(12.))
                        .text_color(self.palette.green)
                        .child(message.to_owned()),
                );
            }
        }
        feedback.child(self.record_bounds(&format!("advanced-feedback-{section}")))
    }
    fn render_diagnostic_card(&self, data: &Value, busy: bool, cx: &mut Context<Self>) -> Div {
        let status = &data["diagnostic"];
        let expires = status["expire_a"].as_u64().unwrap_or(0);
        let active = status["actif"].as_bool() == Some(true)
            && expires > chrono::Utc::now().timestamp().max(0) as u64;
        let ready = status.is_object();
        let blocked = busy || !ready;
        let p = self.palette;
        let mut card = self
            .settings_card()
            .gap(px(12.))
            .child(self.record_bounds("advanced-diagnostic-card"))
            .child(self.advanced_title("diagnostic.title"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_size(px(14.)).child(t("diagnostic.verboseTitle")))
                            .child(
                                div()
                                    .pt(px(4.))
                                    .text_size(px(12.))
                                    .line_height(relative(1.5))
                                    .text_color(p.muted)
                                    .child(t("diagnostic.hint")),
                            ),
                    )
                    .child({
                        let toggle_hover = if active {
                            self.hover_fill(p.accent)
                        } else {
                            p.highest
                        };
                        self.bare_control(
                            "advanced-diagnostic-mode",
                            if blocked {
                                UiAction::Noop
                            } else {
                                UiAction::Native(
                                    "settings-diagnostic-mode",
                                    json!({"active":!active}),
                                )
                            },
                            cx,
                        )
                        .relative()
                        .w(px(44.))
                        .h(px(24.))
                        .rounded_full()
                        .bg(if active { p.accent } else { p.high })
                        .hover(move |style| style.bg(toggle_hover))
                        .when(blocked, |d| d.opacity(0.5))
                        .child(
                            div()
                                .absolute()
                                .top(px(3.))
                                .left(px(if active { 23. } else { 3. }))
                                .size(px(18.))
                                .rounded_full()
                                .bg(if active { p.on_accent } else { p.muted }),
                        )
                        .child(self.record_bounds("advanced-diagnostic-mode"))
                    }),
            )
            .child(self.caption(if !ready {
                t("gpui.ui.loading").into()
            } else if active {
                let time = chrono::DateTime::from_timestamp(expires as i64, 0)
                    .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
                    .unwrap_or_default();
                t_args("diagnostic.enabledUntil", &[("time", time)])
            } else {
                t("diagnostic.disabled").into()
            }));
        if status["plateforme"] == "linux" {
            card = card.child(self.caption(t(if status["capture_disponible"] == true {
                "diagnostic.linuxAvailable"
            } else {
                "diagnostic.linuxUnavailable"
            })));
        }
        if let Some(error) = status["capture_erreur"].as_str() {
            card =
                card.child(self.caption(format!("{} {error}", t("diagnostic.linuxAccessError"))));
        }
        let reports = status["rapports"].as_u64().unwrap_or(0);
        let include = self
            .overlay
            .as_ref()
            .is_some_and(|o| o.flags.get("diagnostic-reports") == Some(&true));
        if reports > 0 {
            card = card
                .child(self.caption(t_args(
                    "diagnostic.reports",
                    &[
                        ("count", reports.to_string()),
                        (
                            "size",
                            format!(
                                "{:.1}",
                                status["taille_rapports"].as_u64().unwrap_or(0) as f64 / 1048576.
                            ),
                        ),
                    ],
                )))
                .child(
                    self.control(
                        "advanced-diagnostic-reports",
                        if blocked {
                            UiAction::Noop
                        } else {
                            UiAction::Check("diagnostic-reports")
                        },
                        cx,
                    )
                    .relative()
                    .w_full()
                    .justify_start()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .when(blocked, |d| d.opacity(0.5))
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(px(16.))
                            .rounded(px(3.))
                            .border_1()
                            .border_color(if include { p.accent } else { p.outline })
                            .when(include, |d| {
                                d.bg(p.accent).child(
                                    Icon::new(gpui_component::IconName::Check)
                                        .size(px(14.))
                                        .text_color(p.on_accent),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .line_height(relative(1.4))
                            .child(t("diagnostic.includeReports")),
                    )
                    .child(self.record_bounds("advanced-diagnostic-reports")),
                );
            if include {
                card = card.child(self.caption(t("diagnostic.memoryPrivacy")));
            }
        }
        card.child(
            self.advanced_button(
                "advanced-diagnostic",
                "diagnostic.export",
                UiAction::Native(
                    "settings-diagnostic-export",
                    json!({"reports":include && reports > 0}),
                ),
                blocked,
                cx,
            )
            .bg(p.accent)
            .text_color(p.on_accent),
        )
        .child(self.advanced_button(
            "advanced-diagnostic-folder",
            "diagnostic.openLogs",
            UiAction::Native("settings-diagnostic-folder", Value::Null),
            blocked,
            cx,
        ))
        .child(self.caption(t("diagnostic.localHint")))
        .child(self.advanced_feedback_for("diagnostic"))
    }
    /// Read-only card: the media module has no path to choose, no executable to
    /// update. It reports its `sion_video_check_v1` state, the FFmpeg versions
    /// it links and the encoders it can actually open.
    fn render_video_module_card(&self, data: &Value) -> Div {
        let p = self.palette;
        let module = &data["video_module"];
        let ready = module["ok"] == true;
        let state = if ready {
            t("gpui.settings.videoModuleReady").to_owned()
        } else {
            t_args(
                "gpui.settings.videoModuleFailed",
                &[(
                    "error",
                    module["error"]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| t("gpui.settings.videoModuleUnknown").to_owned()),
                )],
            )
        };
        let mut card = self
            .settings_card()
            .gap(px(8.))
            .child(self.record_bounds("advanced-video-module-card"))
            .child(
                div()
                    .text_size(px(13.))
                    .child(t("gpui.settings.videoModuleTitle")),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(if ready { p.green } else { p.error })
                    .child(state),
            )
            .child(self.caption(t("gpui.settings.videoModuleHint")));
        if ready {
            let libraries = &module["libraries"];
            let version = |name: &str| {
                libraries[name]
                    .as_str()
                    .unwrap_or(t("gpui.settings.videoModuleUnknown"))
            };
            card = card.child(self.caption(t_args(
                "gpui.settings.videoModuleLibraries",
                &[
                    ("avcodec", version("avcodec").to_owned()),
                    ("avformat", version("avformat").to_owned()),
                    ("avdevice", version("avdevice").to_owned()),
                ],
            )));
            let encoders = usable_encoders(module);
            let encoders = if encoders.is_empty() {
                format!(
                    "{} — {}",
                    t("gpui.settings.videoModuleNoEncoders"),
                    module["encoders_error"]
                        .as_str()
                        .unwrap_or(t("gpui.settings.videoModuleUnknown"))
                )
            } else {
                t_args(
                    "gpui.settings.videoModuleEncoders",
                    &[("encoders", encoders.join(" · "))],
                )
            };
            card = card.child(self.caption(encoders));
        }
        card.child(self.record_bounds("advanced-video-module-state"))
    }
    fn render_tauri_import_card(&self, busy: bool, cx: &mut Context<Self>) -> Div {
        let has_session = self
            .backend
            .directory
            .join("matrix")
            .join("session.json")
            .is_file();
        let mut card = self
            .settings_card()
            .gap(px(8.))
            .child(self.record_bounds("advanced-tauri-import-card"))
            .child(self.advanced_title("gpui.tauriImport.title"))
            .child(self.caption(t("gpui.tauriImport.hint")))
            .child(self.advanced_button(
                "advanced-tauri-import",
                "gpui.tauriImport.button",
                UiAction::Native("settings-tauri-import", Value::Null),
                busy,
                cx,
            ));
        if has_session {
            card = card.child(self.caption(t("gpui.tauriImport.sessionPresent")));
        }
        card.child(self.advanced_feedback_for("tauri-import"))
    }
    fn render_tool_card(
        &self,
        tool: &'static str,
        data: &Value,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let (title, hint, path) = (
            "gpui.settings.ytdlpPath",
            "gpui.settings.ytdlpHint",
            &self.preferences.ytdlp_path,
        );
        let status = &data["tools"][tool];
        let p = self.palette;
        let field = self
            .overlay
            .as_ref()
            .and_then(|o| o.fields.iter().find(|f| f.key == tool));
        let value = field
            .map(|f| f.input.read(cx).value().to_string())
            .unwrap_or_else(|| path.clone());
        let path_input = div()
            .relative()
            .h(px(36.))
            .w_full()
            .child(self.record_bounds(&format!("advanced-path-{tool}")))
            .when_some(field, |d, f| {
                d.child(Input::new(&f.input).disabled(busy).w_full())
            });
        let mut card = self
            .settings_card()
            .gap(px(8.))
            .child(self.record_bounds(&format!("advanced-{tool}-card")))
            .child(div().text_size(px(13.)).child(t(title)))
            .child(path_input)
            .child(self.settings_small_button(
                SharedString::from(format!("settings-pick-{tool}")),
                t("tts.settings.browse"),
                if busy {
                    UiAction::Noop
                } else {
                    UiAction::Native("settings-tool-pick", json!({"tool":tool}))
                },
                cx,
            ))
            .child(self.caption(t(hint)));
        if value != *path {
            card = card.child(self.settings_small_button(
                SharedString::from(format!("settings-apply-{tool}")),
                t("common.save"),
                if busy {
                    UiAction::Noop
                } else {
                    UiAction::Native("settings-tool-set", json!({"tool":tool,"path":value}))
                },
                cx,
            ));
        }
        if !path.is_empty() {
            card = card.child(self.settings_small_button(
                SharedString::from(format!("settings-reset-{tool}")),
                t("common.reset"),
                if busy {
                    UiAction::Noop
                } else {
                    UiAction::Native("settings-tool-reset", json!({"tool":tool}))
                },
                cx,
            ));
        }
        if let Some(available) = status["available"].as_bool() {
            card = card.child(
                div()
                    .text_size(px(11.))
                    .text_color(if available { p.green } else { p.error })
                    .child(if available {
                        format!(
                            "{} — {}",
                            status["path"].as_str().unwrap_or(tool),
                            status["version"].as_str().unwrap_or(tool)
                        )
                    } else {
                        t("gpui.settings.toolMissing").into()
                    }),
            );
        }
        if tool == "yt-dlp" {
            card = card
                .child(self.render_tool_versions(tool, status, busy, cx))
                .child(self.advanced_button(
                    "advanced-ytdlp-install",
                    "gpui.advanced.installYtdlp",
                    UiAction::Native("settings-ytdlp-install", Value::Null),
                    busy,
                    cx,
                ));
            if !path.is_empty() {
                card = card.child(self.caption(t("gpui.advanced.overrideKept")));
            }
        }
        card.child(self.advanced_feedback_for(tool))
    }
    fn render_tool_versions(
        &self,
        tool: &'static str,
        status: &Value,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = div().flex().flex_col().gap(px(8.));
        if status["checked"] == true {
            body = body.child(
                self.caption(if let Some(latest) = status["latest"].as_str() {
                    t_args("gpui.advanced.latestVersion", &[("version", latest.into())])
                } else {
                    t("gpui.advanced.latestUnavailable").into()
                }),
            );
            if let Some(current) = status["current"].as_str() {
                body = body.child(self.caption(t_args(
                    "gpui.advanced.localVersion",
                    &[("version", current.into())],
                )));
            }
        }
        body.child(self.advanced_button(
            if tool == "llama" {
                "advanced-llama-versions"
            } else {
                "advanced-ytdlp-versions"
            },
            "gpui.advanced.checkVersions",
            UiAction::Native("settings-tool-versions", json!({"tool":tool})),
            busy,
            cx,
        ))
    }
}

/// Usable encoders as codec labels, not build names: `libsvtav1` and
/// `libaom-av1` both answer "AV1", and the read-only card has one entry per
/// codec the conversion policy can actually reach.
fn usable_encoders(module: &Value) -> Vec<String> {
    let mut labels: Vec<String> = Vec::new();
    for kind in ["video", "audio"] {
        for entry in module[kind].as_array().into_iter().flatten() {
            if entry["usable"] != true {
                continue;
            }
            let codec = entry["codec"].as_str().unwrap_or_default();
            let label = match codec {
                "av1" => "AV1",
                "h264" => "H.264",
                "hevc" => "HEVC",
                "mpeg4" => "MPEG-4",
                "aac" => "AAC",
                "opus" => "Opus",
                other => other,
            };
            if !labels.iter().any(|known| known == label) {
                labels.push(label.to_owned());
            }
        }
    }
    labels
}

#[cfg(test)]
mod module_card_tests {
    // Pas de `use super::*` : le prélude de GPUI exporte un attribut `test`.
    use super::usable_encoders;
    use serde_json::json;

    #[test]
    fn module_card_lists_each_usable_codec_once() {
        let module = json!({
            "ok": true,
            "video": [
                {"name":"libsvtav1","codec":"av1","usable":true,"error":null},
                {"name":"libaom-av1","codec":"av1","usable":true,"error":null},
                {"name":"libopenh264","codec":"h264","usable":false,"error":"absent"},
                {"name":"mpeg4","codec":"mpeg4","usable":true,"error":null}
            ],
            "audio": [
                {"name":"aac","codec":"aac","usable":true,"error":null},
                {"name":"libopus","codec":"opus","usable":true,"error":null}
            ]
        });
        assert_eq!(
            usable_encoders(&module),
            vec![
                "AV1".to_owned(),
                "MPEG-4".to_owned(),
                "AAC".to_owned(),
                "Opus".to_owned()
            ]
        );
        assert!(usable_encoders(&json!({"ok": false})).is_empty());
        assert!(usable_encoders(&json!({"ok": true, "video": [], "audio": []})).is_empty());
    }
}
