use super::*;
use gpui_component::color_picker::ColorPicker;

impl SionApp {
    pub(super) fn appearance_controls(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut themes = div().flex().flex_col().gap(px(6.));
        let mut choices: Vec<(String, String, Option<String>)> = [
            ("sion-dark", "Sion Dark"),
            ("sion-light", "Sion Light"),
            ("sion-amoled", "Sion AMOLED"),
        ]
        .into_iter()
        .map(|(id, name)| (id.into(), name.into(), None))
        .collect();
        choices.extend(
            self.preferences
                .custom_themes
                .iter()
                .map(|th| (th.id.clone(), th.name.clone(), th.author.clone())),
        );
        for (id, name, author) in choices {
            let active = self.preferences.theme_id == id;
            let mut preference = self.preferences.clone();
            preference.theme_id = id.clone();
            if let Some(th) = self.preferences.custom_themes.iter().find(|th| th.id == id) {
                preference.theme_tokens = th.tokens.clone();
                preference.dark = th.mode == "dark";
            } else {
                preference.theme_tokens.clear();
                preference.dark = id != "sion-light";
            }
            let colors = Palette::new(&preference);
            let mut swatches = div().flex().items_center().flex_shrink_0();
            for (i, color) in [colors.background, colors.high, colors.accent]
                .into_iter()
                .enumerate()
            {
                swatches = swatches.child(
                    div()
                        .size(px(16.))
                        .rounded_full()
                        .border_1()
                        .border_color(p.outline)
                        .bg(color)
                        .when(i > 0, |d| d.ml(px(-5.))),
                );
            }
            let mut label = div().flex_1().min_w_0().child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_ellipsis()
                    .child(name),
            );
            if let Some(author) = author {
                label = label.child(
                    div()
                        .text_size(px(10.))
                        .text_color(if active {
                            p.on_accent_container
                        } else {
                            p.outline
                        })
                        .child(author),
                );
            }
            let mut row = div().flex().items_center().gap(px(6.)).child(
                self.control(
                    SharedString::from(id.clone()),
                    UiAction::SelectTheme(id.clone()),
                    cx,
                )
                .flex_1()
                .min_w_0()
                .justify_start()
                .px(px(10.))
                .py(px(8.))
                .gap(px(10.))
                .rounded(px(12.))
                .border(px(if active { 2. } else { 1. }))
                .border_color(if active { p.accent } else { p.outline_variant })
                .text_color(if active {
                    p.on_accent_container
                } else {
                    p.text
                })
                .when(active, |d| d.bg(p.secondary_container))
                .child(swatches)
                .child(label)
                .child(self.record_bounds(&format!("theme-{id}")))
                .when(active, |d| {
                    d.child(div().text_size(px(13.)).text_color(p.accent).child("✓"))
                }),
            );
            if id.starts_with("custom-") {
                row = row.child(
                    self.icon_control(
                        SharedString::from(format!("theme-remove-{id}")),
                        IconName::X,
                        UiAction::RemoveTheme(id),
                        cx,
                    )
                    .size(px(22.))
                    .p(px(4.)),
                );
            }
            themes = themes.child(row);
        }
        let mut accents = div().flex().flex_wrap().gap(px(8.)).items_center();
        for (key, value) in [
            ("settings.accentName.theme", None),
            ("settings.accentName.green", Some(0x3a9d4a)),
            ("settings.accentName.teal", Some(0x00897b)),
            ("settings.accentName.purple", Some(0x7e57c2)),
            ("settings.accentName.pink", Some(0xd81b60)),
            ("settings.accentName.orange", Some(0xf57c00)),
            ("settings.accentName.red", Some(0xe53935)),
            ("settings.accentName.yellow", Some(0xfbc02d)),
        ] {
            let chosen = self.preferences.accent_custom == value;
            let mut preferences = self.preferences.clone();
            preferences.accent_custom = value;
            let color = Palette::new(&preferences).accent;
            accents = accents.child(
                self.control(
                    SharedString::from(format!("accent-{}", value.unwrap_or(0))),
                    value
                        .map(UiAction::Accent)
                        .unwrap_or_else(|| UiAction::LayoutOption("accent-default", String::new())),
                    cx,
                )
                .size(px(28.))
                .rounded_full()
                .border(px(if chosen { 2. } else { 1. }))
                .border_color(if chosen { p.text } else { p.outline_variant })
                .bg(color)
                .text_color(p.on_accent)
                .text_size(px(12.))
                .font_weight(FontWeight::BOLD)
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(t(key)).build(window, cx)
                })
                .when(chosen, |d| d.child("✓")),
            );
            if value.is_none() {
                accents = accents.child(div().w(px(1.)).h(px(20.)).bg(p.outline_variant));
            }
        }
        let picker_focus = self.accent_picker.read(cx).focus_handle(cx);
        accents = accents.child(
            div()
                .relative()
                .size(px(28.))
                .capture_any_mouse_down(move |event, window, _| {
                    if event.button == MouseButton::Left {
                        picker_focus.focus(window);
                    }
                })
                .child(self.record_bounds("accent-custom"))
                .child(
                    canvas(
                        |_, _, _| {},
                        |area, _, window, _| {
                            let center = area.center();
                            for i in 0..60 {
                                let mut path = gpui::PathBuilder::fill();
                                path.move_to(center);
                                for j in 0..=2 {
                                    let angle =
                                        std::f32::consts::TAU * (i as f32 + j as f32 / 2.) / 60.;
                                    path.line_to(
                                        center
                                            + point(px(angle.cos() * 14.), px(angle.sin() * 14.)),
                                    );
                                }
                                path.close();
                                if let Ok(path) = path.build() {
                                    window.paint_path(
                                        path,
                                        Hsla {
                                            h: i as f32 / 60.,
                                            s: 0.7,
                                            l: 0.6,
                                            a: 1.,
                                        },
                                    );
                                }
                            }
                        },
                    )
                    .absolute()
                    .inset_0()
                    .size_full(),
                )
                .child(
                    ColorPicker::new(&self.accent_picker)
                        .icon(Icon::new(IconName::Plus).text_color(gpui::transparent_black()))
                        .xsmall()
                        .w(px(28.))
                        .h(px(28.)),
                ),
        );
        let appearance = self
            .settings_card()
            .child(
                div()
                    .text_size(px(14.))
                    .mb(px(10.))
                    .child(t("settings.appearance")),
            )
            .child(themes)
            .child(
                div()
                    .text_size(px(13.))
                    .mt(px(14.))
                    .mb(px(8.))
                    .child(t("settings.accent")),
            )
            .child(accents)
            .child(
                div()
                    .text_size(px(10.))
                    .line_height(relative(1.45))
                    .text_color(p.outline)
                    .mt(px(6.))
                    .child(t("settings.accentHint")),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .mt(px(12.))
                    .child(
                        self.settings_small_button(
                            "theme-import",
                            t("settings.themeImport"),
                            UiAction::ThemeFile(false),
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(
                        self.settings_small_button(
                            "theme-export",
                            t("settings.themeExport"),
                            UiAction::CopyTheme,
                            cx,
                        )
                        .flex_1(),
                    ),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .line_height(relative(1.45))
                    .text_color(p.outline)
                    .mt(px(8.))
                    .child(t("settings.themeHint")),
            );
        let mut backgrounds = self
            .settings_card()
            .child(self.record_bounds("settings-background-card"))
            .child(
                div()
                    .text_size(px(14.))
                    .mb(px(12.))
                    .child(t("layout.backgrounds")),
            );
        for (i, (scope, label)) in [
            ("chat", "layout.chat"),
            ("channels", "layout.channels"),
            ("members", "members.title"),
            ("soundboard", "soundboard.title"),
            ("memeboard", "memeboard.title"),
            ("transcription", "transcript.title"),
            ("pins", "chat.pinnedList"),
        ]
        .into_iter()
        .enumerate()
        {
            let cfg = self.preferences.layout.backgrounds.get(scope);
            let mut header = div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .when(cfg.is_some(), |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(t(label)),
                )
                .child(
                    self.icon_control(
                        SharedString::from(format!("bg-pick-{scope}")),
                        IconName::Image,
                        UiAction::BackgroundPick(scope.into()),
                        cx,
                    )
                    .size(px(26.))
                    .p(px(5.)),
                );
            if cfg.is_some() {
                header = header.child(
                    self.icon_control(
                        SharedString::from(format!("bg-remove-{scope}")),
                        IconName::X,
                        UiAction::BackgroundOption(scope.into(), "clear", String::new()),
                        cx,
                    )
                    .size(px(26.))
                    .p(px(5.)),
                );
            }
            let mut controls = div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .py(px(5.))
                .when(cfg.is_some(), |d| {
                    d.my(px(4.))
                        .mb(px(8.))
                        .p(px(10.))
                        .border_1()
                        .border_color(p.border)
                        .rounded(px(12.))
                        .bg(p.high)
                })
                .child(header);
            if let Some(cfg) = cfg {
                let mode = if cfg.mode == "blur" { "veil" } else { "blur" };
                controls = controls.child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(8.))
                        .pt(px(6.))
                        .child(
                            self.control(
                                SharedString::from(format!("bg-mode-{scope}")),
                                UiAction::BackgroundOption(scope.into(), "mode", mode.into()),
                                cx,
                            )
                            .px(px(8.))
                            .relative()
                            .child(self.record_bounds(&format!("bg-mode-{scope}")))
                            .py(px(5.))
                            .rounded(px(8.))
                            .bg(p.high)
                            .text_size(px(11.))
                            .child(t(if cfg.mode == "blur" {
                                "layout.bgModeBlur"
                            } else {
                                "layout.bgModeVeil"
                            })),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .text_size(px(10.))
                                        .text_color(p.muted)
                                        .child(t("layout.bgOpacity"))
                                        .child(format!("{}%", (cfg.opacity * 100.).round())),
                                )
                                .child(Slider::new(&self.background_sliders[i])),
                        ),
                );
                let mut grid = div()
                    .relative()
                    .flex()
                    .flex_wrap()
                    .w(px(60.))
                    .h(px(60.))
                    .flex_shrink_0()
                    .gap(px(3.))
                    .child(self.record_bounds(&format!("settings-background-grid-{scope}")));
                for (anchor, label) in [
                    ("tl", "↖"),
                    ("tc", "↑"),
                    ("tr", "↗"),
                    ("ml", "←"),
                    ("mc", "•"),
                    ("mr", "→"),
                    ("bl", "↙"),
                    ("bc", "↓"),
                    ("br", "↘"),
                ] {
                    grid = grid.child(
                        self.control(
                            SharedString::from(format!("bg-{scope}-{anchor}")),
                            UiAction::BackgroundOption(scope.into(), "anchor", anchor.into()),
                            cx,
                        )
                        .size(px(18.))
                        .relative()
                        .child(self.record_bounds(&format!("bg-{scope}-{anchor}")))
                        .flex_shrink_0()
                        .rounded(px(4.))
                        .text_size(px(11.))
                        .when(cfg.anchor == anchor, |d| {
                            d.bg(p.secondary_container).text_color(p.accent)
                        })
                        .child(label),
                    );
                }
                controls = controls.child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(12.))
                        .pt(px(6.))
                        .child(self.caption(t("layout.bgPosition")))
                        .child(grid),
                );
            }
            backgrounds = backgrounds.child(
                controls
                    .relative()
                    .child(self.record_bounds(&format!("settings-background-row-{scope}"))),
            );
        }
        let profile = self
            .settings_card()
            .child(
                div()
                    .text_size(px(14.))
                    .mb(px(6.))
                    .child(t("profile.title")),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(relative(1.45))
                    .text_color(p.outline)
                    .child(t("profile.hint")),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .mt(px(12.))
                    .child(
                        self.settings_small_button(
                            "export-preferences",
                            t("profile.exportButton"),
                            UiAction::ExportPreferences,
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(
                        self.settings_small_button(
                            "import-preferences",
                            t("profile.importButton"),
                            UiAction::ImportPreferences,
                            cx,
                        )
                        .flex_1(),
                    ),
            );
        let mut locale = self
            .settings_card()
            .child(
                div()
                    .text_size(px(14.))
                    .mb(px(6.))
                    .child(t("settings.language")),
            )
            .child(
                div()
                    .relative()
                    .child(
                        self.settings_select(
                            "language",
                            t(match self.preferences.language.as_str() {
                                "fr" => "settings.languageFr",
                                "en" => "settings.languageEn",
                                _ => "settings.languageSystem",
                            })
                            .into(),
                            vec![
                                (t("settings.languageSystem").into(), UiAction::Language("")),
                                (t("settings.languageFr").into(), UiAction::Language("fr")),
                                (t("settings.languageEn").into(), UiAction::Language("en")),
                            ],
                            cx,
                        ),
                    )
                    .child(self.record_bounds("language-selector")),
            );
        let mut channels = vec![(
            t("settings.noDefault").into(),
            UiAction::SettingValue("default-channel", String::new()),
        )];
        let mut selected = t("settings.noDefault").to_owned();
        for room in self
            .rooms
            .iter()
            .filter(|r| !r.is_dm && !r.is_space && !r.is_soundboard && r.membership == "join")
        {
            if room.id == self.preferences.default_channel {
                selected = room.name.clone();
            }
            channels.push((
                format!("{} {}", if room.has_voice { "🔊" } else { "💬" }, room.name),
                UiAction::SettingValue("default-channel", room.id.clone()),
            ));
        }
        locale = locale
            .child(
                div()
                    .text_size(px(14.))
                    .mt(px(14.))
                    .mb(px(6.))
                    .child(t("settings.defaultChannel")),
            )
            .child(self.settings_select("default-channel", selected, channels, cx));
        if self
            .rooms
            .iter()
            .any(|r| r.id == self.preferences.default_channel && r.has_voice)
        {
            locale = locale.child(div().mt(px(14.)).child(self.settings_switch(
                "auto-join-voice",
                t("settings.autoJoinVoice"),
                Some("settings.autoJoinVoiceDesc"),
                self.preferences.auto_join_voice,
                cx,
            )));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(appearance)
            .child(backgrounds)
            .child(profile)
            .child(locale)
    }
}
