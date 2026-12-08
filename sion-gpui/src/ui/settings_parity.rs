//! Sion's settings sections share the same labels, cards and destinations as
//! SettingsPanel.tsx. Room administration remains a separate dialog.
use super::*;
use super::settings_kit::{KitButton, Segment};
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
    /// Partage d'écran : mêmes réglages, mêmes libellés et même ordre que le
    /// modal Tauri ; résolution et cadence ne s'affichent qu'en mode
    /// personnalisé. Puis l'affichage du partage (conversation ou carte
    /// flottante, hauteur), qui vivait sur l'ancienne page « Disposition ».
    pub(super) fn render_share_settings(&self, cx: &mut Context<Self>) -> Div {
        let custom = partage_reglages_avances(&self.preferences.share_quality_mode);
        let mut quality = vec![self
            .kit_setting_row(
                "share-auto-quality",
                IconName::Screen,
                t("screenShare.autoQuality"),
                Some(t("screenShare.autoQualityDesc").into()),
                !custom,
                cx,
            )
            .into_any_element()];
        if custom {
            let resolutions = [("720", "720p"), ("1080", "1080p"), ("1440", "1440p")];
            quality.push(
                self.kit_row(
                    IconName::Screen,
                    t("screenShare.resolution"),
                    None,
                    Some(
                        self.kit_segmented(
                            "share-resolution",
                            resolutions
                                .into_iter()
                                .map(|(value, label)| {
                                    Segment::new(
                                        format!("share-resolution-{value}"),
                                        label,
                                        UiAction::SettingValue("share-resolution", value.into()),
                                        self.preferences.share_resolution
                                            == value.parse::<u32>().unwrap_or(0),
                                    )
                                })
                                .collect(),
                            false,
                            cx,
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
            quality.push(
                self.kit_row(
                    IconName::Zap,
                    t("screenShare.framerate"),
                    None,
                    Some(
                        self.kit_segmented(
                            "share-framerate",
                            [5u32, 15, 30, 60]
                                .into_iter()
                                .map(|framerate| {
                                    Segment::new(
                                        format!("share-framerate-{framerate}"),
                                        format!("{framerate} fps"),
                                        UiAction::SettingValue(
                                            "share-framerate",
                                            framerate.to_string(),
                                        ),
                                        self.preferences.share_framerate == framerate,
                                    )
                                })
                                .collect(),
                            false,
                            cx,
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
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
        quality.push(
            self.kit_row(
                IconName::Package,
                t("screenShare.codec"),
                Some(hint.into()),
                Some(self.kit_select("share-codec", selected, choices, 150., cx)),
            )
            .into_any_element(),
        );
        let mut quality_section = self
            .kit_section(Some(t("gpui.settingsWindow.captions.quality")))
            .child(self.kit_group("share-settings-card", quality));
        if custom {
            quality_section = quality_section.child(self.kit_note(t("screenShare.advancedHint")));
        }
        quality_section = quality_section.child(self.kit_note(t(if custom {
            "screenShare.hint"
        } else {
            "screenShare.autoHint"
        })));
        let during = self
            .kit_section(Some(t("gpui.settingsWindow.captions.duringShare")))
            .child(self.kit_group(
                "share-during-card",
                vec![
                    self.kit_setting_row(
                        "share-audio",
                        IconName::Volume2,
                        t("screenShare.audio"),
                        None,
                        self.preferences.share_system_audio,
                        cx,
                    )
                    .into_any_element(),
                    self.kit_setting_row(
                        "share-cursor-overlay",
                        IconName::Mouse,
                        t("screenShare.cursorOverlay"),
                        Some(t("screenShare.cursorOverlayDesc").into()),
                        self.preferences.share_cursor_overlay,
                        cx,
                    )
                    .into_any_element(),
                ],
            ));
        let floating = self.preferences.layout.share_floating;
        let height = self.preferences.layout.share_height_vh;
        let display = self
            .kit_section(Some(t("gpui.settingsWindow.captions.display")))
            .child(self.kit_group(
                "share-dock-card",
                vec![
                    self.kit_row(
                        IconName::Layout,
                        t("gpui.settingsWindow.shareWhere"),
                        None,
                        Some(
                            self.kit_segmented(
                                "share-dock",
                                vec![
                                    Segment::new(
                                        "share-dock-inline",
                                        t("gpui.shareInline"),
                                        UiAction::LayoutOption("share-dock", "inline".into()),
                                        !floating,
                                    ),
                                    Segment::new(
                                        "share-dock-floating",
                                        t("gpui.shareFloat"),
                                        UiAction::LayoutOption("share-dock", "floating".into()),
                                        floating,
                                    ),
                                ],
                                false,
                                cx,
                            )
                            .into_any_element(),
                        ),
                    )
                    .into_any_element(),
                    self.kit_row(
                        IconName::Layout,
                        t("gpui.settingsWindow.shareHeight"),
                        Some(t("gpui.settingsWindow.shareHeightHint").into()),
                        Some(
                            self.kit_stepper(
                                (
                                    "share-height-minus",
                                    UiAction::LayoutOption("share-height", (height - 5.).to_string()),
                                ),
                                format!("{} %", height as u32),
                                (
                                    "share-height-plus",
                                    UiAction::LayoutOption("share-height", (height + 5.).to_string()),
                                ),
                                cx,
                            )
                            .into_any_element(),
                        ),
                    )
                    .into_any_element(),
                ],
            ));
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(quality_section)
            .child(during)
            .child(display)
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
    /// Micros (`input`) ou sorties (`output`) listés par le moteur vocal.
    #[cfg(feature = "native-voice")]
    fn listed_audio_devices(&self, kind: &str) -> Vec<(String, String)> {
        self.audio_devices[kind]
            .as_array()
            .map(|entries| {
                entries
                    .iter()
                    .map(|entry| {
                        let id = entry["id"].as_str().unwrap_or_default();
                        (id.to_owned(), entry["name"].as_str().unwrap_or(id).to_owned())
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Enregistre l'identifiant et le nom du périphérique choisi (vide : défaut).
    #[cfg(feature = "native-voice")]
    pub(super) fn select_audio_device(&mut self, kind: &str, id: String) {
        let name = if id.is_empty() {
            String::new()
        } else {
            self.listed_audio_devices(kind)
                .into_iter()
                .find(|device| device.0 == id)
                .map(|device| device.1)
                .unwrap_or_default()
        };
        let p = &mut self.preferences;
        if kind == "input" {
            (p.input_device, p.input_device_name) = (id, name);
        } else {
            (p.output_device, p.output_device_name) = (id, name);
        }
        self.persist();
    }

    /// Tient à jour le périphérique enregistré d'après la liste reçue : son
    /// nom s'il a changé, son identifiant s'il n'est retrouvé que par son nom
    /// (Windows change parfois l'identifiant, voir `audio_device`).
    #[cfg(feature = "native-voice")]
    pub(super) fn relink_audio_devices(&mut self) {
        let inputs = self.listed_audio_devices("input");
        let outputs = self.listed_audio_devices("output");
        let p = &mut self.preferences;
        let input =
            crate::audio_device::refresh(&inputs, &mut p.input_device, &mut p.input_device_name);
        let output = crate::audio_device::refresh(
            &outputs,
            &mut p.output_device,
            &mut p.output_device_name,
        );
        if input || output {
            self.persist();
        }
    }

    pub(super) fn render_audio_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut devices = Vec::new();
        for (key, label, icon, selected) in [
            (
                "input",
                "settings.audioInput",
                IconName::Mic,
                self.preferences.input_device.clone(),
            ),
            (
                "output",
                "settings.audioOutput",
                IconName::Volume2,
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
            devices.push(
                self.kit_row(
                    icon,
                    t(label),
                    None,
                    Some(self.kit_select(&format!("audio-{key}"), name, choices, 200., cx)),
                )
                .into_any_element(),
            );
        }
        devices.push(
            self.kit_row(
                IconName::Play,
                t("settings.speakerTestStart"),
                None,
                Some(
                    self.kit_button(
                        "audio-test-speaker",
                        t("gpui.settingsWindow.test"),
                        UiAction::AudioTestSpeaker,
                        KitButton::Ghost,
                        true,
                        cx,
                    )
                    .into_any_element(),
                ),
            )
            .into_any_element(),
        );
        // Seuil : la barre suit le niveau du micro, le curseur règle le seuil.
        let level = self.audio_level;
        let threshold = self
            .kit_panel("settings-audio-threshold-card")
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(13.))
                    .child(t("settings.micThreshold"))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.outline)
                            .child(format!("{}", (self.preferences.mic_threshold * 1000.).round())),
                    ),
            )
            .child(
                div()
                    .h(px(6.))
                    .w_full()
                    .rounded(px(3.))
                    .bg(p.card)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative((level * 10.).clamp(0., 1.)))
                            .rounded(px(3.))
                            .bg(if level > self.preferences.mic_threshold {
                                p.green
                            } else {
                                p.outline
                            }),
                    ),
            )
            .child(
                div()
                    .relative()
                    .child(Slider::new(&self.audio_sliders[0]))
                    .child(self.record_bounds("audio-threshold")),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(11.))
                    .text_color(p.outline)
                    .child(t("settings.sensitive"))
                    .child(t("settings.aggressive")),
            );
        let mut processing = vec![self
            .kit_setting_row(
                "noise",
                IconName::Zap,
                t("settings.noiseSuppression"),
                Some(t("settings.noiseSuppressionDesc").into()),
                self.preferences.noise_suppression,
                cx,
            )
            .into_any_element()];
        if self.preferences.noise_suppression {
            processing.push(
                self.kit_row(
                    IconName::Sliders,
                    t("settings.aiNoiseSuppressionMix"),
                    Some(t("settings.aiNoiseSuppressionMixDesc").into()),
                    Some(
                        self.kit_slider(
                            "audio-noise-mix",
                            &self.audio_sliders[1],
                            format!("{} %", (self.preferences.noise_mix * 100.).round()),
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        processing.push(
            self.kit_setting_row(
                "echo",
                IconName::Volume2,
                t("settings.echoCancellation"),
                Some(t("settings.echoCancellationDesc").into()),
                self.preferences.echo_cancellation,
                cx,
            )
            .into_any_element(),
        );
        processing.push(
            self.kit_setting_row(
                "gain",
                IconName::Sliders,
                t("settings.autoGainControl"),
                Some(t("settings.autoGainControlDesc").into()),
                self.preferences.auto_gain_control,
                cx,
            )
            .into_any_element(),
        );
        let qualities = [
            ("voice", "settings.audioQualityVoice"),
            ("voiceHD", "settings.audioQualityVoiceHD"),
            ("musicStereo", "settings.audioQualityMusicStereo"),
        ];
        let quality = qualities
            .iter()
            .find(|(id, _)| *id == self.preferences.audio_quality)
            .map(|(_, key)| t(key))
            .unwrap_or("");
        processing.push(
            self.kit_row(
                IconName::Music,
                t("settings.audioQuality"),
                None,
                Some(
                    self.kit_select(
                        "audio-quality",
                        quality.into(),
                        qualities
                            .into_iter()
                            .map(|(id, label)| {
                                (
                                    t(label).into(),
                                    UiAction::SettingValue("audio-quality", id.into()),
                                )
                            })
                            .collect(),
                        200.,
                        cx,
                    ),
                ),
            )
            .into_any_element(),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                self.kit_section(Some(t("gpui.settingsWindow.captions.devices")))
                    .child(self.kit_group("settings-audio-devices-card", devices)),
            )
            .child(
                self.kit_section(Some(t("gpui.settingsWindow.captions.mic")))
                    .child(threshold)
                    .child(self.kit_note(t("gpui.settingsWindow.micHint"))),
            )
            .child(
                self.kit_section(Some(t("settings.audioProcessing")))
                    .child(self.kit_group("settings-audio-processing-card", processing)),
            )
            .child(
                self.kit_section(Some(t("gpui.settingsWindow.captions.inVoice"))).child(
                    self.kit_group(
                        "settings-audio-voice-card",
                        vec![
                            self.kit_setting_row(
                                "join-muted",
                                IconName::Mic,
                                t("settings.joinMuted"),
                                Some(t("settings.joinMutedDesc").into()),
                                self.preferences.join_muted,
                                cx,
                            )
                            .into_any_element(),
                            self.kit_setting_row(
                                "muted-alert",
                                IconName::Bell,
                                t("settings.mutedSpeakAlert"),
                                Some(t("settings.mutedSpeakAlertDesc").into()),
                                self.preferences.muted_speak_alert,
                                cx,
                            )
                            .into_any_element(),
                        ],
                    ),
                ),
            )
            .into_any_element()
    }
    /// Un son : nom et fichier, écouter, changer (fichier ou lien),
    /// revenir au son par défaut.
    fn settings_cue_row(
        &self,
        key: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let configured = self.preferences.voice_sounds.get(key);
        let name = configured
            .and_then(|s| s.label.clone())
            .unwrap_or_else(|| t("settings.cueDefault").into());
        let view = cx.entity().downgrade();
        let source = Button::new(SharedString::from(format!("cue-source-{key}")))
            .icon(Icon::new(IconName::Folder).size(px(14.)).text_color(p.muted))
            .ghost()
            .xsmall()
            .h(px(28.))
            .w(px(28.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.outline_variant)
            .tooltip(t("gpui.settingsWindow.cueChange"))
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
        let controls = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .flex_shrink_0()
            .child(self.kit_icon_button(
                format!("cue-preview-{key}"),
                IconName::Play,
                UiAction::CuePreview(key),
                Some("gpui.settingsWindow.cueListen"),
                cx,
            ))
            .child(
                div()
                    .relative()
                    .child(source)
                    .child(self.record_bounds(&format!("cue-source-{key}"))),
            )
            .when(configured.is_some(), |d| {
                d.child(self.kit_icon_button(
                    format!("cue-reset-{key}"),
                    IconName::X,
                    UiAction::CueReset(key),
                    Some("gpui.settingsWindow.cueReset"),
                    cx,
                ))
            });
        self.kit_row(
            IconName::Music,
            t(label),
            Some(name.into()),
            Some(controls.into_any_element()),
        )
        .into_any_element()
    }
    /// Une rubrique tirée de l'ancien onglet Canal : notifications et sons,
    /// liens et GIF, partage d'écran, ou transcription et résumé.
    pub(super) fn render_chat_settings(&self, part: ChatPart, cx: &mut Context<Self>) -> AnyElement {
        let body = div().flex().flex_col().gap(px(16.));
        match part {
            ChatPart::Share => body.child(self.render_share_settings(cx)),
            ChatPart::Links => body.child(self.render_link_settings(cx)),
            ChatPart::Transcription => body.child(self.render_transcription_settings(cx)),
            ChatPart::Notifications => self.render_notification_settings(body, cx),
        }
        .into_any_element()
    }

    fn render_notification_settings(&self, mut body: Div, cx: &mut Context<Self>) -> Div {
        let modes = [
            ("minimal", "gpui.settingsWindow.notifyMinimalShort", "settings.notifyMinimal"),
            ("mentions", "gpui.settingsWindow.notifyMentionsShort", "settings.notifyMentions"),
            ("all", "settings.notificationAll", "settings.notifyAll"),
        ];
        let selected = modes
            .iter()
            .position(|(id, _, _)| *id == self.preferences.notification_mode)
            .unwrap_or(1);
        body = body.child(
            self.kit_section(Some(t("settings.notifications")))
                .child(
                    self.kit_segmented(
                        "settings-notification-card",
                        modes
                            .iter()
                            .enumerate()
                            .map(|(i, (id, label, _))| {
                                Segment::new(
                                    format!("notification-mode-{id}"),
                                    t(label),
                                    UiAction::NotificationMode((*id).into()),
                                    i == selected,
                                )
                            })
                            .collect(),
                        true,
                        cx,
                    ),
                )
                .child(self.kit_note({
                    let mode = t(modes[selected].2).trim_end_matches('.');
                    format!("{mode}. {}", t("settings.notifyPokeAlways"))
                })),
        );
        let mut voice = vec![self
            .kit_setting_row(
                "voice-cues",
                IconName::Headphone,
                t("settings.voiceChannelSounds"),
                Some(t("settings.voiceChannelSoundsDesc").into()),
                self.preferences.voice_channel_sounds,
                cx,
            )
            .into_any_element()];
        if self.preferences.voice_channel_sounds {
            for (key, label) in [
                ("join", "settings.cueJoin"),
                ("leave", "settings.cueLeave"),
                ("timeout", "settings.cueTimeout"),
            ] {
                voice.push(self.settings_cue_row(key, label, cx));
            }
        }
        voice.push(
            self.kit_setting_row(
                "quiet-cues",
                IconName::Volume2,
                t("settings.muteSoundsWhenDeafened"),
                Some(t("settings.muteSoundsWhenDeafenedDesc").into()),
                self.preferences.mute_sounds_when_deafened,
                cx,
            )
            .into_any_element(),
        );
        body = body.child(
            self.kit_section(Some(t("gpui.settingsWindow.captions.voiceRoom")))
                .child(self.kit_group("settings-voice-card", voice)),
        );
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
            let rows = cues
                .into_iter()
                .map(|(key, label)| self.settings_cue_row(key, label, cx))
                .collect();
            body = body.child(
                self.kit_section(Some(t(section)))
                    .child(self.kit_group(&format!("settings-cues-card-{section}"), rows))
                    .child(self.kit_note(t(description))),
            );
        }
        body
    }

    fn render_link_settings(&self, cx: &mut Context<Self>) -> Div {
        let source = |setting| match setting {
            crate::links::PreviewSourceSetting::ServerThenClient => {
                t("settings.linkPreviewsSourceServerThenClient")
            }
            crate::links::PreviewSourceSetting::Server => t("settings.linkPreviewsSourceServer"),
            crate::links::PreviewSourceSetting::Client => t("settings.linkPreviewsSourceClient"),
        };
        let choices = [
            ("server_then_client", crate::links::PreviewSourceSetting::ServerThenClient),
            ("server", crate::links::PreviewSourceSetting::Server),
            ("client", crate::links::PreviewSourceSetting::Client),
        ]
        .into_iter()
        .map(|(id, setting)| {
            (
                source(setting).to_owned(),
                UiAction::SettingValue("link-previews-source", id.into()),
            )
        })
        .collect();
        self.kit_section(None)
            .child(self.kit_group(
                "settings-link-previews-card",
                vec![
                    self.kit_setting_row(
                        "link-previews",
                        IconName::Link,
                        t("settings.linkPreviews"),
                        Some(t("settings.linkPreviewsDesc").into()),
                        self.preferences.link_previews,
                        cx,
                    )
                    .into_any_element(),
                    self.kit_row(
                        IconName::Globe,
                        t("settings.linkPreviewsSource"),
                        None,
                        Some(self.kit_select(
                            "link-previews-source",
                            source(self.preferences.preview_source).to_owned(),
                            choices,
                            180.,
                            cx,
                        )),
                    )
                    .into_any_element(),
                    self.kit_setting_row(
                        "link-previews-encrypted",
                        IconName::Lock,
                        t("settings.linkPreviewsEncrypted"),
                        Some(t("settings.linkPreviewsEncryptedDesc").into()),
                        self.preferences.previews_in_encrypted_rooms,
                        cx,
                    )
                    .into_any_element(),
                    self.kit_setting_row(
                        "gifs",
                        IconName::Gif,
                        t("settings.enableGifs"),
                        Some(t("settings.enableGifsDesc").into()),
                        self.preferences.enable_gifs,
                        cx,
                    )
                    .into_any_element(),
                ],
            ))
            .child(self.kit_note(t("settings.linkPreviewsSourceHelp")))
    }

    /// Transcription de réunion (un modèle par ligne, choisi comme un bouton
    /// radio), langue parlée pour Whisper, puis le résumé IA.
    fn render_transcription_settings(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let presets = [
            (
                "parakeet-v3",
                "settings.transcribeModelParakeet",
                "settings.transcribeModelParakeetHint",
            ),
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
        ];
        let preset = self.preferences.transcription_preset.as_str();
        let preset = if presets.iter().any(|(id, _, _)| *id == preset) {
            preset
        } else {
            "parakeet-v3"
        };
        let data = self
            .overlay
            .as_ref()
            .map(|o| o.data.clone())
            .unwrap_or_default();
        let ready = Self::model_inventory_ready(&data);
        let mut models = Vec::new();
        for (id, label, hint) in presets {
            let on = id == preset;
            let installed = data["asr"].as_array().is_some_and(|models| {
                models
                    .iter()
                    .any(|m| m["id"].as_str() == Some(id) && m["path"].is_string())
            });
            let status = if on {
                self.asset_control("settings-asr-download", "asr", id, cx)
                    .into_any_element()
            } else {
                div()
                    .flex_shrink_0()
                    .text_size(px(12.))
                    .text_color(if installed { p.green } else { p.outline })
                    .child(t(if !ready {
                        "gpui.models.checking"
                    } else if installed {
                        "settings.assetDownloaded"
                    } else {
                        "settings.assetMissing"
                    }))
                    .into_any_element()
            };
            let key = format!("transcription-model-{id}");
            models.push(
                self.bare_control(
                    SharedString::from(key.clone()),
                    UiAction::SettingValue("transcription-model", id.into()),
                    cx,
                )
                .relative()
                .w_full()
                .min_w_0()
                .min_h(px(42.))
                .px(px(12.))
                .py(px(7.))
                .gap(px(12.))
                .justify_start()
                .rounded(px(0.))
                .text_size(px(13.))
                .text_color(p.text)
                .hover(move |style| style.bg(p.highest))
                .child(
                    div()
                        .flex_shrink_0()
                        .size(px(16.))
                        .rounded_full()
                        .border_2()
                        .border_color(if on { p.accent } else { p.outline })
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(on, |d| d.child(div().size(px(8.)).rounded_full().bg(p.accent))),
                )
                .child(self.kit_label(t(label), Some(t(hint).into())))
                .child(status)
                .child(self.record_bounds(&key))
                .into_any_element(),
            );
        }
        let mut body = div().flex().flex_col().gap(px(16.)).child(
            self.kit_section(Some(t("settings.transcribeTitle")))
                .child(self.kit_group("settings-transcription-card", models))
                .child(self.kit_note(t("settings.transcribeDesc"))),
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
            body = body.child(self.kit_section(None).child(self.kit_group(
                "settings-transcription-language-card",
                vec![self
                    .kit_row(
                        IconName::Globe,
                        t("settings.transcribeLang"),
                        None,
                        Some(self.kit_select(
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
                            180.,
                            cx,
                        )),
                    )
                    .into_any_element()],
            )));
        }
        body.child(
            self.kit_section(Some(t("settings.assetSummary")))
                .child(self.kit_group(
                    "settings-summary-card",
                    vec![
                        self.kit_row(
                            IconName::Package,
                            t("gpui.settingsWindow.summaryEngine"),
                            None,
                            Some(
                                self.asset_button(
                                    "settings-summary-engine",
                                    "summary-engine",
                                    "",
                                    false,
                                    cx,
                                )
                                .into_any_element(),
                            ),
                        )
                        .into_any_element(),
                        self.kit_row(
                            IconName::Package,
                            t("gpui.settingsWindow.summaryModel"),
                            None,
                            Some(
                                self.asset_button(
                                    "settings-summary-download",
                                    "summary-model",
                                    "",
                                    false,
                                    cx,
                                )
                                .into_any_element(),
                            ),
                        )
                        .into_any_element(),
                    ],
                ))
                .child(self.kit_note(t("settings.assetSummaryHint"))),
        )
    }

    pub(super) fn render_shortcut_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        let key_label = |key: &'static str, value: &str, empty: bool| {
            if self.recording_shortcut == Some(key) {
                t("settings.pressKey").to_owned()
            } else if empty && value.is_empty() {
                t("settings.none").to_owned()
            } else {
                crate::shortcuts::display(value)
            }
        };
        let mut main = Vec::new();
        for (key, label, icon, value) in [
            (
                "mute",
                "settings.muteShortcut",
                IconName::Mic,
                &self.preferences.mute_shortcut,
            ),
            (
                "deafen",
                "settings.deafenShortcut",
                IconName::Headphone,
                &self.preferences.deafen_shortcut,
            ),
        ] {
            main.push(
                self.kit_row(
                    icon,
                    t(label),
                    None,
                    Some(
                        self.kit_key(
                            &format!("record-shortcut-{key}"),
                            key_label(key, value, true),
                            self.recording_shortcut == Some(key),
                            UiAction::RecordShortcut(key),
                            cx,
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        // Extensions du port : raccourcis globaux et maintien pour parler.
        // Tauri n'a que les deux champs ci-dessus.
        main.push(
            self.kit_setting_row(
                "global-shortcuts",
                IconName::Keyboard,
                t("gpui.ui.enable_shortcuts_in_the_background"),
                Some(t("gpui.settingsWindow.globalShortcutsHint").into()),
                self.preferences.global_shortcuts,
                cx,
            )
            .into_any_element(),
        );
        let talk = vec![
            self.kit_setting_row(
                "push-to-talk",
                IconName::Mic,
                t("gpui.ui.push_to_talk"),
                None,
                self.preferences.push_to_talk,
                cx,
            )
            .into_any_element(),
            self.kit_row(
                IconName::Keyboard,
                t("gpui.dispositionPushShortcut"),
                None,
                Some(
                    self.kit_key(
                        "record-shortcut-push",
                        key_label("push", &self.preferences.push_shortcut, false),
                        self.recording_shortcut == Some("push"),
                        UiAction::RecordShortcut("push"),
                        cx,
                    )
                    .into_any_element(),
                ),
            )
            .into_any_element(),
        ];
        // Couper la soundboard ou la memeboard d'une touche (aucune par
        // défaut) : la croix retire la touche.
        let mut boards = Vec::new();
        for (kind, label, icon, value) in [
            (
                "toggle-sound",
                "gpui.boardShortcuts.toggleSoundboard",
                IconName::Soundboard,
                &self.preferences.soundboard_shortcut,
            ),
            (
                "toggle-meme",
                "gpui.boardShortcuts.toggleMemeboard",
                IconName::Memeboard,
                &self.preferences.memeboard_shortcut,
            ),
        ] {
            let recording = self.recording_shortcut == Some(kind);
            let text = if recording {
                t("settings.pressKey").to_owned()
            } else if value.is_empty() {
                t("gpui.boardShortcuts.noKey").to_owned()
            } else {
                crate::shortcuts::display(value)
            };
            let refused = self.refused_shortcuts.iter().any(|action| {
                action
                    == if kind == "toggle-sound" {
                        crate::shortcuts::TOGGLE_SOUNDBOARD
                    } else {
                        crate::shortcuts::TOGGLE_MEMEBOARD
                    }
            });
            let mut right = div().flex().items_center().gap(px(6.)).child(
                self.kit_key(
                    &format!("record-shortcut-{kind}"),
                    text,
                    recording,
                    UiAction::RecordShortcut(kind),
                    cx,
                )
                .when(refused, |d| d.border_color(self.palette.orange)),
            );
            if value.is_empty() {
                self.forget_preview_bounds(&format!("clear-shortcut-{kind}"));
            } else {
                right = right.child(self.kit_icon_button(
                    format!("clear-shortcut-{kind}"),
                    IconName::X,
                    UiAction::ClearShortcut(kind),
                    Some("gpui.boardShortcuts.clearToggle"),
                    cx,
                ));
            }
            boards.push(
                self.kit_row(
                    icon,
                    t(label),
                    refused.then(|| SharedString::from(t("gpui.boardShortcuts.refusedShort"))),
                    Some(right.into_any_element()),
                )
                .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                self.kit_section(None)
                    .child(self.kit_group("settings-shortcuts-card", main)),
            )
            .child(
                self.kit_section(Some(t("gpui.settingsWindow.captions.talk")))
                    .child(self.kit_group("settings-push-card", talk))
                    .child(self.kit_note(t("settings.shortcutHint"))),
            )
            .child(
                self.kit_section(Some(t("gpui.boardShortcuts.boardsCaption")))
                    .child(self.kit_group("settings-board-toggles-card", boards))
                    .child(self.kit_note(t("gpui.boardShortcuts.toggleHint"))),
            )
            .child(self.render_board_shortcut_list(cx))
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
