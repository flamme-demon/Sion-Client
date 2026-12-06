//! Sion's settings sections share the same labels, cards and destinations as
//! SettingsPanel.tsx. Room administration remains a separate dialog.
use super::*;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};

/// Les plafonds de résolution et de cadence ne s'affichent qu'en mode
/// personnalisé, comme le repli « Réglages avancés » du modal Tauri.
pub(super) fn partage_reglages_avances(mode: &str) -> bool {
    mode == "custom"
}

/// Morceaux de l'ancien onglet Canal, répartis entre quatre rubriques.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ChatPart {
    Notifications,
    Links,
    Share,
    Transcription,
}

impl SionApp {
    pub(super) fn preview_settings_action(&self, action: &str, key: &str) {
        #[cfg(debug_assertions)]
        let _ = std::fs::write(
            self.backend.directory.join("preview-settings-action.json"),
            json!({"action":action,"key":key}).to_string(),
        );
        #[cfg(not(debug_assertions))]
        let _ = (action, key);
    }

    pub(super) fn settings_card(&self) -> Div {
        div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .p(px(16.))
            .rounded(px(16.))
            // Sur le fond `card` de la fenêtre Paramètres, un cran plus clair.
            .bg(self.palette.high)
            .flex()
            .flex_col()
    }
    /// Carte de réglages identifiée dans la trace : le harnais vérifie que
    /// chaque contrôle enregistré reste dans la carte qui le porte.
    pub(super) fn settings_card_keyed(&self, key: &str) -> Div {
        self.settings_card().child(self.record_bounds(key))
    }
    pub(super) fn settings_heading(&self, key: &'static str) -> Div {
        div()
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(t(key).to_uppercase())
    }
    pub(super) fn settings_small_button(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        self.control(id.clone(), action, cx)
            .relative()
            .flex_shrink_0()
            .min_w(px(88.))
            .min_h(px(36.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(12.))
            .border_1()
            .border_color(self.palette.outline_variant)
            .bg(self.palette.high)
            .text_color(self.palette.text)
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .text_center()
                    .line_height(relative(1.3))
                    .child(label.into())
                    .child(self.record_bounds(&format!("{id}-label"))),
            )
            .child(self.record_bounds(&id))
    }
    pub(super) fn settings_switch(
        &self,
        key: &'static str,
        label: impl Into<SharedString>,
        description: Option<&'static str>,
        value: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let mut text = div().flex_1().min_w_0().child(
            div()
                .text_size(px(14.))
                .line_height(relative(1.35))
                .child(label.into()),
        );
        if let Some(key) = description {
            text = text.child(
                div()
                    .pt(px(2.))
                    .text_size(px(12.))
                    .line_height(relative(1.45))
                    .text_color(p.muted)
                    .child(t(key)),
            );
        }
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(text)
            .child(self.switch_control(key, value, cx))
    }
    /// Interrupteur : la piste garde sa teinte au survol (assombrie quand il
    /// est allumé), au lieu de passer au gris qui effaçait le bouton clair.
    pub(super) fn switch_control(
        &self,
        key: &'static str,
        value: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let hover = if value {
            self.hover_fill(p.accent)
        } else {
            p.highest
        };
        self.bare_control(
            SharedString::from(format!("setting-{key}")),
            UiAction::ToggleSetting(key),
            cx,
        )
        .relative()
        .w(px(44.))
        .h(px(24.))
        .rounded_full()
        .bg(if value { p.accent } else { p.high })
        .hover(move |style| style.bg(hover))
        .child(
            div()
                .absolute()
                .top(px(3.))
                .left(px(if value { 23. } else { 3. }))
                .size(px(18.))
                .rounded_full()
                .bg(if value { p.on_accent } else { p.muted }),
        )
        .child(self.record_bounds(&format!("setting-{key}")))
    }
    pub(super) fn settings_select(
        &self,
        id: &str,
        label: String,
        choices: Vec<(String, UiAction)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Le panneau fait 280 px : le libellé tient dans 172 px, le reste du
        // champ est au chevron et à la marge. Même rendu que le select des
        // options de partage (`components.rs::panel_select`).
        const LABEL_WIDTH: f32 = 172.;
        self.panel_select(
            &format!("settings-{id}"),
            label,
            choices,
            LABEL_WIDTH,
            &format!("settings-{id}"),
            &format!("settings-{id}-label"),
            cx,
        )
    }
    /// Bouton segmenté des réglages de partage (résolution, cadence) : même
    /// rendu que les boutons du modal Tauri, avec le rectangle relevé pour le
    /// harnais.
    pub(super) fn share_choice(
        &self,
        id: &str,
        label: &str,
        action: UiAction,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let accent_hover = self.hover_fill(p.accent);
        self.bare_control(SharedString::from(id.to_owned()), action, cx)
            .relative()
            .flex_1()
            .min_w(px(0.))
            .justify_center()
            .px(px(4.))
            .py(px(8.))
            .rounded(px(10.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .when(selected, |d| {
                d.bg(p.accent)
                    .text_color(p.on_accent)
                    .hover(move |style| style.bg(accent_hover))
            })
            .when(!selected, |d| {
                d.bg(p.high)
                    .text_color(p.text)
                    .hover(|style| style.bg(p.highest))
            })
            .child(label.to_owned())
            .child(self.record_bounds(id))
    }
    /// Carte « Partage d'écran » de Paramètres → Canal : mêmes réglages, mêmes
    /// libellés et même ordre que le modal Tauri ; résolution et cadence ne
    /// s'affichent qu'en mode personnalisé.
    pub(super) fn render_share_settings(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let custom = partage_reglages_avances(&self.preferences.share_quality_mode);
        let mut card = self
            .settings_card()
            .child(self.record_bounds("share-settings-card"))
            .gap(px(14.))
            .child(self.settings_heading("screenShare.title"))
            .child(self.settings_switch(
                "share-auto-quality",
                t("screenShare.autoQuality"),
                Some("screenShare.autoQualityDesc"),
                !custom,
                cx,
            ));
        if custom {
            let resolutions = [("720", "720p"), ("1080", "1080p"), ("1440", "1440p")];
            let mut row = div().flex().gap_2();
            for (value, label) in resolutions {
                row = row.child(self.share_choice(
                    &format!("share-resolution-{value}"),
                    label,
                    UiAction::SettingValue("share-resolution", value.into()),
                    self.preferences.share_resolution == value.parse::<u32>().unwrap_or(0),
                    cx,
                ));
            }
            card = card
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(t("screenShare.resolution")),
                )
                .child(row);
            let framerates = [5u32, 15, 30, 60];
            let mut row = div().flex().gap_2();
            for framerate in framerates {
                row = row.child(self.share_choice(
                    &format!("share-framerate-{framerate}"),
                    &format!("{framerate} fps"),
                    UiAction::SettingValue("share-framerate", framerate.to_string()),
                    self.preferences.share_framerate == framerate,
                    cx,
                ));
            }
            card = card
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(t("screenShare.framerate")),
                )
                .child(row)
                .child(self.caption(t("screenShare.advancedHint")));
        }
        let codecs = [
            ("auto", "screenShare.codecAuto"),
            ("av1", "screenShare.codecAv1"),
            ("h264", "screenShare.codecH264"),
            ("vp9", "screenShare.codecVp9"),
            ("vp8", "screenShare.codecVp8"),
        ];
        let selected = codecs
            .iter()
            .find(|(id, _)| *id == self.preferences.share_codec)
            .map(|(_, key)| t(key).to_owned())
            .unwrap_or_else(|| t("screenShare.codecAuto").to_owned());
        let choices = codecs
            .iter()
            .map(|(id, key)| {
                (
                    t(key).to_owned(),
                    UiAction::SettingValue("share-codec", (*id).into()),
                )
            })
            .collect();
        let hint = if self.preferences.share_codec == "auto" {
            let pick =
                crate::screenshare_options::resolve_share_codec("auto", false).to_uppercase();
            t_args("screenShare.codecHintAuto", &[("pick", pick.into())])
        } else {
            t(match self.preferences.share_codec.as_str() {
                "av1" => "screenShare.codecHintAv1",
                "h264" => "screenShare.codecHintH264",
                "vp9" => "screenShare.codecHintVp9",
                _ => "screenShare.codecHintVp8",
            })
            .to_owned()
        };
        card = card
            .child(
                div()
                    .mt(px(2.))
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(p.outline_variant)
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(t("screenShare.codec")),
            )
            .child(self.settings_select("share-codec", selected, choices, cx))
            .child(self.caption(hint))
            .child(
                div()
                    .mt(px(2.))
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(p.outline_variant)
                    .child(self.settings_switch(
                        "share-audio",
                        t("screenShare.audio"),
                        None,
                        self.preferences.share_system_audio,
                        cx,
                    )),
            )
            .child(self.settings_switch(
                "share-cursor-overlay",
                t("screenShare.cursorOverlay"),
                Some("screenShare.cursorOverlayDesc"),
                self.preferences.share_cursor_overlay,
                cx,
            ))
            .child(self.caption(t(if custom {
                "screenShare.hint"
            } else {
                "screenShare.autoHint"
            })));
        card
    }
    /// Mode d'affichage et hauteur du partage : ces deux contrôles vivaient
    /// sur l'ancienne page « Disposition » ; Tauri les expose par la carte et
    /// la poignée du partage, la carte « Partage d'écran » de Paramètres →
    /// Canal est leur surface la plus proche.
    pub(super) fn render_share_dock_settings(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let card = || self.settings_card().gap(px(12.));
        card()
            .child(self.record_bounds("share-dock-card"))
            .child(self.settings_heading("gpui.dispositionShareDock"))
            // À 280 px les deux libellés ne tiennent pas côte à côte : le
            // second sortait de la carte. Empilés, chaque option occupe la
            // largeur de la carte et l'active garde le marquage des autres
            // segments du panneau.
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        self.instrumented(
                            "share-dock-inline",
                            self.button(
                                "share-inline",
                                t("gpui.shareInline"),
                                UiAction::LayoutOption("share-dock", "inline".into()),
                                cx,
                            )
                            .w_full()
                            .selected(!self.preferences.layout.share_floating)
                            .when(!self.preferences.layout.share_floating, |b| {
                                b.text_color(p.accent)
                            }),
                        )
                        .w_full()
                        .child(self.record_bounds("share-display-inline")),
                    )
                    .child(
                        self.instrumented(
                            "share-dock-floating",
                            self.button(
                                "share-floating",
                                t("gpui.shareFloat"),
                                UiAction::LayoutOption("share-dock", "floating".into()),
                                cx,
                            )
                            .w_full()
                            .selected(self.preferences.layout.share_floating)
                            .when(self.preferences.layout.share_floating, |b| {
                                b.text_color(p.accent)
                            }),
                        )
                        .w_full()
                        .child(self.record_bounds("share-display-floating")),
                    ),
            )
            .child(self.caption(t_args(
                "gpui.shareMaxHeight",
                &[(
                    "height",
                    (self.preferences.layout.share_height_vh as u32).to_string(),
                )],
            )))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(t("layout.resizeShareView")),
                    )
                    .child(self.step_button(
                        "share-height-minus".into(),
                        "−",
                        UiAction::LayoutOption(
                            "share-height",
                            (self.preferences.layout.share_height_vh - 5.).to_string(),
                        ),
                        cx,
                    ))
                    .child(self.step_button(
                        "share-height-plus".into(),
                        "+",
                        UiAction::LayoutOption(
                            "share-height",
                            (self.preferences.layout.share_height_vh + 5.).to_string(),
                        ),
                        cx,
                    )),
            )
    }
    pub(super) fn select_theme(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(theme) = self
            .preferences
            .custom_themes
            .iter()
            .find(|t| t.id == id)
            .cloned()
        {
            self.preferences.theme_id = theme.id;
            self.preferences.theme_tokens = theme.tokens;
            self.preferences.dark = theme.mode == "dark";
        } else if matches!(id, "sion-dark" | "sion-light" | "sion-amoled") {
            self.preferences.theme_id = id.into();
            self.preferences.theme_tokens.clear();
            self.preferences.dark = id != "sion-light";
        } else {
            return;
        }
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
        self.persist();
    }
    #[cfg(feature = "native-voice")]
    pub(super) fn sync_share_preferences(&self) {
        // Même en aperçu : le service est réel, il mémorise les réglages et
        // recrée/détruit l'overlay selon l'état de partage (aucun partage en
        // aperçu, donc aucune fenêtre).
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::SharePreferences(
                self.preferences.clone(),
            ));
    }
    #[cfg(not(feature = "native-voice"))]
    pub(super) fn sync_share_preferences(&self) {}

    pub(super) fn sync_voice_settings(&self) {
        #[cfg(feature = "native-voice")]
        if !self.preview_mode {
            self.backend
                .voice
                .dispatch(crate::voice::VoiceCommand::Devices(
                    self.preferences.clone(),
                ));
        }
    }
    pub(super) fn setting_value(
        &mut self,
        key: &str,
        value: String,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        match key {
            "default-channel" => {
                self.preferences.default_channel = value;
                // Le choix referme la liste peinte à la racine.
                self.default_channel_open = false;
            }
            "link-previews-source" => {
                let Some(source) = crate::links::PreviewSourceSetting::parse(&value) else {
                    return;
                };
                self.preferences.preview_source = source;
                // Les cartes déjà chargées viennent peut-être de l'autre
                // source : on repart de zéro pour respecter le nouveau choix.
                self.link_previews.clear();
                self.persist();
                self.refresh_list();
                return;
            }
            "audio-quality" => self.preferences.audio_quality = value,
            "transcription-model" => {
                if !matches!(
                    value.as_str(),
                    "whisper-base" | "whisper-small" | "whisper-medium" | "parakeet-v3"
                ) {
                    return;
                }
                self.preferences.transcription_preset = value.clone();
                self.preferences.transcription_model = self
                    .overlay
                    .as_ref()
                    .and_then(|o| o.data["asr"].as_array())
                    .and_then(|models| {
                        models
                            .iter()
                            .find(|m| m["id"].as_str() == Some(value.as_str()))
                    })
                    .and_then(|m| m["path"].as_str())
                    .map(str::to_owned);
            }
            "transcription-language" => self.preferences.transcription_language = value,
            "share-codec" => {
                if !matches!(value.as_str(), "auto" | "av1" | "h264" | "vp9" | "vp8") {
                    return;
                }
                self.preferences.share_codec = value;
            }
            "share-resolution" => {
                let Ok(resolution) = value.parse::<u32>() else {
                    return;
                };
                if !matches!(resolution, 720 | 1080 | 1440) {
                    return;
                }
                self.preferences.share_resolution = resolution;
                // Choisir une valeur active le mode personnalisé, comme le
                // modal Tauri.
                self.preferences.share_quality_mode = "custom".into();
            }
            "share-framerate" => {
                let Ok(framerate) = value.parse::<u32>() else {
                    return;
                };
                if !matches!(framerate, 5 | 15 | 30 | 60) {
                    return;
                }
                self.preferences.share_framerate = framerate;
                self.preferences.share_quality_mode = "custom".into();
            }
            _ => return,
        }
        self.persist();
        if key.starts_with("share-") {
            self.sync_share_preferences();
        } else {
            self.sync_voice_settings();
        }
    }
    pub(super) fn setting_number(&mut self, key: &str, value: f32) {
        if !value.is_finite() {
            return;
        }
        match key {
            "mic-threshold" => self.preferences.mic_threshold = value.clamp(0.001, 0.1),
            "noise-mix" => self.preferences.noise_mix = value.clamp(0., 1.),
            _ => return,
        }
        self.persist();
        self.sync_voice_settings();
    }
    pub(super) fn render_audio_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut devices = self
            .settings_card_keyed("settings-audio-devices-card")
            .gap(px(14.));
        for (key, label, selected) in [
            (
                "input",
                "settings.audioInput",
                self.preferences.input_device.clone(),
            ),
            (
                "output",
                "settings.audioOutput",
                self.preferences.output_device.clone(),
            ),
        ] {
            let mut name = t("settings.defaultDevice").to_owned();
            let mut choices = vec![(name.clone(), UiAction::Device(key.into(), String::new()))];
            #[cfg(feature = "native-voice")]
            if let Some(entries) = self.audio_devices[key].as_array() {
                for entry in entries {
                    let id = entry["id"].as_str().unwrap_or_default();
                    let label = entry["name"].as_str().unwrap_or(id);
                    if id == "default" || id.is_empty() {
                        continue;
                    }
                    if selected == id {
                        name = label.into();
                    }
                    choices.push((label.into(), UiAction::Device(key.into(), id.into())));
                }
            }
            if !selected.is_empty() && name == t("settings.defaultDevice") {
                name = t("settings.nativeAudioDeviceMissing").into();
            }
            devices = devices.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().text_size(px(14.)).child(t(label)))
                    .child(self.settings_select(&format!("audio-{key}"), name, choices, cx)),
            );
        }
        let level = self.audio_level;
        devices = devices
            .child(
                div()
                    .border_t_1()
                    .border_color(p.outline_variant)
                    .pt(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(14.))
                            .child(t("settings.micThreshold"))
                            .child(self.caption(format!(
                                "{}",
                                (self.preferences.mic_threshold * 1000.).round()
                            ))),
                    )
                    .child(
                        div()
                            .relative()
                            .h(px(28.))
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .top(px(10.))
                                    .h(px(8.))
                                    .rounded(px(4.))
                                    .bg(p.highest)
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative((level * 10.).clamp(0., 1.)))
                                            .rounded(px(4.))
                                            .bg(if level > self.preferences.mic_threshold {
                                                p.accent
                                            } else {
                                                p.muted
                                            }),
                                    ),
                            )
                            .child(Slider::new(&self.audio_sliders[0]))
                            .child(self.record_bounds("audio-threshold")),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(t("settings.sensitive"))
                            .child(t("settings.aggressive")),
                    ),
            )
            .child(
                self.settings_small_button(
                    "audio-test-speaker",
                    t("settings.speakerTestStart"),
                    UiAction::AudioTestSpeaker,
                    cx,
                )
                .bg(p.accent_container)
                .text_color(p.on_accent_container)
                .child(self.record_bounds("audio-test-speaker")),
            );
        let mut processing = self
            .settings_card_keyed("settings-audio-processing-card")
            .gap(px(14.))
            .child(self.settings_heading("settings.audioProcessing"));
        processing = processing.child(self.settings_switch(
            "noise",
            format!("{} (RNNoise)", t("settings.noiseSuppression")),
            Some("settings.noiseSuppressionDesc"),
            self.preferences.noise_suppression,
            cx,
        ));
        if self.preferences.noise_suppression {
            processing = processing.child(
                div()
                    .pl(px(12.))
                    .border_l_2()
                    .border_color(p.outline_variant)
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(13.))
                            .child(t("settings.aiNoiseSuppressionMix"))
                            .child(self.caption(format!(
                                "{}%",
                                (self.preferences.noise_mix * 100.).round()
                            ))),
                    )
                    .child(Slider::new(&self.audio_sliders[1]))
                    .child(self.caption(t("settings.aiNoiseSuppressionMixDesc"))),
            );
        }
        processing = processing
            .child(self.settings_switch(
                "echo",
                t("settings.echoCancellation"),
                Some("settings.echoCancellationDesc"),
                self.preferences.echo_cancellation,
                cx,
            ))
            .child(self.settings_switch(
                "gain",
                t("settings.autoGainControl"),
                Some("settings.autoGainControlDesc"),
                self.preferences.auto_gain_control,
                cx,
            ));
        let choices = [
            ("voice", "settings.audioQualityVoice"),
            ("voiceHD", "settings.audioQualityVoiceHD"),
            ("musicStereo", "settings.audioQualityMusicStereo"),
        ];
        let selected = choices
            .iter()
            .find(|(id, _)| *id == self.preferences.audio_quality)
            .map(|(_, key)| t(key))
            .unwrap_or("");
        processing = processing.child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().text_size(px(14.)).child(t("settings.audioQuality")))
                .child(
                    self.settings_select(
                        "audio-quality",
                        selected.into(),
                        choices
                            .into_iter()
                            .map(|(id, label)| {
                                (
                                    t(label).into(),
                                    UiAction::SettingValue("audio-quality", id.into()),
                                )
                            })
                            .collect(),
                        cx,
                    ),
                ),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(devices)
            .child(processing)
            .child(
                self.settings_card_keyed("settings-audio-voice-card")
                    .gap(px(14.))
                    .child(self.settings_switch(
                        "muted-alert",
                        t("settings.mutedSpeakAlert"),
                        Some("settings.mutedSpeakAlertDesc"),
                        self.preferences.muted_speak_alert,
                        cx,
                    ))
                    .child(self.settings_switch(
                        "join-muted",
                        t("settings.joinMuted"),
                        Some("settings.joinMutedDesc"),
                        self.preferences.join_muted,
                        cx,
                    )),
            )
            .into_any_element()
    }
    fn settings_cue_row(
        &self,
        key: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let configured = self.preferences.voice_sounds.get(key);
        let name = configured
            .and_then(|s| s.label.clone())
            .unwrap_or_else(|| t("settings.cueDefault").into());
        let view = cx.entity().downgrade();
        let source = Button::new(SharedString::from(format!("cue-source-{key}")))
            .icon(IconName::Paperclip)
            .ghost()
            .xsmall()
            .h(px(30.))
            .w(px(30.))
            .rounded(px(8.))
            .bg(p.high)
            .dropdown_menu(move |menu, _, _| {
                let file_view = view.clone();
                let url_view = view.clone();
                menu.item(PopupMenuItem::new(t("soundboard.modeFile")).on_click(
                    move |_, window, cx| {
                        let _ = file_view.update(cx, |this, cx| {
                            this.act(UiAction::CueSource(key), window, cx)
                        });
                    },
                ))
                .item(
                    PopupMenuItem::new(t("soundboard.modeUrl")).on_click(move |_, window, cx| {
                        let _ = url_view.update(cx, |this, cx| {
                            this.act(UiAction::Form(FormKind::CueUrl, key.into()), window, cx)
                        });
                    }),
                )
            });
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .pt(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_size(px(13.)).child(t(label)))
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.outline)
                            .text_ellipsis()
                            .child(name),
                    ),
            )
            .child(
                self.control(
                    SharedString::from(format!("cue-preview-{key}")),
                    UiAction::CuePreview(key),
                    cx,
                )
                .relative()
                .px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .bg(p.high)
                .text_color(p.text)
                .child("▶")
                .child(self.record_bounds(&format!("cue-preview-{key}"))),
            )
            .child(
                div()
                    .relative()
                    .child(source)
                    .child(self.record_bounds(&format!("cue-source-{key}"))),
            )
            .when(configured.is_some(), |d| {
                d.child(
                    self.icon_control(
                        SharedString::from(format!("cue-reset-{key}")),
                        IconName::X,
                        UiAction::CueReset(key),
                        cx,
                    )
                    .size(px(28.))
                    .rounded(px(8.))
                    .bg(p.high),
                )
            })
    }
    /// Une rubrique tirée de l'ancien onglet Canal : notifications et sons,
    /// liens et GIF, partage d'écran, ou transcription et résumé.
    pub(super) fn render_chat_settings(&self, part: ChatPart, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let modes = [
            ("minimal", "settings.notifyMinimal"),
            ("mentions", "settings.notifyMentions"),
            ("all", "settings.notifyAll"),
        ];
        let selected = modes
            .iter()
            .position(|(id, _)| *id == self.preferences.notification_mode)
            .unwrap_or(1);
        let mut choices = div()
            .relative()
            .h(px(32.))
            .mx(px(6.))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(14.))
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(p.highest),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(14.))
                    .h(px(4.))
                    .w(relative(selected as f32 * 0.5))
                    .rounded(px(2.))
                    .bg(p.accent),
            );
        for (i, (id, _)) in modes.iter().enumerate() {
            let size = if i == selected { 20. } else { 10. };
            choices = choices.child(
                self.control(
                    SharedString::from(format!("notification-mode-{id}")),
                    UiAction::NotificationMode((*id).into()),
                    cx,
                )
                .absolute()
                .left(relative(i as f32 * 0.5))
                .ml(px(-16.))
                .top_0()
                .size(px(32.))
                .child(div().size(px(size)).rounded_full().bg(if i <= selected {
                    p.accent
                } else {
                    p.highest
                }))
                .child(self.record_bounds(&format!("notification-mode-{id}"))),
            );
        }
        let mut body = div().flex().flex_col().gap(px(16.));
        if part == ChatPart::Share {
            // Réglages de partage : mêmes options que le modal Tauri, puis
            // le mode d'affichage et la hauteur du partage.
            return body
                .child(self.render_share_settings(cx))
                .child(self.render_share_dock_settings(cx))
                .into_any_element();
        }
        let notifications = self.settings_card_keyed("settings-notification-card")
                    .gap(px(14.))
                    .child(self.settings_heading("settings.notifications"))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(14.))
                            .child(t("settings.notificationMode"))
                            .child(self.caption(if selected == 0 {
                                "Minimal"
                            } else if selected == 1 {
                                "Mentions"
                            } else {
                                t("settings.notificationAll")
                            })),
                    )
                    .child(choices)
                    .child(self.caption(t(modes[selected].1)))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.outline)
                            .child(t("settings.notifyPokeAlways")),
                    );
        if part == ChatPart::Links {
            return body.child(
                self.settings_card_keyed("settings-link-previews-card")
                    .gap(px(14.))
                    .child(self.settings_switch(
                        "link-previews",
                        t("settings.linkPreviews"),
                        Some("settings.linkPreviewsDesc"),
                        self.preferences.link_previews,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .child(t("settings.linkPreviewsSource")),
                            )
                            .child(
                                self.settings_select(
                                    "link-previews-source",
                                    match self.preferences.preview_source {
                                        crate::links::PreviewSourceSetting::ServerThenClient => {
                                            t("settings.linkPreviewsSourceServerThenClient")
                                        }
                                        crate::links::PreviewSourceSetting::Server => {
                                            t("settings.linkPreviewsSourceServer")
                                        }
                                        crate::links::PreviewSourceSetting::Client => {
                                            t("settings.linkPreviewsSourceClient")
                                        }
                                    }
                                    .to_owned(),
                                    vec![
                                        (
                                            t("settings.linkPreviewsSourceServerThenClient")
                                                .to_owned(),
                                            UiAction::SettingValue(
                                                "link-previews-source",
                                                "server_then_client".into(),
                                            ),
                                        ),
                                        (
                                            t("settings.linkPreviewsSourceServer").to_owned(),
                                            UiAction::SettingValue(
                                                "link-previews-source",
                                                "server".into(),
                                            ),
                                        ),
                                        (
                                            t("settings.linkPreviewsSourceClient").to_owned(),
                                            UiAction::SettingValue(
                                                "link-previews-source",
                                                "client".into(),
                                            ),
                                        ),
                                    ],
                                    cx,
                                ),
                            )
                            .child(self.caption(t("settings.linkPreviewsSourceHelp"))),
                    )
                    .child(self.settings_switch(
                        "link-previews-encrypted",
                        t("settings.linkPreviewsEncrypted"),
                        Some("settings.linkPreviewsEncryptedDesc"),
                        self.preferences.previews_in_encrypted_rooms,
                        cx,
                    ))
                    .child(self.settings_switch(
                        "gifs",
                        t("settings.enableGifs"),
                        Some("settings.enableGifsDesc"),
                        self.preferences.enable_gifs,
                        cx,
                    )),
            )
            .into_any_element();
        }
        if part == ChatPart::Notifications {
            body = body.child(notifications);
        }
        let presets = [
            (
                "whisper-base",
                "settings.transcribeModelBase",
                "settings.transcribeModelBaseHint",
            ),
            (
                "whisper-small",
                "settings.transcribeModelSmall",
                "settings.transcribeModelSmallHint",
            ),
            (
                "whisper-medium",
                "settings.transcribeModelMedium",
                "settings.transcribeModelMediumHint",
            ),
            (
                "parakeet-v3",
                "settings.transcribeModelParakeet",
                "settings.transcribeModelParakeetHint",
            ),
        ];
        let preset = self.preferences.transcription_preset.as_str();
        let selected = presets
            .iter()
            .find(|(id, _, _)| *id == preset)
            .unwrap_or(&presets[3]);
        let data = self
            .overlay
            .as_ref()
            .map(|o| o.data.clone())
            .unwrap_or_default();
        let installed = data["asr"].as_array().is_some_and(|models| {
            models
                .iter()
                .any(|m| m["id"].as_str() == Some(preset) && m["path"].is_string())
        });
        let mut transcription = self
            .settings_card_keyed("settings-transcription-card")
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(14.))
                    .child(t("settings.transcribeTitle")),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .mb(px(6.))
                    .child(t("settings.transcribeDesc")),
            )
            .child(self.caption(t("settings.transcribeModel")))
            .child(
                self.settings_select(
                    "transcription-model",
                    t(selected.1).into(),
                    presets
                        .into_iter()
                        .map(|(id, label, _)| {
                            (
                                t(label).into(),
                                UiAction::SettingValue("transcription-model", id.into()),
                            )
                        })
                        .collect(),
                    cx,
                ),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(p.outline)
                    .child(t(selected.2)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(11.))
                            .text_color(if installed { p.green } else { p.muted })
                            .child(t(if !Self::model_inventory_ready(&data) {
                                "gpui.models.checking"
                            } else if installed {
                                "settings.assetDownloaded"
                            } else {
                                "settings.assetMissing"
                            })),
                    )
                    .child(
                        self.asset_control("settings-asr-download", "asr", preset, cx)
                            .flex_none(),
                    ),
            );
        if preset.starts_with("whisper") {
            let languages = [
                ("auto", "settings.transcribeLangAuto"),
                ("fr", "settings.languageFr"),
                ("en", "settings.languageEn"),
            ];
            let label = languages
                .iter()
                .find(|(id, _)| *id == self.preferences.transcription_language)
                .map(|(_, label)| t(label))
                .unwrap_or(t("settings.transcribeLangAuto"));
            transcription = transcription
                .child(
                    div()
                        .mt(px(4.))
                        .child(self.caption(t("settings.transcribeLang"))),
                )
                .child(
                    self.settings_select(
                        "transcription-language",
                        label.into(),
                        languages
                            .into_iter()
                            .map(|(id, key)| {
                                (
                                    t(key).into(),
                                    UiAction::SettingValue("transcription-language", id.into()),
                                )
                            })
                            .collect(),
                        cx,
                    ),
                );
        }
        transcription = transcription.child(
            div()
                .mt(px(4.))
                .pt(px(10.))
                .border_t_1()
                .border_color(p.outline_variant)
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(self.caption(t("settings.assetSummary")))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.outline)
                        .child(t("settings.assetSummaryHint")),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(self.asset_control(
                            "settings-summary-engine",
                            "summary-engine",
                            "",
                            cx,
                        ))
                        .child(self.asset_control(
                            "settings-summary-download",
                            "summary-model",
                            "",
                            cx,
                        )),
                ),
        );
        if part == ChatPart::Transcription {
            return body.child(transcription).into_any_element();
        }
        let mut voice = self
            .settings_card_keyed("settings-voice-card")
            .child(self.settings_switch(
                "voice-cues",
                t("settings.voiceChannelSounds"),
                Some("settings.voiceChannelSoundsDesc"),
                self.preferences.voice_channel_sounds,
                cx,
            ))
            .child(
                div()
                    .mt(px(8.))
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(p.highest)
                    .child(self.settings_switch(
                        "quiet-cues",
                        t("settings.muteSoundsWhenDeafened"),
                        Some("settings.muteSoundsWhenDeafenedDesc"),
                        self.preferences.mute_sounds_when_deafened,
                        cx,
                    )),
            );
        if self.preferences.voice_channel_sounds {
            for (key, label) in [
                ("join", "settings.cueJoin"),
                ("leave", "settings.cueLeave"),
                ("timeout", "settings.cueTimeout"),
            ] {
                voice = voice.child(self.settings_cue_row(key, label, cx));
            }
        }
        body = body.child(voice);
        for (section, description, cues) in [
            (
                "settings.eventSoundsSection",
                "settings.eventSoundsDesc",
                vec![
                    ("poke", "settings.cuePoke"),
                    ("kick", "settings.cueKick"),
                    ("memberKicked", "settings.cueMemberKicked"),
                ],
            ),
            (
                "settings.actionSoundsSection",
                "settings.actionSoundsDesc",
                vec![
                    ("mute", "settings.cueMute"),
                    ("unmute", "settings.cueUnmute"),
                    ("deafen", "settings.cueDeafen"),
                    ("undeafen", "settings.cueUndeafen"),
                ],
            ),
        ] {
            let mut card = self
                .settings_card_keyed(&format!("settings-cues-card-{section}"))
                .child(self.caption(t(description)));
            for (key, label) in cues {
                card = card.child(self.settings_cue_row(key, label, cx));
            }
            body = body.child(self.settings_heading(section)).child(card);
        }
        body.into_any_element()
    }
    pub(super) fn render_shortcut_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut card = self
            .settings_card_keyed("settings-shortcuts-card")
            .gap(px(12.));
        for (key, label, value) in [
            (
                "mute",
                "settings.muteShortcut",
                &self.preferences.mute_shortcut,
            ),
            (
                "deafen",
                "settings.deafenShortcut",
                &self.preferences.deafen_shortcut,
            ),
        ] {
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(div().text_size(px(14.)).child(t(label)))
                    .child(
                        self.control(
                            SharedString::from(format!("record-shortcut-{key}")),
                            UiAction::RecordShortcut(key),
                            cx,
                        )
                        .relative()
                        .min_w(px(80.))
                        .px(px(14.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if self.recording_shortcut == Some(key) {
                            p.accent
                        } else {
                            p.outline_variant
                        })
                        .bg(if self.recording_shortcut == Some(key) {
                            p.accent_container
                        } else {
                            p.card
                        })
                        .text_size(px(12.))
                        .text_color(p.text)
                        .child(if self.recording_shortcut == Some(key) {
                            t("settings.pressKey").to_owned()
                        } else if value.is_empty() {
                            t("settings.none").into()
                        } else {
                            value.to_uppercase()
                        })
                        .child(self.record_bounds(&format!("record-shortcut-{key}"))),
                    ),
            );
        }
        // Extensions du port : raccourcis globaux et maintien pour parler. Tauri
        // n'a que les deux champs ci-dessus ; ces réglages vivaient sur
        // l'ancienne page « Disposition » et rejoignent l'onglet des raccourcis.
        card = card
            .child(
                div()
                    .mt(px(2.))
                    .pt(px(10.))
                    .border_t_1()
                    .border_color(p.outline_variant)
                    .child(self.settings_switch(
                        "global-shortcuts",
                        t("gpui.ui.enable_shortcuts_in_the_background"),
                        None,
                        self.preferences.global_shortcuts,
                        cx,
                    )),
            )
            .child(self.settings_switch(
                "push-to-talk",
                t("gpui.ui.push_to_talk"),
                None,
                self.preferences.push_to_talk,
                cx,
            ))
            // Le champ portait « CTRL-ALT-SPACE » sans légende.
            .child(self.caption(t("gpui.dispositionPushShortcut")))
            .child(
                self.control("record-shortcut-push", UiAction::RecordShortcut("push"), cx)
                    .relative()
                    .min_w(px(80.))
                    .px(px(14.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(if self.recording_shortcut == Some("push") {
                        p.accent
                    } else {
                        p.outline_variant
                    })
                    .bg(if self.recording_shortcut == Some("push") {
                        p.accent_container
                    } else {
                        p.card
                    })
                    .text_size(px(12.))
                    .text_color(p.text)
                    .child(self.record_bounds("record-shortcut-push"))
                    .child(if self.recording_shortcut == Some("push") {
                        t("settings.pressKey").to_owned()
                    } else {
                        self.preferences.push_shortcut.to_uppercase()
                    }),
            );
        card.child(self.caption(t("settings.shortcutHint")))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::partage_reglages_avances;

    #[test]
    fn les_plafonds_de_partage_ne_s_affichent_qu_en_mode_personnalise() {
        assert!(partage_reglages_avances("custom"));
        assert!(!partage_reglages_avances("auto"));
        // Valeur inconnue : traitée comme le défaut automatique.
        assert!(!partage_reglages_avances(""));
    }
}
