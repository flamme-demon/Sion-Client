use super::*;

fn deletion_command(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "asr" => "asr-delete",
        "tts" => "tts-delete",
        "summary" => "summary-delete",
        "summary-model" => "summary-model-delete",
        "summary-engine" => "summary-engine-delete",
        "tts-engine" => "tts-engine-delete",
        _ => return None,
    })
}

impl SionApp {
    pub(super) fn preview_model_action(&mut self, command: &str, fields: &Value) -> bool {
        #[cfg(debug_assertions)]
        {
            let inventory = self.backend.directory.join("preview-model-inventory.json");
            if self.preview_mode
                && inventory.is_file()
                && matches!(
                    command,
                    "asr-delete"
                        | "tts-delete"
                        | "summary-model-delete"
                        | "summary-engine-delete"
                        | "tts-engine-delete"
                        | "asr-model"
                        | "tts-model"
                        | "summary-model"
                        | "summary-engine"
                        | "tts-engine"
                )
            {
                let _ = std::fs::write(
                    self.backend.directory.join("preview-model-action.json"),
                    json!({"command":command,"fields":fields}).to_string(),
                );
                let mut data: Value = std::fs::read(&inventory)
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
                    .unwrap_or_default();
                if command.ends_with("-delete") {
                    if let Some(kind) = command
                        .strip_suffix("-delete")
                        .filter(|kind| matches!(*kind, "asr" | "tts"))
                    {
                        for model in data[kind].as_array_mut().into_iter().flatten() {
                            if model["id"] == fields["model"] {
                                model["path"] = Value::Null;
                                model["installed"] = false.into();
                            }
                        }
                    } else if command == "summary-model-delete" {
                        data["summary"]["model"] = Value::Null;
                    }
                }
                let _ = std::fs::write(&inventory, data.to_string());
                if let Some(o) = &mut self.overlay {
                    o.data = data;
                }
                return true;
            }
        }
        let _ = (command, fields);
        false
    }
    pub(super) fn model_inventory_ready(data: &Value) -> bool {
        data["models_ready"] == true
            || (data["asr"].is_array() && data["tts"].is_array() && data["summary"].is_object())
    }
    pub(super) fn asset_control(
        &self,
        id: impl Into<SharedString>,
        kind: &'static str,
        model: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.asset_button(id, kind, model, true, cx)
    }
    /// `asset_control` ; sans `prefixed`, le libellé ne répète pas
    /// « Moteur » ou « Modèle » quand la ligne qui le porte les nomme déjà.
    pub(super) fn asset_button(
        &self,
        id: impl Into<SharedString>,
        kind: &'static str,
        model: &str,
        prefixed: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let data = self
            .overlay
            .as_ref()
            .map(|o| &o.data)
            .unwrap_or(&Value::Null);
        let installed = !crate::model_storage::asset_paths(data, kind, model).is_empty();
        let loading = !Self::model_inventory_ready(data);
        let unsupported = data["models_supported"] == false;
        let busy = self.overlay.as_ref().is_some_and(|o| o.request.is_some());
        let label = t(if unsupported {
            "gpui.models.unavailable"
        } else if loading {
            "gpui.models.checking"
        } else if busy {
            "gpui.models.working"
        } else if installed {
            "settings.assetDelete"
        } else {
            "settings.assetDownload"
        });
        let action = if loading || busy || unsupported {
            UiAction::Noop
        } else if installed {
            UiAction::ReviewModelDelete(kind, model.into())
        } else {
            UiAction::Native(
                match kind {
                    "asr" => "asr-model",
                    "tts" => "tts-model",
                    "summary-model" => "summary-model",
                    "summary-engine" => "summary-engine",
                    "tts-engine" => "tts-engine",
                    _ => "summary-assets",
                },
                json!({"model":model}),
            )
        };
        let label = match kind {
            "summary-engine" | "tts-engine" if prefixed => {
                format!("{} · {label}", t("gpui.models.engine"))
            }
            "summary-model" if prefixed => format!("{} · {label}", t("gpui.models.model")),
            _ => label.to_owned(),
        };
        let state = if unsupported {
            "unavailable"
        } else if loading {
            "checking"
        } else if busy {
            "busy"
        } else if installed {
            "installed"
        } else {
            "missing"
        };
        self.kit_button(id.clone(), label, action, super::settings_kit::KitButton::Ghost, true, cx)
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("model-{id}-{state}")))
            })
            .when(loading || busy || unsupported, |d| {
                d.opacity(0.55).cursor(CursorStyle::Arrow)
            })
            .when(installed && !loading, |d| d.text_color(self.palette.error))
    }
    pub(super) fn review_model_delete(
        &mut self,
        kind: &'static str,
        model: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths = self
            .overlay
            .as_ref()
            .map(|o| crate::model_storage::asset_paths(&o.data, kind, &model))
            .unwrap_or_default();
        if paths.is_empty() {
            return;
        }
        if paths
            .iter()
            .all(|p| crate::model_storage::owned(&self.backend.directory, p))
        {
            if let Some(command) = deletion_command(kind) {
                self.act(
                    UiAction::Native(command, json!({"model":model})),
                    window,
                    cx,
                );
            }
        } else if let Some(o) = &mut self.overlay {
            o.data["model_delete"] = json!({"kind":kind,"model":model,"paths":paths});
        }
    }
    pub(super) fn confirm_model_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pending = self
            .overlay
            .as_ref()
            .map(|o| o.data["model_delete"].clone())
            .unwrap_or_default();
        if let Some(command) = pending["kind"].as_str().and_then(deletion_command) {
            if let Some(o) = &mut self.overlay {
                o.data["model_delete"] = Value::Null;
            }
            self.act(
                UiAction::Native(
                    command,
                    json!({"model":pending["model"],"confirmed_external":true}),
                ),
                window,
                cx,
            );
        }
    }
    pub(super) fn model_delete_confirmation(&self, cx: &mut Context<Self>) -> Div {
        let pending = self.overlay.as_ref().map(|o| &o.data["model_delete"]);
        let Some(pending) = pending.filter(|v| v.is_object()) else {
            return div();
        };
        let mut body = div()
            .relative()
            .flex_shrink_0()
            .mx(px(16.))
            .my(px(8.))
            .p(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(self.palette.error)
            .bg(self.palette.card)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.record_bounds("model-delete-confirmation"))
            .child(
                div()
                    .text_size(px(12.))
                    .child(t("gpui.models.externalDelete")),
            );
        for path in pending["paths"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            body = body.child(
                div()
                    .text_size(px(10.))
                    .overflow_hidden()
                    .child(path.to_owned()),
            );
        }
        body.child(
            div()
                .flex()
                .gap(px(8.))
                .child(
                    self.settings_small_button(
                        "model-delete-cancel",
                        t("camera.cancel"),
                        UiAction::CancelModelDelete,
                        cx,
                    )
                    .flex_1(),
                )
                .child(
                    self.settings_small_button(
                        "model-delete-confirm",
                        t("settings.assetDelete"),
                        UiAction::ConfirmModelDelete,
                        cx,
                    )
                    .flex_1()
                    .text_color(self.palette.error),
                ),
        )
    }
    pub(super) fn render_models(&self, cx: &mut Context<Self>) -> AnyElement {
        let data = self
            .overlay
            .as_ref()
            .map(|o| &o.data)
            .unwrap_or(&Value::Null);
        let mut body = div().flex().flex_col().gap(px(16.));
        let mut asr = self
            .settings_card()
            .gap(px(10.))
            .child(self.heading(t("gpui.ui.local_transcription_62865a")));
        for (id, key) in [
            ("whisper-base", "settings.transcribeModelBase"),
            ("whisper-small", "settings.transcribeModelSmall"),
            ("whisper-medium", "settings.transcribeModelMedium"),
            ("parakeet-v3", "settings.transcribeModelParakeet"),
        ] {
            asr = asr.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().min_w_0().flex_1().text_size(px(12.)).child(t(key)))
                    .child(self.asset_control(
                        SharedString::from(format!("asr-install-{id}")),
                        "asr",
                        id,
                        cx,
                    )),
            );
        }
        body = body.child(asr).child(
            self.settings_card()
                .gap(px(8.))
                .child(self.heading(t("gpui.ui.summaries")))
                .child(self.asset_control("install-summary-engine", "summary-engine", "", cx))
                .child(self.asset_control("install-summary-model", "summary-model", "", cx)),
        );
        let mut tts = self
            .settings_card()
            .gap(px(8.))
            .child(self.heading(t("tts.settings.title")))
            .child(self.asset_control("install-tts-engine", "tts-engine", "", cx))
            .child(self.settings_small_button(
                "pick-tts-engine",
                t("tts.settings.browse"),
                UiAction::Native("tts-pick-engine", Value::Null),
                cx,
            ));
        for model in data["tts"].as_array().into_iter().flatten() {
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
                    .child(self.asset_control(
                        SharedString::from(format!("tts-model-{id}")),
                        "tts",
                        id,
                        cx,
                    )),
            );
        }
        body.child(tts).into_any_element()
    }
}
