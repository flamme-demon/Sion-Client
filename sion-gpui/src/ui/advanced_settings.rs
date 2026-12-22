use super::*;
use super::settings_kit::KitButton;

/// Morceaux de l'ancien onglet Avancé, répartis entre cinq rubriques.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AdvancedPart {
    Updates,
    Tools,
    Diagnostic,
    Storage,
    Layout,
}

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
                        data["tools"]["yt-dlp"]["outdated"] = (data["tools"]["yt-dlp"]["version"]
                            != "2026.02.01")
                            .into();
                    }
                }
                "settings-ytdlp-install" => {
                    let retried = overlay.flags.entry("fixture-install-retried").or_default();
                    failure = !*retried;
                    *retried = true;
                    data["settings_message"] = t("gpui.advanced.toolInstalled").into();
                    // Copie gérée à jour : la carte doit passer à « À jour ».
                    data["tools"] = overlay.data["tools"].clone();
                    data["tools"]["yt-dlp"]["version"] = "2026.02.01".into();
                    data["tools"]["yt-dlp"]["latest"] = "2026.02.01".into();
                    data["tools"]["yt-dlp"]["outdated"] = false.into();
                    data["tools"]["yt-dlp"]["source"] = "managed".into();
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
    /// Une rubrique tirée de l'ancien onglet Avancé.
    pub(super) fn render_advanced_settings(&self, part: AdvancedPart, cx: &mut Context<Self>) -> AnyElement {
        let data = self
            .overlay
            .as_ref()
            .map(|o| o.data.clone())
            .unwrap_or_default();
        let busy = self.overlay.as_ref().is_some_and(|o| o.request.is_some());
        let body = div().flex().flex_col().gap(px(16.));
        match part {
            AdvancedPart::Layout => body.child(self.layout_controls(cx)).into_any_element(),
            AdvancedPart::Diagnostic => body
                .child(self.render_diagnostic_card(&data, busy, cx))
                .into_any_element(),
            AdvancedPart::Updates => body.child(self.render_update_card_body(cx)).into_any_element(),
            AdvancedPart::Tools => self.render_tools(body, &data, busy, cx).into_any_element(),
            AdvancedPart::Storage => {
                let mut body = body;
                if data["tauri_import_offered"] == true {
                    body = body.child(self.render_tauri_import_card(busy, cx));
                }
                body.child(self.render_purge(busy, cx)).into_any_element()
            }
        }
    }

    /// Modèles locaux, voix générées, yt-dlp, et le module vidéo s'il est en
    /// panne (quand tout marche, ses versions n'apprennent rien à personne).
    fn render_tools(&self, body: Div, data: &Value, busy: bool, cx: &mut Context<Self>) -> Div {
        let models = self
            .kit_section(Some(t("gpui.advanced.modelsTitle")))
            .child(self.kit_group(
                "advanced-models-card",
                vec![self
                    .kit_row(
                        IconName::Package,
                        t("gpui.ui.manage_models"),
                        Some(t("gpui.advanced.modelsHint").into()),
                        Some(
                            self.kit_button(
                                "advanced-models",
                                t("gpui.settingsWindow.open"),
                                UiAction::Page(Page::Models),
                                KitButton::Ghost,
                                true,
                                cx,
                            )
                            .into_any_element(),
                        ),
                    )
                    .into_any_element()],
            ));
        let engine = self
            .preferences
            .tts_engine
            .clone()
            .or_else(|| data["tts_engine"].as_str().map(str::to_owned))
            .unwrap_or_else(|| t("gpui.ui.no_audio_cpp_engine_selected").into());
        let mut tts = vec![self
            .kit_row(
                IconName::Volume2,
                t("gpui.settingsWindow.ttsEngine"),
                Some(engine.into()),
                Some(
                    div()
                        .flex()
                        .gap(px(6.))
                        .flex_shrink_0()
                        .child(self.kit_button(
                            "advanced-tts-pick",
                            t("tts.settings.browse"),
                            UiAction::Native("tts-pick-engine", Value::Null),
                            KitButton::Ghost,
                            true,
                            cx,
                        ))
                        .child(self.asset_button("advanced-tts-engine", "tts-engine", "", false, cx))
                        .into_any_element(),
                ),
            )
            .into_any_element()];
        if let Some(models) = data["tts"].as_array() {
            for model in models {
                let id = model["id"].as_str().unwrap_or_default();
                tts.push(
                    self.kit_row(
                        IconName::Volume2,
                        id.to_owned(),
                        None,
                        Some(
                            self.asset_control(
                                SharedString::from(format!("advanced-tts-{id}")),
                                "tts",
                                id,
                                cx,
                            )
                            .into_any_element(),
                        ),
                    )
                    .into_any_element(),
                );
            }
        }
        let voices = self
            .kit_section(Some(t("tts.settings.title")))
            .child(self.kit_group("advanced-tts-card", tts))
            .child(self.kit_note(t("tts.settings.hint")))
            .child(self.advanced_feedback_for("tts"));
        // Ordre de Tauri : voix générées, yt-dlp, modèles locaux.
        let mut body = body
            .child(voices)
            .child(self.render_tool_card("yt-dlp", data, busy, cx))
            .child(self.render_video_sites_settings(cx));
        if !data["video_module"].is_null() && data["video_module"]["ok"] != true {
            body = body.child(self.render_video_module_card(data));
        }
        body.child(models)
    }

    /// Purge du cache, avec sa confirmation sur la même ligne.
    fn render_purge(&self, busy: bool, cx: &mut Context<Self>) -> Div {
        let confirm = self
            .overlay
            .as_ref()
            .is_some_and(|o| o.flags.get("purge-confirm") == Some(&true));
        let actions = if confirm {
            div()
                .flex()
                .gap(px(6.))
                .flex_shrink_0()
                .child(self.kit_button(
                    "advanced-purge-cancel",
                    t("camera.cancel"),
                    UiAction::Check("purge-confirm"),
                    KitButton::Ghost,
                    !busy,
                    cx,
                ))
                .child(self.kit_button(
                    "advanced-purge-confirm",
                    t("gpui.settingsWindow.purge"),
                    UiAction::Native("settings-cache-purge", Value::Null),
                    KitButton::Danger,
                    !busy,
                    cx,
                ))
        } else {
            div().flex().flex_shrink_0().child(self.kit_button(
                "advanced-purge",
                t("gpui.settingsWindow.purge"),
                UiAction::Check("purge-confirm"),
                KitButton::Danger,
                !busy,
                cx,
            ))
        };
        self.kit_section(Some(t("gpui.settingsWindow.captions.cache")))
            .child(self.kit_group(
                "advanced-purge-card",
                vec![self
                    .kit_row(
                        IconName::Trash,
                        t("settings.purgeCache"),
                        Some(
                            t(if confirm {
                                "settings.purgeCacheConfirm"
                            } else {
                                "gpui.settingsWindow.cacheHint"
                            })
                            .into(),
                        ),
                        Some(actions.into_any_element()),
                    )
                    .into_any_element()],
            ))
            .child(self.kit_note(t("gpui.advanced.cacheHint")))
            .child(self.advanced_feedback_for("purge"))
    }

    fn advanced_feedback_for(&self, section: &str) -> Div {
        let mut feedback = div().relative().flex().flex_col().gap(px(8.)).flex_shrink_0().mx(px(4.));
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
        let state = if !ready {
            t("gpui.ui.loading").to_owned()
        } else if active {
            let time = chrono::DateTime::from_timestamp(expires as i64, 0)
                .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
                .unwrap_or_default();
            t_args("diagnostic.enabledUntil", &[("time", time)])
        } else {
            t("gpui.settingsWindow.diagnosticHint").to_owned()
        };
        let mut rows = vec![self
            .kit_switch_row(
                "advanced-diagnostic-mode",
                UiAction::Native("settings-diagnostic-mode", json!({"active":!active})),
                IconName::Activity,
                t("diagnostic.verboseTitle"),
                Some(state.into()),
                active,
                !blocked,
                cx,
            )
            .into_any_element()];
        let reports = status["rapports"].as_u64().unwrap_or(0);
        let include = self
            .overlay
            .as_ref()
            .is_some_and(|o| o.flags.get("diagnostic-reports") == Some(&true));
        if reports > 0 {
            rows.push(
                self.kit_switch_row(
                    "advanced-diagnostic-reports",
                    UiAction::Check("diagnostic-reports"),
                    IconName::HardDrive,
                    t("diagnostic.includeReports"),
                    Some(
                        t_args(
                            "diagnostic.reports",
                            &[
                                ("count", reports.to_string()),
                                (
                                    "size",
                                    format!(
                                        "{:.1}",
                                        status["taille_rapports"].as_u64().unwrap_or(0) as f64
                                            / 1048576.
                                    ),
                                ),
                            ],
                        )
                        .into(),
                    ),
                    include,
                    !blocked,
                    cx,
                )
                .into_any_element(),
            );
        }
        rows.push(
            self.kit_row(
                IconName::Upload,
                t("diagnostic.export"),
                None,
                Some(
                    self.kit_button(
                        "advanced-diagnostic",
                        t("gpui.settingsWindow.exportZip"),
                        UiAction::Native(
                            "settings-diagnostic-export",
                            json!({"reports":include && reports > 0}),
                        ),
                        KitButton::Accent,
                        !blocked,
                        cx,
                    )
                    .into_any_element(),
                ),
            )
            .into_any_element(),
        );
        rows.push(
            self.kit_row(
                IconName::Folder,
                t("diagnostic.openLogs"),
                None,
                Some(
                    self.kit_button(
                        "advanced-diagnostic-folder",
                        t("gpui.settingsWindow.open"),
                        UiAction::Native("settings-diagnostic-folder", Value::Null),
                        KitButton::Ghost,
                        !blocked,
                        cx,
                    )
                    .into_any_element(),
                ),
            )
            .into_any_element(),
        );
        let mut section = self
            .kit_section(None)
            .child(self.kit_group("advanced-diagnostic-card", rows))
            .child(self.kit_note(t("diagnostic.localHint")));
        if include && reports > 0 {
            section = section.child(self.kit_note(t("diagnostic.memoryPrivacy")));
        }
        if status["plateforme"] == "linux" {
            section = section.child(self.kit_note(t(if status["capture_disponible"] == true {
                "diagnostic.linuxAvailable"
            } else {
                "diagnostic.linuxUnavailable"
            })));
        }
        if let Some(error) = status["capture_erreur"].as_str() {
            section = section
                .child(self.kit_note(format!("{} {error}", t("diagnostic.linuxAccessError"))));
        }
        section.child(self.advanced_feedback_for("diagnostic"))
    }

    /// Read-only row: the media module has no path to choose, no executable to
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
        let mut section = self
            .kit_section(Some(t("gpui.settings.videoModuleTitle")))
            .child(
                self.kit_group(
                    "advanced-video-module-card",
                    vec![self
                        .kit_row(
                            IconName::Video,
                            t("gpui.settingsWindow.videoModule"),
                            Some(t("gpui.settings.videoModuleHint").into()),
                            Some(
                                div()
                                    .relative()
                                    .flex_shrink_0()
                                    .max_w(px(200.))
                                    .text_size(px(12.))
                                    .text_color(if ready { p.green } else { p.error })
                                    .child(state)
                                    .child(self.record_bounds("advanced-video-module-state"))
                                    .into_any_element(),
                            ),
                        )
                        .into_any_element()],
                ),
            );
        if ready {
            let libraries = &module["libraries"];
            let version = |name: &str| {
                libraries[name]
                    .as_str()
                    .unwrap_or(t("gpui.settings.videoModuleUnknown"))
            };
            section = section.child(self.kit_note(t_args(
                "gpui.settings.videoModuleLibraries",
                &[
                    ("avcodec", version("avcodec").to_owned()),
                    ("avformat", version("avformat").to_owned()),
                    ("avdevice", version("avdevice").to_owned()),
                ],
            )));
            let encoders = usable_encoders(module);
            section = section.child(self.kit_note(if encoders.is_empty() {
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
            }));
        }
        section
    }

    fn render_tauri_import_card(&self, busy: bool, cx: &mut Context<Self>) -> Div {
        let has_session = self
            .backend
            .directory
            .join("matrix")
            .join("session.json")
            .is_file();
        let mut section = self
            .kit_section(Some("Sion Client 2.0"))
            .child(self.kit_group(
                "advanced-tauri-import-card",
                vec![self
                    .kit_row(
                        IconName::Download,
                        t("gpui.tauriImport.button"),
                        Some(t("gpui.settingsWindow.tauriImportHint").into()),
                        Some(
                            self.kit_button(
                                "advanced-tauri-import",
                                t("gpui.settingsWindow.resume"),
                                UiAction::Native("settings-tauri-import", Value::Null),
                                KitButton::Ghost,
                                !busy,
                                cx,
                            )
                            .into_any_element(),
                        ),
                    )
                    .into_any_element()],
            ))
            .child(self.kit_note(t("gpui.tauriImport.hint")));
        if has_session {
            section = section.child(self.kit_note(t("gpui.tauriImport.sessionPresent")));
        }
        section.child(self.advanced_feedback_for("tauri-import"))
    }

    /// yt-dlp en un coup d'œil : un état (installé, à jour, à mettre à jour,
    /// absent), d'où vient l'exécutable, et une seule action selon l'état.
    /// Le chemin personnalisé, rarement utile, se déplie sous son interrupteur.
    fn render_tool_card(
        &self,
        tool: &'static str,
        data: &Value,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let status = &data["tools"][tool];
        let path = &self.preferences.ytdlp_path;
        let custom = !path.trim().is_empty();
        let state = ytdlp_state(status);
        let version = status["version"].as_str().unwrap_or_default().to_owned();
        let latest = status["latest"].as_str().map(str::to_owned);
        let (color, headline) = match state {
            YtdlpState::Checking => (p.outline, t("gpui.advanced.ytdlpChecking").to_owned()),
            YtdlpState::Missing => (p.error, t("gpui.advanced.ytdlpMissing").to_owned()),
            YtdlpState::Outdated => (p.orange, t("gpui.advanced.ytdlpOutdated").to_owned()),
            YtdlpState::Current => (
                p.green,
                t_args("gpui.advanced.ytdlpUpToDate", &[("version", version.clone())]),
            ),
            YtdlpState::Installed => (
                p.outline,
                t_args("gpui.advanced.ytdlpInstalled", &[("version", version.clone())]),
            ),
        };
        // Détail de l'état, puis l'origine de l'exécutable utilisé.
        let mut details: Vec<String> = Vec::new();
        match state {
            YtdlpState::Missing => details.push(
                t(if custom {
                    "gpui.advanced.ytdlpCustomMissing"
                } else {
                    "gpui.advanced.ytdlpMissingDetail"
                })
                .to_owned(),
            ),
            YtdlpState::Outdated => details.push(t_args(
                "gpui.advanced.ytdlpOutdatedDetail",
                &[
                    ("installed", version.clone()),
                    ("latest", latest.clone().unwrap_or_default()),
                ],
            )),
            YtdlpState::Installed if status["checked"] == true => {
                details.push(t("gpui.advanced.ytdlpLatestUnknown").to_owned())
            }
            _ => {}
        }
        let used = status["path"].as_str().unwrap_or_default().to_owned();
        let origin = if custom {
            Some(t_args("gpui.advanced.ytdlpSourceCustom", &[("path", path.clone())]))
        } else {
            match (state, status["source"].as_str()) {
                (YtdlpState::Missing | YtdlpState::Checking, _) => None,
                (_, Some("managed")) => Some(t("gpui.advanced.ytdlpSourceManaged").to_owned()),
                _ => Some(t_args("gpui.advanced.ytdlpSourceSystem", &[("path", used)])),
            }
        };
        details.extend(origin);
        // Une seule action, celle que l'état demande. Avec un chemin
        // personnalisé, Sion n'utiliserait pas sa copie : pas d'installation.
        let action = match (state, custom) {
            (YtdlpState::Missing | YtdlpState::Outdated, false) => Some(
                self.kit_button(
                    "advanced-ytdlp-install",
                    t(if state == YtdlpState::Missing {
                        "gpui.advanced.ytdlpInstall"
                    } else {
                        "gpui.advanced.ytdlpUpdate"
                    }),
                    UiAction::Native("settings-ytdlp-install", Value::Null),
                    KitButton::Accent,
                    !busy,
                    cx,
                )
                .into_any_element(),
            ),
            (YtdlpState::Outdated, true) => {
                details.push(t("gpui.advanced.ytdlpCustomOutdated").to_owned());
                None
            }
            (YtdlpState::Installed, _) => Some(
                self.kit_button(
                    "advanced-ytdlp-versions",
                    t("gpui.advanced.ytdlpCheck"),
                    UiAction::Native("settings-tool-versions", json!({"tool":tool})),
                    KitButton::Ghost,
                    !busy,
                    cx,
                )
                .into_any_element(),
            ),
            _ => None,
        };
        let headline = div()
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(div().flex_shrink_0().size(px(7.)).rounded_full().bg(color))
            .child(div().min_w_0().text_color(color).child(headline))
            .child(self.record_bounds("advanced-ytdlp-state"));
        let mut label = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(1.))
            .line_height(relative(1.3))
            .child(div().child("yt-dlp"))
            .child(div().text_size(px(11.)).child(headline));
        for detail in details {
            label = label.child(div().text_size(px(11.)).text_color(p.outline).child(detail));
        }
        let main = div()
            .relative()
            .flex()
            .items_center()
            .gap(px(12.))
            .w_full()
            .min_w_0()
            .min_h(px(42.))
            .px(px(12.))
            .py(px(7.))
            .text_size(px(13.))
            .text_color(p.text)
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(16.))
                    .child(Icon::new(IconName::Download).size(px(16.)).text_color(p.muted)),
            )
            .child(label)
            .when_some(action, |d, action| d.child(action));
        // Chemin personnalisé : déplié quand il est réglé ou demandé.
        let open = custom
            || self
                .overlay
                .as_ref()
                .is_some_and(|o| o.flags.get("ytdlp-custom") == Some(&true));
        let mut rows = vec![
            main.into_any_element(),
            self.kit_switch_row(
                "advanced-ytdlp-custom",
                UiAction::Check("ytdlp-custom"),
                IconName::Folder,
                t("gpui.advanced.ytdlpCustomToggle"),
                Some(t("gpui.advanced.ytdlpCustomHint").into()),
                open,
                !custom,
                cx,
            )
            .into_any_element(),
        ];
        if open {
            let field = self
                .overlay
                .as_ref()
                .and_then(|o| o.fields.iter().find(|f| f.key == tool));
            let value = field
                .map(|f| f.input.value(cx).to_string())
                .unwrap_or_else(|| path.clone());
            let path_width = self
                .module_bounds
                .borrow()
                .get(format!("advanced-path-{tool}").as_str())
                .map(|bounds| f32::from(bounds.size.width) - 20.)
                .filter(|width| *width > 40.)
                .unwrap_or(190.);
            let mut actions = div().flex().gap(px(6.)).flex_shrink_0().child(self.kit_button(
                format!("settings-pick-{tool}"),
                t("tts.settings.browse"),
                UiAction::Native("settings-tool-pick", json!({"tool":tool})),
                KitButton::Ghost,
                !busy,
                cx,
            ));
            if value != *path {
                actions = actions.child(self.kit_button(
                    format!("settings-apply-{tool}"),
                    t("channels.save"),
                    UiAction::Native("settings-tool-set", json!({"tool":tool,"path":value})),
                    KitButton::Accent,
                    !busy,
                    cx,
                ));
            }
            if custom {
                actions = actions.child(self.kit_button(
                    format!("settings-reset-{tool}"),
                    t("hotkey.clear"),
                    UiAction::Native("settings-tool-reset", json!({"tool":tool})),
                    KitButton::Ghost,
                    !busy,
                    cx,
                ));
            }
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(40.))
                    .pr(px(12.))
                    .py(px(8.))
                    .child(
                        // Largeur explicite : dans cette ligne, la largeur à
                        // 100 % du champ se résolvait à 0 px et rien ne s'y
                        // peignait. Elle suit la largeur mesurée de son cadre
                        // à la trame précédente.
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h(px(30.))
                            .px(px(10.))
                            .flex()
                            .items_center()
                            .rounded(px(9.))
                            .border_1()
                            .border_color(p.outline_variant)
                            .bg(p.card)
                            .child(self.record_bounds(&format!("advanced-path-{tool}")))
                            .when_some(field, |d, f| {
                                d.child(
                                    Input::new(f.input.line_state())
                                        .appearance(false)
                                        .bordered(false)
                                        .disabled(busy)
                                        .text_size(px(12.))
                                        .w(px(path_width)),
                                )
                            }),
                    )
                    .child(actions)
                    .into_any_element(),
            );
        }
        self.kit_section(Some("yt-dlp"))
            .child(self.kit_group(&format!("advanced-{tool}-card"), rows))
            .child(self.kit_note(t("gpui.advanced.ytdlpPurpose")))
            .child(self.advanced_feedback_for(tool))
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

/// État de yt-dlp tel que la carte l'annonce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum YtdlpState {
    /// Données de la page pas encore reçues.
    Checking,
    /// Aucun exécutable ne répond.
    Missing,
    /// Plus ancien que la dernière version publiée.
    Outdated,
    /// Égal à la dernière version publiée.
    Current,
    /// Installé, dernière version inconnue (hors ligne ou pas encore vérifiée).
    Installed,
}

impl YtdlpState {
    #[cfg(debug_assertions)]
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Checking => "checking",
            Self::Missing => "missing",
            Self::Outdated => "outdated",
            Self::Current => "current",
            Self::Installed => "installed",
        }
    }
}

pub(super) fn ytdlp_state(status: &Value) -> YtdlpState {
    if status.is_null() {
        YtdlpState::Checking
    } else if status["available"] != true {
        YtdlpState::Missing
    } else if status["outdated"] == true {
        YtdlpState::Outdated
    } else if status["latest"].is_string() {
        YtdlpState::Current
    } else {
        YtdlpState::Installed
    }
}

#[cfg(test)]
mod ytdlp_card_tests {
    use super::{ytdlp_state, YtdlpState};
    use serde_json::json;

    #[test]
    fn the_card_names_one_state_for_each_situation() {
        assert_eq!(ytdlp_state(&serde_json::Value::Null), YtdlpState::Checking);
        assert_eq!(
            ytdlp_state(&json!({"available": false, "source": "missing"})),
            YtdlpState::Missing
        );
        assert_eq!(
            ytdlp_state(&json!({"available": true, "version": "2026.10.26", "latest": "2026.11.23", "outdated": true})),
            YtdlpState::Outdated
        );
        assert_eq!(
            ytdlp_state(&json!({"available": true, "version": "2026.11.23", "latest": "2026.11.23", "outdated": false})),
            YtdlpState::Current
        );
        assert_eq!(
            ytdlp_state(&json!({"available": true, "version": "2026.11.23", "latest": null, "checked": true})),
            YtdlpState::Installed
        );
    }
}
