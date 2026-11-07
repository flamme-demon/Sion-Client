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
            ("general", "Général", IconName::Settings, Page::Appearance),
            ("audio", "Audio", IconName::Headphone, Page::Audio),
            ("channel", "Canal", IconName::Hash, Page::Room),
            (
                "shortcuts",
                "Raccourcis",
                IconName::Keyboard,
                Page::Shortcuts,
            ),
            ("advanced", "Avancé", IconName::Wrench, Page::About),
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
                .child(div().whitespace_nowrap().child(label))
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
                            .child("Paramètres"),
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
                    .child(self.heading("Mon compte"))
                    .child(self.caption(self.user_id().to_owned()))
                    .child(self.button(
                        "change-name",
                        "Changer mon nom affiché",
                        UiAction::Form(FormKind::ProfileName, String::new()),
                        cx,
                    ))
                    .child(self.button("change-avatar", "Changer ma photo", UiAction::Avatar, cx))
                    .child(self.button(
                        "phone-login-qr",
                        "Connecter mon téléphone par QR",
                        UiAction::Form(FormKind::LoginQr, String::new()),
                        cx,
                    ))
                    .child(self.button(
                        "change-password",
                        "Changer mon mot de passe",
                        UiAction::Form(FormKind::Password, String::new()),
                        cx,
                    ))
                    .child(self.button(
                        "open-administration",
                        "Administration du serveur",
                        UiAction::Page(Page::Admin),
                        cx,
                    ))
                    .child(div().h_px().bg(self.palette.border))
                    .child(self.button("logout", "Déconnecter ce client", UiAction::Logout, cx));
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
                    ("input", "Microphone", self.preferences.input_device.clone()),
                    (
                        "output",
                        "Haut-parleur",
                        self.preferences.output_device.clone(),
                    ),
                ] {
                    let mut options = vec![(
                        "Par défaut".into(),
                        UiAction::Device(key.into(), String::new()),
                    )];
                    let mut name = "Par défaut".to_string();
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
                    .child(card().child(self.heading("TRAITEMENT AUDIO"))
                        .child(self.setting_toggle("noise","Suppression de bruit (RNNoise)",self.preferences.noise_suppression,cx))
                        .child(self.caption("Réduit les bruits de fond et préserve la voix."))
                        .child(self.setting_toggle("echo","Annulation d’écho",self.preferences.echo_cancellation,cx))
                        .child(self.setting_toggle("gain","Gain automatique",self.preferences.auto_gain_control,cx)))
                    .child(card().child(self.heading("SONS DU SALON VOCAL"))
                        .child(self.setting_toggle("voice-cues","Connexions et départs",self.preferences.voice_channel_sounds,cx))
                        .child(self.setting_toggle("quiet-cues","Silencieux en sourdine",self.preferences.mute_sounds_when_deafened,cx))
                        .child(self.caption("Les sons Sion de micro et de sourdine confirment toujours ton action.")))
                    .child(card().child(self.heading("PARTAGE"))
                        .child(self.setting_toggle("share-audio","Partager le son système",self.preferences.share_system_audio,cx)))
                    .child(card().child(self.heading("TRANSCRIPTION LOCALE"))
                        .child(self.caption(self.preferences.transcription_model.clone().unwrap_or_else(||"Aucun modèle sélectionné".into())))
                        .child(self.button("select-asr-model","Choisir un modèle",UiAction::PickTranscriptionModel,cx))
                        .child(self.button("manage-models","Gérer les modèles",UiAction::Page(Page::Models),cx)));
            }
            Page::Models => {
                let data = self
                    .overlay
                    .as_ref()
                    .map(|overlay| overlay.data.clone())
                    .unwrap_or_default();
                body = body
                    .child(self.heading("Transcription locale"))
                    .child(self.caption(
                        "Les modèles sont téléchargés à la demande dans le dossier de ce client.",
                    ));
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
                                        "Utiliser"
                                    } else {
                                        "Télécharger"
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
                                            "Supprimer",
                                            UiAction::Native("asr-delete", json!({ "model": id })),
                                            cx,
                                        )
                                        .ghost(),
                                    )
                                }),
                        );
                    }
                }
                body = body.child(self.heading("Comptes-rendus"))
                    .child(self.caption("Le modèle de résumé occupe environ 2,5 Go. La génération reste sur cet ordinateur."))
                    .child(self.button("install-summary-engine", if data["summary"]["llama"].is_string() { "Moteur llama.cpp installé · actualiser" } else { "Installer llama.cpp" }, UiAction::Native("summary-engine", Value::Null), cx))
                    .child(self.button("install-summary-model", if data["summary"]["model"].is_string() { "Modèle installé" } else { "Télécharger le modèle de résumé" }, UiAction::Native("summary-model", Value::Null), cx).disabled(data["summary"]["model"].is_string()))
                    .child(self.button("delete-summary", "Supprimer le moteur et le modèle", UiAction::Native("summary-delete", Value::Null), cx).ghost())
                    .child(self.heading("Voix générées"))
                    .child(self.caption(self.preferences.tts_engine.clone().unwrap_or_else(|| "Aucun moteur audio.cpp sélectionné".into())))
                    .child(div().flex().flex_wrap().gap_3()
                        .child(self.button("install-tts-engine", "Installer audio.cpp", UiAction::Native("tts-engine", Value::Null), cx))
                        .child(self.button("pick-tts-engine", "Choisir le moteur", UiAction::Native("tts-pick-engine", Value::Null), cx)));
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
                                .child(div().flex_1().child(format!(
                                    "{id} · {} Mo",
                                    model["size_mb"].as_u64().unwrap_or_default()
                                )))
                                .child(self.button(
                                    SharedString::from(format!("tts-model-{id}")),
                                    if installed {
                                        "Supprimer"
                                    } else {
                                        "Télécharger"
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
                    .child(self.heading("Caméra"))
                    .child(
                        self.caption("Le choix de caméra prend effet à sa prochaine activation."),
                    )
                    .child(
                        self.button(
                            "camera-default",
                            "Caméra par défaut",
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
                                device["label"].as_str().unwrap_or("Caméra").to_owned(),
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
                body = body.child(self.heading("Arrière-plan"));
                let mut backgrounds = div().flex().flex_wrap().gap_2();
                for (id, label) in [
                    ("none", "Naturel"),
                    ("blur", "Flou"),
                    ("aurora", "Aurore"),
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
                        "Choisir une image ou un GIF",
                        UiAction::PickCameraBackground,
                        cx,
                    ))
                    .child(self.heading("Filtres"));
                let mut filters = div().flex().flex_wrap().gap_2();
                for (id, label) in [
                    ("none", "Aucun"),
                    ("mono", "Noir et blanc"),
                    ("cinema", "Cinéma"),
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
                    ("light", "Corriger la lumière"),
                    ("autoFrame", "Cadrage automatique"),
                    ("outline", "Contour du sujet"),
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
                    ("none", "Sans accessoire"),
                    ("glasses", "Lunettes"),
                    ("moustache", "Moustache"),
                    ("laugh", "Rire"),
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
                    .child(self.heading("Chiffrement de bout en bout"))
                    .child(self.caption(if data["verified"].as_bool() == Some(true) {
                        "Cet appareil est vérifié."
                    } else {
                        "Vérifie ce client avec un autre appareil ou restaure tes clés."
                    }))
                    .child(
                        self.button(
                            "start-verification",
                            "Vérifier avec un autre appareil",
                            UiAction::Mutate(Mutation::Verify, String::new(), Value::Null),
                            cx,
                        )
                        .primary(),
                    )
                    .child(self.button(
                        "recover-keys",
                        "Restaurer avec ma clé de récupération",
                        UiAction::Form(FormKind::Recover, String::new()),
                        cx,
                    ));
                if data["verified"].as_bool() == Some(true) {
                    body = body.child(self.button(
                        "new-recovery-key",
                        "Renouveler ma clé de récupération",
                        UiAction::Form(FormKind::RecoveryKey, String::new()),
                        cx,
                    ));
                }
                if data["needs_setup"].as_bool() == Some(true) {
                    body = body.child(self.button(
                        "setup-encryption",
                        "Configurer la sauvegarde chiffrée",
                        UiAction::Form(FormKind::InitializeEncryption, String::new()),
                        cx,
                    ));
                }
                if let Some(trust) = &self.trust {
                    body = body.child(self.caption(format!("Vérification : {}", trust.etape)));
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
                                .child(self.caption(
                                    "Scanne ce code depuis ton autre appareil pour le vérifier.",
                                ))
                                .child(self.button(
                                    "prefer-verification-emojis",
                                    "Comparer des emojis à la place",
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
                                "C'est bien mon appareil qui a scanné",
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
                                        "Les emojis correspondent",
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
                                    "Ils sont différents",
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
                            "Annuler la vérification",
                            UiAction::Mutate(Mutation::CancelVerify, String::new(), Value::Null),
                            cx,
                        ));
                    }
                }
            }
            Page::Devices => {
                body = body.child(self.heading("Appareils connectés"));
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
                                    .format("%d/%m/%Y %H:%M")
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
                                                " · Cet appareil"
                                            } else {
                                                ""
                                            }
                                        ))
                                        .child(self.caption(format!("{id} · {last_seen}"))),
                                )
                                .when(id != current, |row| {
                                    row.child(self.button(
                                        SharedString::from(format!("remove-device-{index}")),
                                        "Déconnecter",
                                        UiAction::Form(FormKind::RemoveDevice, id.into()),
                                        cx,
                                    ))
                                }),
                        );
                    }
                }
            }
            Page::Ignored => {
                body = body.child(self.heading("Personnes bloquées"));
                if let Some(people) = self
                    .overlay
                    .as_ref()
                    .and_then(|overlay| overlay.data.as_array())
                {
                    if people.is_empty() {
                        body = body.child(self.caption("Aucune personne bloquée."));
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
                                        "Débloquer",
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
                    "Actualiser",
                    UiAction::Query(Query::Ignored, String::new()),
                    cx,
                ));
            }
            Page::Notifications => {
                body = body.child(self.heading("Notifications système"));
                for (mode, label) in [
                    ("all", "Messages privés, mentions, réponses et salon vocal"),
                    ("mentions", "Messages privés, mentions et réponses"),
                    ("minimal", "Messages privés uniquement"),
                    ("off", "Aucune notification"),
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
                body = body.child(self.setting_toggle("notification-preview", "Afficher le contenu des messages", self.preferences.notification_preview, cx))
                    .child(self.caption("Les notifications sont silencieuses lorsque tu utilises la fenêtre Sion. Le bureau permet d'ouvrir le salon et, s'il le prend en charge, de répondre directement."));
            }
            Page::Shortcuts => {
                body = body.child(self.heading("Raccourcis clavier"))
                    .child(self.setting_toggle("global-shortcuts", "Activer les raccourcis en arrière-plan", self.preferences.global_shortcuts, cx))
                    .child(self.caption(if self.shortcuts_active { "Les raccourcis globaux sont actifs." } else { "Le bureau te demandera de confirmer les touches. Les raccourcis de la fenêtre restent disponibles." }))
                    .child(self.setting_toggle("push-to-talk", "Maintenir F10 pour parler", self.preferences.push_to_talk, cx));
                for (kind, label, value) in [
                    ("mute", "Microphone", self.preferences.mute_shortcut.clone()),
                    (
                        "deafen",
                        "Sourdine",
                        self.preferences.deafen_shortcut.clone(),
                    ),
                    (
                        "push",
                        "Maintenir pour parler",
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
                                            "Appuie sur les touches…".into()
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
                    ("Entrée", "Envoyer le message"),
                    ("Maj + Entrée", "Nouvelle ligne"),
                    ("Ctrl + K", "Rechercher un salon"),
                    ("Ctrl + B", "Afficher ou masquer les salons"),
                    ("Ctrl + ,", "Ouvrir les réglages"),
                    ("F8", "Couper ou réactiver le micro"),
                    ("F9", "Activer ou désactiver la sourdine"),
                    ("Échap", "Fermer la fenêtre de dialogue"),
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
                body = body.child(self.heading("Avancé"));
                for (id, label, target) in [
                    ("profile", "Mon compte", Page::Profile),
                    ("devices", "Appareils", Page::Devices),
                    ("security", "Chiffrement", Page::Security),
                    ("models", "Modèles locaux", Page::Models),
                    ("camera", "Caméra", Page::Camera),
                    ("notifications", "Notifications", Page::Notifications),
                    ("ignored", "Personnes bloquées", Page::Ignored),
                ] {
                    body = body.child(self.button(id, label, UiAction::Page(target), cx).w_full());
                }
                body = body
                    .child(self.heading("Sion"))
                    .child(self.caption(format!("Client GPUI {}", env!("CARGO_PKG_VERSION"))))
                    .child("Voix et messages sur Matrix et LiveKit.")
                    .child(self.caption("Logiciel libre · MIT / Apache-2.0"))
                    .child(self.caption(format!(
                        "Données locales : {}",
                        self.backend.directory.display()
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
                    Ok(()) => Event::Notice("Profil exporté".into()),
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
                .add_filter("Profil Sion GPUI", &["sionprofil", "json"])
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
                        message: format!("Profil illisible : {error}"),
                    },
                };
                let _ = tx.send(event).await;
            }
        });
    }
}
