use super::*;

impl SionApp {
    pub(super) fn render_settings_panel(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut tabs = div()
            .flex()
            .gap(px(2.))
            .px(px(12.))
            .pb(px(8.))
            .flex_shrink_0();
        for (id, label, icon, target) in [
            (
                "general",
                "settings.tabGeneral",
                IconName::Settings,
                Page::Appearance,
            ),
            (
                "audio",
                "settings.tabAudio",
                IconName::Headphone,
                Page::Audio,
            ),
            ("channel", "settings.tabChannel", IconName::Hash, Page::Room),
            (
                "shortcuts",
                "settings.tabShortcuts",
                IconName::Keyboard,
                Page::Shortcuts,
            ),
            (
                "advanced",
                "settings.tabAdvanced",
                IconName::Wrench,
                Page::About,
            ),
        ] {
            let selected = page == target
                || (target == Page::About
                    && !matches!(
                        page,
                        Page::Appearance | Page::Audio | Page::Room | Page::Shortcuts
                    ));
            tabs = tabs.child(
                self.control(
                    SharedString::from(format!("settings-tab-{id}")),
                    UiAction::Page(target),
                    cx,
                )
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(58.))
                .flex_col()
                .gap(px(2.))
                .rounded(px(12.))
                .text_size(px(10.5))
                .font_weight(FontWeight::SEMIBOLD)
                .when(selected, |d| d.bg(p.secondary_container).text_color(p.text))
                .child(Icon::new(icon).size(px(16.)))
                .child(div().whitespace_nowrap().child(t(label)))
                .child(self.record_bounds(&SharedString::from(format!("settings-tab-{id}")))),
            );
        }
        let styled = matches!(page, Page::Appearance | Page::Audio);
        let content = if page == Page::Room {
            self.render_room_management(false, cx)
        } else {
            self.render_settings(page, window, cx)
        };
        let content = if styled {
            content
        } else {
            div()
                .p(px(16.))
                .rounded(px(16.))
                .bg(p.card)
                .child(content)
                .into_any_element()
        };
        div()
            .relative()
            .w(px(280.))
            .min_w(px(280.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(p.surface)
            .child(self.record_bounds("settings-panel"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pt(px(20.))
                    .px(px(20.))
                    .pb(px(12.))
                    .child(Icon::new(IconName::Settings).size(px(16.)))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex_1()
                            .child(t("settings.title")),
                    )
                    .child(
                        self.icon_control("close-settings", IconName::X, UiAction::Close, cx)
                            .size(px(20.)),
                    ),
            )
            .child(tabs)
            .child(
                div()
                    .id("settings-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(16.))
                    .pb(px(16.))
                    .child(content),
            )
            .into_any_element()
    }
    pub(super) fn render_settings(
        &mut self,
        page: Page,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = div().flex().flex_col().gap_5();
        match page {
            Page::Profile => {
                body = body
                    .child(self.heading(t("gpui.ui.my_account")))
                    .child(self.caption(self.user_id().to_owned()))
                    .child(self.button(
                        "change-name",
                        t("gpui.ui.change_my_display_name"),
                        UiAction::Form(FormKind::ProfileName, String::new()),
                        cx,
                    ))
                    .child(self.button(
                        "change-avatar",
                        t("gpui.ui.change_my_picture"),
                        UiAction::Avatar,
                        cx,
                    ))
                    .child(self.button(
                        "phone-login-qr",
                        t("gpui.ui.connect_my_phone_with_a_qr_code"),
                        UiAction::Form(FormKind::LoginQr, String::new()),
                        cx,
                    ))
                    .child(self.button(
                        "change-password",
                        t("gpui.ui.change_my_password"),
                        UiAction::Form(FormKind::Password, String::new()),
                        cx,
                    ))
                    .child(self.button(
                        "open-administration",
                        t("gpui.ui.server_administration"),
                        UiAction::Page(Page::Admin),
                        cx,
                    ))
                    .child(div().h_px().bg(self.palette.border))
                    .child(self.button(
                        "logout",
                        t("gpui.ui.sign_out_of_this_client"),
                        UiAction::Logout,
                        cx,
                    ));
            }
            Page::Appearance => {
                body = self.appearance_controls(cx);
            }
            Page::Audio => {
                let p = self.palette;
                let card = || {
                    div()
                        .p(px(16.))
                        .rounded(px(16.))
                        .bg(p.card)
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                };
                let mut devices = card();
                #[cfg(feature = "native-voice")]
                for (key, label, selected) in [
                    (
                        "input",
                        t("settings.audioInput"),
                        self.preferences.input_device.clone(),
                    ),
                    (
                        "output",
                        t("voiceAudio.speaker"),
                        self.preferences.output_device.clone(),
                    ),
                ] {
                    let mut options = vec![(
                        t("settings.defaultDevice").into(),
                        UiAction::Device(key.into(), String::new()),
                    )];
                    let mut name = t("settings.defaultDevice").to_string();
                    if let Some(entries) = self.audio_devices[key].as_array() {
                        for entry in entries {
                            let id = entry["id"].as_str().unwrap_or_default();
                            let label = entry["name"].as_str().unwrap_or(id).to_owned();
                            if selected == id {
                                name = label.clone();
                            }
                            options.push((label, UiAction::Device(key.into(), id.into())));
                        }
                    }
                    devices = devices
                        .child(div().text_size(px(14.)).child(label))
                        .child(self.labeled_menu(format!("audio-device-{key}"), name, options, cx));
                }
                body = div().flex().flex_col().gap(px(16.)).child(devices)
                    .child(card().child(self.heading(t("gpui.ui.audio_processing")))
                        .child(self.setting_toggle("noise",t("gpui.ui.noise_suppression_rnnoise"),self.preferences.noise_suppression,cx))
                        .child(self.caption(t("gpui.ui.reduces_background_noise_and_preserves_voices")))
                        .child(self.setting_toggle("echo",t("gpui.ui.echo_cancellation"),self.preferences.echo_cancellation,cx))
                        .child(self.setting_toggle("gain",t("gpui.ui.automatic_gain"),self.preferences.auto_gain_control,cx)))
                    .child(card().child(self.heading(t("gpui.ui.voice_channel_sounds")))
                        .child(self.setting_toggle("voice-cues",t("gpui.ui.joins_and_departures"),self.preferences.voice_channel_sounds,cx))
                        .child(self.setting_toggle("quiet-cues",t("gpui.ui.silence_sounds_when_deafened"),self.preferences.mute_sounds_when_deafened,cx))
                        .child(self.caption(t("gpui.ui.sions_microphone_and_deafen_sounds_always_confirm_your_action"))))
                    .child(card().child(self.heading(t("gpui.ui.sharing")))
                        .child(self.setting_toggle("share-audio",t("gpui.ui.share_system_audio"),self.preferences.share_system_audio,cx)))
                    .child(card().child(self.heading(t("gpui.ui.local_transcription")))
                        .child(self.caption(self.preferences.transcription_model.clone().unwrap_or_else(||t("gpui.ui.no_model_selected").into())))
                        .child(self.button("select-asr-model",t("gpui.ui.choose_a_model"),UiAction::PickTranscriptionModel,cx))
                        .child(self.button("manage-models",t("gpui.ui.manage_models"),UiAction::Page(Page::Models),cx)));
            }
            Page::Models => {
                let data = self
                    .overlay
                    .as_ref()
                    .map(|overlay| overlay.data.clone())
                    .unwrap_or_default();
                body = body
                    .child(self.heading(t("gpui.ui.local_transcription_62865a")))
                    .child(self.caption(t(
                        "gpui.ui.models_are_downloaded_on_demand_to_this_clients_folder",
                    )));
                if let Some(models) = data["asr"].as_array() {
                    for model in models {
                        let id = model["id"].as_str().unwrap_or_default();
                        let installed = model["path"].as_str().is_some();
                        body = body.child(
                            div()
                                .p_3()
                                .rounded_lg()
                                .bg(self.palette.card)
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(div().flex_1().child(id.to_owned()))
                                .child(self.button(
                                    SharedString::from(format!("asr-install-{id}")),
                                    if installed {
                                        t("cropper.confirm")
                                    } else {
                                        t("update.download")
                                    },
                                    UiAction::Native(
                                        if installed { "asr-select" } else { "asr-model" },
                                        json!({ "model": id }),
                                    ),
                                    cx,
                                ))
                                .when(installed, |row| {
                                    row.child(
                                        self.button(
                                            SharedString::from(format!("asr-delete-{id}")),
                                            t("soundboard.deleteHint"),
                                            UiAction::Native("asr-delete", json!({ "model": id })),
                                            cx,
                                        )
                                        .ghost(),
                                    )
                                }),
                        );
                    }
                }
                body = body.child(self.heading(t("gpui.ui.summaries")))
                    .child(self.caption(t("gpui.ui.the_summary_model_uses_about_2_5_gb_generation_runs_on_this_computer")))
                    .child(self.button("install-summary-engine", if data["summary"]["llama"].is_string() { t("gpui.ui.llama_cpp_engine_installed_update") } else { t("gpui.ui.install_llama_cpp") }, UiAction::Native("summary-engine", Value::Null), cx))
                    .child(self.button("install-summary-model", if data["summary"]["model"].is_string() { t("gpui.ui.model_installed") } else { t("gpui.ui.download_the_summary_model") }, UiAction::Native("summary-model", Value::Null), cx).disabled(data["summary"]["model"].is_string()))
                    .child(self.button("delete-summary", t("gpui.ui.delete_the_engine_and_model"), UiAction::Native("summary-delete", Value::Null), cx).ghost())
                    .child(self.heading(t("tts.settings.title")))
                    .child(self.caption(self.preferences.tts_engine.clone().unwrap_or_else(|| t("gpui.ui.no_audio_cpp_engine_selected").into())))
                    .child(div().flex().flex_wrap().gap_3()
                        .child(self.button("install-tts-engine", t("gpui.ui.install_audio_cpp"), UiAction::Native("tts-engine", Value::Null), cx))
                        .child(self.button("pick-tts-engine", t("gpui.ui.choose_the_engine"), UiAction::Native("tts-pick-engine", Value::Null), cx)));
                if let Some(models) = data["tts"].as_array() {
                    for model in models {
                        let id = model["id"].as_str().unwrap_or_default();
                        let installed = model["installed"].as_bool() == Some(true);
                        body = body.child(
                            div()
                                .p_3()
                                .rounded_lg()
                                .bg(self.palette.card)
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div().flex_1().child(t_args(
                                        "gpui.modelSize",
                                        &[
                                            ("name", id.into()),
                                            (
                                                "size",
                                                model["size_mb"]
                                                    .as_u64()
                                                    .unwrap_or_default()
                                                    .to_string(),
                                            ),
                                        ],
                                    )),
                                )
                                .child(self.button(
                                    SharedString::from(format!("tts-model-{id}")),
                                    if installed {
                                        t("soundboard.deleteHint")
                                    } else {
                                        t("update.download")
                                    },
                                    UiAction::Native(
                                        if installed { "tts-delete" } else { "tts-model" },
                                        json!({ "model": id }),
                                    ),
                                    cx,
                                )),
                        );
                    }
                }
            }
            Page::Camera => {
                body = body
                    .child(self.heading(t("camera.device")))
                    .child(self.caption(t(
                        "gpui.ui.your_camera_choice_takes_effect_the_next_time_it_is_enabled",
                    )))
                    .child(
                        self.button(
                            "camera-default",
                            t("gpui.ui.default_camera"),
                            UiAction::CameraOption("device", json!("")),
                            cx,
                        )
                        .selected(self.preferences.camera_device.is_empty()),
                    );
                #[cfg(feature = "native-voice")]
                if let Some(devices) = self.audio_devices["camera"].as_array() {
                    for (index, device) in devices.iter().enumerate() {
                        body = body.child(
                            self.button(
                                SharedString::from(format!("camera-device-{index}")),
                                device["label"]
                                    .as_str()
                                    .unwrap_or(t("camera.device"))
                                    .to_owned(),
                                UiAction::CameraOption("device", device["id"].clone()),
                                cx,
                            )
                            .selected(
                                device["id"].as_str() == Some(&self.preferences.camera_device),
                            ),
                        );
                    }
                }
                let settings = &self.preferences.camera_settings;
                body = body.child(self.heading(t("camera.effects.background")));
                let mut backgrounds = div().flex().flex_wrap().gap_2();
                for (id, label) in [
                    ("none", t("camera.effects.filters.none")),
                    ("blur", t("layout.bgModeBlur")),
                    ("aurora", t("camera.effects.backgrounds.aurora")),
                    ("sion", "Sion"),
                ] {
                    backgrounds = backgrounds.child(
                        self.button(
                            SharedString::from(format!("camera-bg-{id}")),
                            label,
                            UiAction::CameraOption("background", json!(id)),
                            cx,
                        )
                        .selected(settings["background"].as_str().unwrap_or("none") == id),
                    );
                }
                body = body
                    .child(backgrounds)
                    .child(self.button(
                        "camera-import-bg",
                        t("gpui.ui.choose_an_image_or_gif"),
                        UiAction::PickCameraBackground,
                        cx,
                    ))
                    .child(self.heading(t("camera.effects.filter")));
                let mut filters = div().flex().flex_wrap().gap_2();
                for (id, label) in [
                    ("none", t("camera.effects.backgrounds.none")),
                    ("mono", t("camera.effects.filters.mono")),
                    ("cinema", t("camera.effects.filters.cinema")),
                    ("vhs", "VHS"),
                    ("pixel", "Pixel"),
                ] {
                    filters = filters.child(
                        self.button(
                            SharedString::from(format!("camera-filter-{id}")),
                            label,
                            UiAction::CameraOption("filter", json!(id)),
                            cx,
                        )
                        .selected(settings["filter"].as_str().unwrap_or("none") == id),
                    );
                }
                body = body.child(filters);
                for (key, label) in [
                    ("light", t("camera.effects.light")),
                    ("autoFrame", t("gpui.ui.auto_framing")),
                    ("outline", t("gpui.ui.subject_outline")),
                ] {
                    let enabled = settings[key].as_bool().unwrap_or(false);
                    body = body.child(
                        self.button(
                            SharedString::from(format!("camera-toggle-{key}")),
                            format!("{} {label}", if enabled { "☑" } else { "☐" }),
                            UiAction::CameraOption(key, json!(!enabled)),
                            cx,
                        )
                        .ghost()
                        .selected(enabled),
                    );
                }
                let mut accessories = div().flex().flex_wrap().gap_2();
                for (id, label) in [
                    ("none", t("gpui.ui.no_accessory")),
                    ("glasses", t("camera.effects.accessories.glasses")),
                    ("moustache", t("camera.effects.accessories.moustache")),
                    ("laugh", t("gpui.ui.laughter")),
                ] {
                    accessories = accessories.child(
                        self.button(
                            SharedString::from(format!("camera-accessory-{id}")),
                            label,
                            UiAction::CameraOption("accessory", json!(id)),
                            cx,
                        )
                        .selected(settings["accessory"].as_str().unwrap_or("none") == id),
                    );
                }
                body = body.child(accessories);
            }
            Page::Security => {
                let data = self
                    .overlay
                    .as_ref()
                    .map(|overlay| overlay.data.clone())
                    .unwrap_or_default();
                body = body
                    .child(self.heading(t("gpui.ui.end_to_end_encryption")))
                    .child(self.caption(if data["verified"].as_bool() == Some(true) {
                        t("gpui.ui.this_device_is_verified")
                    } else {
                        t("gpui.ui.verify_this_client_with_another_device_or_restore_your_keys")
                    }))
                    .child(
                        self.button(
                            "start-verification",
                            t("auth.crossDeviceButton"),
                            UiAction::Mutate(Mutation::Verify, String::new(), Value::Null),
                            cx,
                        )
                        .primary(),
                    )
                    .child(self.button(
                        "recover-keys",
                        t("gpui.ui.restore_with_my_recovery_key"),
                        UiAction::Form(FormKind::Recover, String::new()),
                        cx,
                    ));
                if data["verified"].as_bool() == Some(true) {
                    body = body.child(self.button(
                        "new-recovery-key",
                        t("gpui.ui.renew_my_recovery_key"),
                        UiAction::Form(FormKind::RecoveryKey, String::new()),
                        cx,
                    ));
                }
                if data["needs_setup"].as_bool() == Some(true) {
                    body = body.child(self.button(
                        "setup-encryption",
                        t("gpui.ui.set_up_encrypted_backup"),
                        UiAction::Form(FormKind::InitializeEncryption, String::new()),
                        cx,
                    ));
                }
                if let Some(trust) = &self.trust {
                    body = body.child(self.caption(t_args(
                        "gpui.checkingStage",
                        &[("stage", trust.etape.to_owned())],
                    )));
                    if let Some(error) = &trust.erreur {
                        body = body.child(self.caption(error.clone()));
                    }
                    if let Some(image) = &self.verification_qr {
                        if trust.qr.is_some() {
                            body = body
                                .child(
                                    img(image.clone())
                                        .w(px(260.))
                                        .h(px(260.))
                                        .object_fit(ObjectFit::Contain),
                                )
                                .child(self.caption(t(
                                    "gpui.ui.scan_this_code_with_your_other_device_to_verify_it",
                                )))
                                .child(self.button(
                                    "prefer-verification-emojis",
                                    t("qr.verifyEmojis"),
                                    UiAction::Mutate(
                                        Mutation::PreferEmojis,
                                        String::new(),
                                        Value::Null,
                                    ),
                                    cx,
                                ));
                        }
                    }
                    if trust.etape == "qr-scanne" {
                        body = body.child(
                            self.button(
                                "confirm-qr-scan",
                                t("gpui.ui.my_device_scanned_this_code"),
                                UiAction::Mutate(Mutation::ConfirmQr, String::new(), Value::Null),
                                cx,
                            )
                            .primary(),
                        );
                    }
                    if !trust.emojis.is_empty() {
                        let mut emojis = div().flex().flex_wrap().gap_4();
                        for emoji in &trust.emojis {
                            emojis = emojis.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_3xl().child(emoji.emoji.clone()))
                                    .child(self.caption(emoji.name.clone())),
                            );
                        }
                        body = body.child(emojis).child(
                            div()
                                .flex()
                                .gap_3()
                                .child(
                                    self.button(
                                        "confirm-emojis",
                                        t("gpui.ui.the_emojis_match"),
                                        UiAction::Mutate(
                                            Mutation::ConfirmSas,
                                            String::new(),
                                            Value::Null,
                                        ),
                                        cx,
                                    )
                                    .primary(),
                                )
                                .child(self.button(
                                    "reject-emojis",
                                    t("gpui.ui.they_are_different"),
                                    UiAction::Mutate(
                                        Mutation::RejectSas,
                                        String::new(),
                                        Value::Null,
                                    ),
                                    cx,
                                )),
                        );
                    }
                    if !matches!(
                        trust.etape,
                        "idle" | "done" | "cancelled" | "repos" | "termine" | "annule"
                    ) {
                        body = body.child(self.button(
                            "cancel-verification",
                            t("gpui.ui.cancel_verification"),
                            UiAction::Mutate(Mutation::CancelVerify, String::new(), Value::Null),
                            cx,
                        ));
                    }
                }
            }
            Page::Devices => {
                body = body.child(self.heading(t("gpui.ui.connected_devices")));
                let current = match &self.connection {
                    EtatConnexion::Connecte { appareil, .. } => appareil.as_str(),
                    _ => "",
                };
                if let Some(devices) = self
                    .overlay
                    .as_ref()
                    .and_then(|overlay| overlay.data.as_array())
                {
                    for (index, device) in devices.iter().enumerate() {
                        let id = device["deviceId"].as_str().unwrap_or_default();
                        let name = device["displayName"].as_str().unwrap_or(id);
                        let last_seen = device["lastSeenTs"]
                            .as_u64()
                            .and_then(|timestamp| {
                                chrono::DateTime::from_timestamp_millis(timestamp as i64)
                            })
                            .map(|date| {
                                date.with_timezone(&chrono::Local)
                                    .format(t("gpui.fullDateTimeFormat"))
                                    .to_string()
                            })
                            .unwrap_or_default();
                        body = body.child(
                            div()
                                .p_4()
                                .rounded_lg()
                                .bg(self.palette.card)
                                .flex()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .flex_1()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(format!(
                                            "{name}{}",
                                            if id == current {
                                                t("gpui.currentDevice")
                                            } else {
                                                ""
                                            }
                                        ))
                                        .child(self.caption(format!("{id} · {last_seen}"))),
                                )
                                .when(id != current, |row| {
                                    row.child(self.button(
                                        SharedString::from(format!("remove-device-{index}")),
                                        t("voice.disconnect"),
                                        UiAction::Form(FormKind::RemoveDevice, id.into()),
                                        cx,
                                    ))
                                }),
                        );
                    }
                }
            }
            Page::Ignored => {
                body = body.child(self.heading(t("gpui.ui.blocked_people")));
                if let Some(people) = self
                    .overlay
                    .as_ref()
                    .and_then(|overlay| overlay.data.as_array())
                {
                    if people.is_empty() {
                        body = body.child(self.caption(t("gpui.ui.no_blocked_people")));
                    }
                    for (index, person) in people.iter().enumerate() {
                        if let Some(id) = person.as_str() {
                            body = body.child(
                                div()
                                    .p_3()
                                    .rounded_lg()
                                    .bg(self.palette.card)
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(div().flex_1().child(id.to_owned()))
                                    .child(self.button(
                                        SharedString::from(format!("unignore-{index}")),
                                        t("gpui.ui.unblock"),
                                        UiAction::Mutate(
                                            Mutation::Unignore,
                                            id.into(),
                                            Value::Null,
                                        ),
                                        cx,
                                    )),
                            );
                        }
                    }
                }
                body = body.child(self.button(
                    "refresh-ignored",
                    t("admin.pending.refresh"),
                    UiAction::Query(Query::Ignored, String::new()),
                    cx,
                ));
            }
            Page::Notifications => {
                body = body.child(self.heading(t("gpui.ui.system_notifications")));
                for (mode, label) in [
                    (
                        "all",
                        t("gpui.ui.direct_messages_mentions_replies_and_voice_channel"),
                    ),
                    (
                        "mentions",
                        t("gpui.ui.direct_messages_mentions_and_replies"),
                    ),
                    ("minimal", t("settings.notifyMinimal")),
                    ("off", t("gpui.ui.no_notifications")),
                ] {
                    body = body.child(
                        self.button(
                            SharedString::from(format!("notifications-{mode}")),
                            label,
                            UiAction::NotificationMode(mode.into()),
                            cx,
                        )
                        .selected(self.preferences.notification_mode == mode),
                    );
                }
                body = body.child(self.setting_toggle("notification-preview", t("gpui.ui.show_message_content"), self.preferences.notification_preview, cx))
                    .child(self.caption(t("gpui.ui.notifications_are_silent_while_you_use_the_sion_window_your_desktop_ca")));
            }
            Page::Shortcuts => {
                body = body.child(self.heading(t("gpui.ui.keyboard_shortcuts")))
                    .child(self.setting_toggle("global-shortcuts", t("gpui.ui.enable_shortcuts_in_the_background"), self.preferences.global_shortcuts, cx))
                    .child(self.caption(if self.shortcuts_active { t("gpui.ui.global_shortcuts_are_active") } else { t("gpui.ui.your_desktop_will_ask_you_to_confirm_the_keys_window_shortcuts_remain") }))
                    .child(self.setting_toggle("push-to-talk", t("gpui.ui.hold_f10_to_talk"), self.preferences.push_to_talk, cx));
                for (kind, label, value) in [
                    (
                        "mute",
                        t("settings.audioInput"),
                        self.preferences.mute_shortcut.clone(),
                    ),
                    (
                        "deafen",
                        t("controls.deafen"),
                        self.preferences.deafen_shortcut.clone(),
                    ),
                    (
                        "push",
                        t("gpui.ui.push_to_talk"),
                        self.preferences.push_shortcut.clone(),
                    ),
                ] {
                    body = body.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(self.caption(label))
                            .child(
                                div()
                                    .relative()
                                    .child(self.button(
                                        SharedString::from(format!("record-shortcut-{kind}")),
                                        if self.recording_shortcut == Some(kind) {
                                            t("gpui.ui.press_the_keys").into()
                                        } else {
                                            value.to_uppercase()
                                        },
                                        UiAction::RecordShortcut(kind),
                                        cx,
                                    ))
                                    .child(self.record_bounds(&format!("record-shortcut-{kind}"))),
                            ),
                    );
                }
                for (keys, purpose) in [
                    (t("gpui.ui.enter"), t("gpui.ui.send_the_message")),
                    (t("gpui.ui.shift_enter"), t("gpui.ui.new_line")),
                    ("Ctrl + K", t("spaces.searchRooms")),
                    ("Ctrl + B", t("gpui.ui.show_or_hide_channels")),
                    ("Ctrl + ,", t("gpui.ui.open_settings")),
                    ("F8", t("gpui.ui.mute_or_unmute_the_microphone")),
                    ("F9", t("gpui.ui.toggle_deafen")),
                    (t("gpui.ui.escape"), t("gpui.ui.close_the_dialog")),
                ] {
                    body = body.child(
                        div()
                            .flex()
                            .justify_between()
                            .gap_4()
                            .py_2()
                            .border_b_1()
                            .border_color(self.palette.border)
                            .child(purpose)
                            .child(self.caption(keys)),
                    );
                }
            }
            Page::About => {
                body = body.child(self.heading(t("settings.tabAdvanced")));
                for (id, label, target) in [
                    ("profile", t("gpui.ui.my_account"), Page::Profile),
                    ("devices", t("gpui.ui.devices"), Page::Devices),
                    ("security", t("gpui.ui.encryption"), Page::Security),
                    ("models", t("gpui.ui.local_models"), Page::Models),
                    ("camera", t("camera.device"), Page::Camera),
                    ("notifications", "Notifications", Page::Notifications),
                    ("ignored", t("gpui.ui.blocked_people"), Page::Ignored),
                ] {
                    body = body.child(self.button(id, label, UiAction::Page(target), cx).w_full());
                }
                body = body
                    .child(self.heading("Sion"))
                    .child(self.caption(t_args(
                        "gpui.gpuiVersion",
                        &[("version", env!("CARGO_PKG_VERSION").into())],
                    )))
                    .child(t("gpui.ui.voice_and_messages_over_matrix_and_livekit"))
                    .child(self.caption(t("gpui.ui.open_source_mit_apache_2_0")))
                    .child(self.caption(t_args(
                        "gpui.localData",
                        &[("path", self.backend.directory.display().to_string())],
                    )));
            }
            _ => {}
        }
        body.into_any_element()
    }

    fn setting_toggle(
        &self,
        key: &'static str,
        label: &str,
        value: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.control(
            SharedString::from(format!("setting-{key}")),
            UiAction::ToggleSetting(key),
            cx,
        )
        .relative()
        .child(self.record_bounds(&format!("setting-{key}")))
        .w_full()
        .justify_between()
        .gap(px(10.))
        .py(px(6.))
        .rounded(px(8.))
        .text_size(px(12.))
        .text_color(p.text)
        .child(div().flex_1().min_w_0().child(label.to_owned()))
        .child(
            div()
                .relative()
                .w(px(44.))
                .h(px(24.))
                .rounded_full()
                .bg(if value { p.accent } else { p.high })
                .child(
                    div()
                        .absolute()
                        .top(px(3.))
                        .left(px(if value { 23. } else { 3. }))
                        .size(px(18.))
                        .rounded_full()
                        .bg(if value { p.on_accent } else { p.muted }),
                ),
        )
    }

    pub(super) fn apply_camera_settings(&self) {
        self.persist();
        #[cfg(feature = "native-voice")]
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::Devices(
                self.preferences.clone(),
            ));
    }

    pub(super) fn toggle_setting(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match key {
            "dark" => {
                self.preferences.dark = !self.preferences.dark;
                self.palette = Palette::new(&self.preferences);
                Theme::change(
                    if self.preferences.dark {
                        ThemeMode::Dark
                    } else {
                        ThemeMode::Light
                    },
                    Some(window),
                    cx,
                );
                component_theme(&self.preferences, cx);
            }
            "sidebar" => self.preferences.layout.cycle_sidebar(),
            "echo" => self.preferences.echo_cancellation = !self.preferences.echo_cancellation,
            "gain" => self.preferences.auto_gain_control = !self.preferences.auto_gain_control,
            "noise" => self.preferences.noise_suppression = !self.preferences.noise_suppression,
            "share-audio" => {
                self.preferences.share_system_audio = !self.preferences.share_system_audio
            }
            "global-shortcuts" => {
                self.preferences.global_shortcuts = !self.preferences.global_shortcuts;
                self.backend
                    .dispatch(Action::Shortcuts(self.preferences.clone()));
            }
            "push-to-talk" => self.preferences.push_to_talk = !self.preferences.push_to_talk,
            "voice-cues" => {
                self.preferences.voice_channel_sounds = !self.preferences.voice_channel_sounds
            }
            "quiet-cues" => {
                self.preferences.mute_sounds_when_deafened =
                    !self.preferences.mute_sounds_when_deafened
            }
            "notification-preview" => {
                self.preferences.notification_preview = !self.preferences.notification_preview
            }
            _ => return,
        }
        self.persist();
        #[cfg(feature = "native-voice")]
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::Devices(
                self.preferences.clone(),
            ));
    }

    pub(super) fn export_preferences(&self) {
        let mut preferences = self.preferences.clone();
        preferences.drafts.clear();
        preferences.active_room = None;
        preferences.active_space = None;
        preferences.sound_counts.clear();
        preferences.meme_counts.clear();
        let tx = self.backend.events.clone();
        self.backend.runtime.spawn(async move {
            if let Some(file) = rfd::AsyncFileDialog::new()
                .set_file_name("sion-gpui.sionprofil")
                .save_file()
                .await
            {
                let result = async {
                    file.write(&serde_json::to_vec_pretty(&preferences)?)
                        .await?;
                    Ok::<_, anyhow::Error>(())
                }
                .await;
                let event = match result {
                    Ok(()) => Event::Notice(t("gpui.ui.profile_exported").into()),
                    Err(error) => Event::Failed {
                        id: None,
                        message: error.to_string(),
                    },
                };
                let _ = tx.send(event).await;
            }
        });
    }

    pub(super) fn import_preferences(&self, _cx: &mut Context<Self>) {
        let tx = self.backend.events.clone();
        self.backend.runtime.spawn(async move {
            if let Some(file) = rfd::AsyncFileDialog::new()
                .add_filter(t("gpui.ui.sion_gpui_profile"), &["sionprofil", "json"])
                .pick_file()
                .await
            {
                let event = match serde_json::from_slice::<Preferences>(&file.read().await) {
                    Ok(mut preferences) => {
                        preferences.normalize();
                        Event::Preferences(preferences)
                    }
                    Err(error) => Event::Failed {
                        id: None,
                        message: t_args("gpui.profileUnreadable", &[("error", error.to_string())]),
                    },
                };
                let _ = tx.send(event).await;
            }
        });
    }
}
