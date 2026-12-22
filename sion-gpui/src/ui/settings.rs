use super::*;

impl SionApp {
    pub(super) fn render_settings(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = div().flex().flex_col().gap_5();
        match page {
            Page::Profile => return self.render_account_profile(window, cx),
            Page::Appearance => {
                body = self.appearance_controls(super::appearance::AppearancePart::Look, cx);
            }
            Page::Audio => return self.render_audio_settings(cx),
            Page::ChatSettings => {
                return self.render_chat_settings(super::settings_parity::ChatPart::Notifications, cx)
            }
            Page::Models => return self.render_models(cx),
            Page::Camera => {
                body = body.child(self.render_camera_settings(cx));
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
            Page::Devices => return self.render_account_devices(cx),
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
            #[cfg(debug_assertions)]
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
            Page::Shortcuts => return self.render_shortcut_settings(cx),
            Page::About => {
                return self.render_advanced_settings(super::advanced_settings::AdvancedPart::Updates, cx)
            }
            _ => {}
        }
        body.into_any_element()
    }

    #[cfg(debug_assertions)]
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
        self.sync_voice_settings();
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
            "gifs" => {
                self.preferences.enable_gifs = !self.preferences.enable_gifs;
                self.request_gifs(cx);
            }
            "link-previews" => {
                self.preferences.link_previews = !self.preferences.link_previews;
                self.refresh_list();
            }
            "video-import-auto" => {
                // L'interrupteur vit dans le dialogue vidéo : une requête en
                // vol le grise, une bascule concurrente est ignorée.
                if self
                    .chat_video
                    .as_ref()
                    .is_some_and(|video| video.request.is_some())
                {
                    return;
                }
                self.preferences.video_import_auto = !self.preferences.video_import_auto;
                self.video_import_auto_changed(cx);
            }
            "link-previews-encrypted" => {
                self.preferences.previews_in_encrypted_rooms =
                    !self.preferences.previews_in_encrypted_rooms;
                self.refresh_list();
            }
            "auto-join-voice" => {
                self.preferences.auto_join_voice = !self.preferences.auto_join_voice
            }
            "join-muted" => self.preferences.join_muted = !self.preferences.join_muted,
            "muted-alert" => {
                self.preferences.muted_speak_alert = !self.preferences.muted_speak_alert
            }
            "sidebar" => self.preferences.layout.cycle_sidebar(),
            "echo" => self.preferences.echo_cancellation = !self.preferences.echo_cancellation,
            "gain" => self.preferences.auto_gain_control = !self.preferences.auto_gain_control,
            "noise" => self.preferences.noise_suppression = !self.preferences.noise_suppression,
            "share-audio" => {
                self.preferences.share_system_audio = !self.preferences.share_system_audio
            }
            "share-auto-quality" => {
                self.preferences.share_quality_mode =
                    if self.preferences.share_quality_mode == "auto" {
                        "custom".into()
                    } else {
                        "auto".into()
                    };
            }
            "share-cursor-overlay" => {
                // Tauri bascule l'overlay immédiatement si un partage tourne.
                self.preferences.share_cursor_overlay = !self.preferences.share_cursor_overlay;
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
        if key == "video-import-auto" {
            // Réglage propre au dialogue vidéo : ni audio ni partage à
            // resynchroniser, et le dialogue s'est déjà rafraîchi.
            return;
        }
        if key.starts_with("share-") {
            // Les réglages de partage n'ont rien à voir avec les périphériques
            // audio : le moteur mémorise et ajuste l'overlay immédiatement.
            self.sync_share_preferences();
        } else {
            self.sync_voice_settings();
        }
    }

    pub(super) fn export_preferences(&self) {
        let mut preferences = self.preferences.clone();
        preferences.drafts.clear();
        preferences.active_room = None;
        preferences.active_space = None;
        preferences.sound_counts.clear();
        preferences.meme_counts.clear();
        // Profils de navigateur retenus par site : propres à cet appareil
        // (dossiers locaux), ils ne quittent jamais l'appareil.
        preferences.video_sites.clear();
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

impl SionApp {
    /// Rubrique Caméra : l'appareil, puis les effets en sections (mêmes
    /// tuiles que la modale caméra, cinq par rangée), les réglages en lignes
    /// à interrupteur et la remise à zéro.
    fn render_camera_settings(&mut self, cx: &mut Context<Self>) -> Stateful<Div> {
        use super::settings_kit::KitButton;
        let settings = self.camera_effects.editing.clone();
        let background = settings["background"].as_str().unwrap_or("none").to_owned();
        let filter = settings["filter"].as_str().unwrap_or("none").to_owned();
        let accessory = settings["accessory"].as_str().unwrap_or("none").to_owned();
        let blur = settings["blur"].as_u64().unwrap_or(12).clamp(4, 24) as u8;
        let mut name = t("gpui.ui.default_camera").to_owned();
        #[allow(unused_mut)]
        let mut choices = vec![(name.clone(), UiAction::CameraOption("device", json!("")))];
        #[cfg(feature = "native-voice")]
        if let Some(devices) = self.audio_devices["camera"].as_array() {
            for device in devices {
                let label = device["label"]
                    .as_str()
                    .unwrap_or(t("camera.device"))
                    .to_owned();
                if device["id"].as_str() == Some(&self.preferences.camera_device) {
                    name = label.clone();
                }
                choices.push((label, UiAction::CameraOption("device", device["id"].clone())));
            }
        }
        let device = self
            .kit_section(None)
            .child(self.kit_group(
                "camera-settings-device-card",
                vec![self
                    .kit_row(
                        IconName::Video,
                        t("camera.device"),
                        None,
                        Some(self.kit_select("camera-device", name, choices, 200., cx)),
                    )
                    .into_any_element()],
            ))
            .child(self.kit_note(t(
                "gpui.ui.your_camera_choice_takes_effect_the_next_time_it_is_enabled",
            )));
        let mut backgrounds = self
            .kit_section(Some(t("camera.effects.background")))
            .child(self.camera_effect_tiles(
                "background",
                "camera-settings-background",
                5,
                &background,
                cx,
            ));
        if background == "blur" {
            backgrounds = backgrounds.child(self.camera_blur_row("camera-settings-blur", blur, cx));
        }
        backgrounds = backgrounds.child(self.camera_effect_import("camera-settings-import", cx));
        let image = settings["backgroundName"].as_str().unwrap_or("");
        if background == "image" && !image.is_empty() {
            backgrounds = backgrounds.child(self.kit_note(image.to_owned()));
        }
        let toggles = [
            ("light", IconName::Zap, t("camera.effects.light")),
            ("autoFrame", IconName::Video, t("camera.effects.autoFrame")),
            ("outline", IconName::Palette, t("camera.effects.outline")),
        ]
        .into_iter()
        .map(|(key, icon, label)| {
            let enabled = settings[key].as_bool().unwrap_or(false);
            self.kit_switch_row(
                format!("camera-settings-toggle-{key}"),
                UiAction::CameraOption(key, json!(!enabled)),
                icon,
                label,
                None,
                enabled,
                true,
                cx,
            )
            .into_any_element()
        })
        .collect();
        div()
            .id("camera-settings-pane")
            .relative()
            .flex()
            .flex_col()
            .gap(px(16.))
            .w_full()
            .min_w_0()
            .child(self.record_bounds("camera-settings-pane"))
            .child(device)
            .child(backgrounds)
            .child(
                self.kit_section(Some(t("camera.effects.filter"))).child(
                    self.camera_effect_tiles("filter", "camera-settings-filter", 5, &filter, cx),
                ),
            )
            .child(
                self.kit_section(Some(t("camera.effects.adjustments")))
                    .child(self.kit_group("camera-settings-adjustments", toggles)),
            )
            .child(
                self.kit_section(Some(t("camera.effects.accessory"))).child(
                    self.camera_effect_tiles(
                        "accessory",
                        "camera-settings-accessory",
                        5,
                        &accessory,
                        cx,
                    ),
                ),
            )
            .child(self.kit_section(None).child(self.kit_group(
                "camera-settings-reset-card",
                vec![self
                    .kit_row(
                        IconName::RefreshCw,
                        t("camera.effects.reset"),
                        None,
                        Some(
                            self.kit_button(
                                "camera-settings-reset",
                                t("gpui.settingsWindow.reset"),
                                UiAction::CameraEffectsReset,
                                KitButton::Ghost,
                                true,
                                cx,
                            )
                            .into_any_element(),
                        ),
                    )
                    .into_any_element()],
            )))
    }
}
