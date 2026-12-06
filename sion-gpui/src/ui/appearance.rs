use super::*;
use gpui_component::color_picker::ColorPicker;

/// Morceaux de l'ancien onglet Général, répartis entre trois rubriques.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AppearancePart {
    Look,
    Locale,
    Backup,
}

impl SionApp {
    /// Une rubrique de la fenêtre Paramètres : `Look` (thème, accent, texte,
    /// fonds), `Locale` (langue et démarrage) ou `Backup` (export du profil).
    pub(super) fn appearance_controls(&mut self, part: AppearancePart, cx: &mut Context<Self>) -> Div {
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
                self.bare_control(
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
                .hover(|style| style.border_color(p.text))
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
        // La roue est peinte PAR-DESSUS le sélecteur : le bouton fantôme de
        // celui-ci (plus petit, calé en haut à gauche) montrait au survol un
        // carré sombre au milieu des couleurs. La roue n'a pas de zone de
        // clic : survol et clic atteignent le sélecteur, qui couvre les 28 px.
        accents = accents.child(
            div()
                .id("accent-custom-wheel")
                .group("accent-custom-wheel")
                .relative()
                .size(px(28.))
                .capture_any_mouse_down(move |event, window, cx| {
                    if event.button == MouseButton::Left {
                        picker_focus.focus(window, cx);
                    }
                })
                .child(self.record_bounds("accent-custom"))
                .child(
                    // GPUI Kit 0.12 n'ouvre la palette que sur le bouton
                    // interne, taillé sur son icône : l'icône (transparente)
                    // prend les 28 px de la roue pour que tout clic l'ouvre.
                    ColorPicker::new(&self.accent_picker)
                        .icon(
                            Icon::new(IconName::Plus)
                                .size(px(28.))
                                .text_color(gpui::transparent_black()),
                        )
                        .xsmall()
                        .w(px(28.))
                        .h(px(28.)),
                )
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
                    div()
                        .absolute()
                        .inset_0()
                        .rounded_full()
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .group_hover("accent-custom-wheel", |style| style.border_color(p.text)),
                ),
        );
        let appearance = self
            .settings_card_keyed("settings-appearance-card")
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
                // Sans largeur, une colonne se réduit à son enfant le plus
                // large : la carte « Conversation » sortait plus étroite que
                // les autres et rognait le curseur d'opacité.
                .w_full()
                .min_w_0()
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
            .settings_card_keyed("settings-profile-card")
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
            .settings_card_keyed("settings-locale-card")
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
            )
            .child(
                div()
                    .text_size(px(14.))
                    .mt(px(14.))
                    .mb(px(6.))
                    .child(t("settings.defaultChannel")),
            )
            .child(self.default_channel_field(cx));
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
        // Taille du texte : elle n'existait que sur l'ancienne page
        // « Disposition » ; Tauri n'expose pas ce réglage, l'onglet Général est
        // le plus proche (il porte déjà thème, fonds et profil).
        let text = self
            .settings_card_keyed("settings-text-card")
            .gap(px(12.))
            .child(self.heading(t("gpui.textCard")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(self.caption(t_args(
                        "gpui.fontSize",
                        &[("size", (self.preferences.font_size as u32).to_string())],
                    )))
                    .child(self.instrumented(
                        "font-minus",
                        self.button("font-minus", "−", UiAction::Font(-1.), cx),
                    ))
                    .child(self.instrumented(
                        "font-plus",
                        self.button("font-plus", "+", UiAction::Font(1.), cx),
                    )),
            );
        let body = div().flex().flex_col().gap(px(16.));
        match part {
            // Taille du texte : sous Apparence, sa place logique (le réglage
            // n'existe pas chez Tauri).
            AppearancePart::Look => body.child(appearance).child(text).child(backgrounds),
            // Ordre Tauri (`SettingsPanel.tsx:580-611`) : Langue, puis Canal
            // au démarrage, puis « Rejoindre en vocal » (vocal seul).
            AppearancePart::Locale => body.child(locale),
            AppearancePart::Backup => body.child(profile),
        }
    }

    /// Salons proposés comme canal au démarrage : les salons rejoints, hors
    /// MP, espaces et soundboards, sans le salon d'administration.
    pub(super) fn default_channel_candidates(&self) -> Vec<Salon> {
        let admin = self.admin_room().map(str::to_owned);
        self.rooms
            .iter()
            .filter(|room| {
                !super::salon_masque(room)
                    && !room.is_dm
                    && !room.is_space
                    && !room.is_soundboard
                    && room.membership == "join"
            })
            .filter(|room| admin.as_deref() != Some(room.id.as_str()))
            .cloned()
            .collect()
    }

    /// Tuile d'un salon dans la liste du canal par défaut : logo quand il en a
    /// un, pastille colorée à l'initiale pour un vocal, `#` pour un textuel
    /// sans logo, et badge haut-parleur sur les vocaux — le rendu de la liste
    /// des salons (`channel_icon`), à la taille du panneau de 280 px.
    fn default_channel_tile(&mut self, room: &Salon, size: f32, key: &str) -> AnyElement {
        let p = self.palette;
        let icon = if let Some(url) = room.icon.clone() {
            self.bare_tile(Some(&url), &room.name, size, false)
        } else if room.has_voice {
            div()
                .size(px(size))
                .rounded(px(6.))
                .bg(super::components::initial_color(&room.id))
                .text_color(gpui::white())
                .text_size(px(11.))
                .font_weight(FontWeight::BOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(super::components::room_initial(&room.name))
                .into_any_element()
        } else {
            div()
                .size(px(size))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Icon::new(IconName::Hash)
                        .size(px(size * 0.75))
                        .text_color(p.outline),
                )
                .into_any_element()
        };
        let mut tile = div()
            .relative()
            .flex_shrink_0()
            .size(px(size))
            .child(icon)
            .child(self.record_bounds(&format!("{key}-icon")));
        if room.has_voice {
            let badge = (size * 0.62).max(11.);
            tile = tile.child(
                div()
                    .absolute()
                    .bottom(px(-3.))
                    .right(px(-3.))
                    .size(px(badge))
                    .rounded_full()
                    .bg(p.surface)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(IconName::Volume2)
                            .size(px(badge - 4.))
                            .text_color(p.outline),
                    )
                    .child(self.record_bounds(&format!("{key}-badge"))),
            );
        }
        tile.into_any_element()
    }

    /// Champ « Canal au démarrage » : la valeur sélectionnée garde son logo,
    /// et un clic ouvre la liste (rendue à la racine, jamais rognée par la
    /// colonne de 280 px).
    pub(super) fn default_channel_field(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let selected = self
            .default_channel_candidates()
            .into_iter()
            .find(|room| room.id == self.preferences.default_channel);
        let label = selected
            .as_ref()
            .map(|room| room.name.clone())
            .unwrap_or_else(|| t("settings.noDefault").to_owned());
        let mut field = self
            .control(
                "settings-default-channel",
                UiAction::DefaultChannelPicker,
                cx,
            )
            .relative()
            .w_full()
            .h(px(36.))
            .px(px(10.))
            .gap(px(8.))
            .justify_start()
            .rounded(px(12.))
            .border_2()
            .border_color(if self.default_channel_open {
                p.accent
            } else {
                p.outline_variant
            })
            .bg(p.high)
            .text_size(px(12.))
            .text_color(p.text);
        if let Some(room) = &selected {
            let tile = self.default_channel_tile(room, 18., "settings-default-channel");
            field = field.child(tile);
        }
        field
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(label)
                    .child(self.record_bounds("settings-default-channel-label")),
            )
            .child(div().text_size(px(11.)).text_color(p.muted).child("⌄"))
            .child(self.record_bounds("settings-default-channel"))
            .into_any_element()
    }

    fn default_channel_menu_row(
        &self,
        id: SharedString,
        title: String,
        tile: AnyElement,
        selected: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        self.control(id.clone(), action, cx)
            .relative()
            .w_full()
            .h(px(34.))
            .px(px(8.))
            .gap(px(8.))
            .justify_start()
            .rounded(px(8.))
            .text_size(px(12.))
            .text_color(p.text)
            .when(selected, |row| row.bg(p.secondary_container))
            .child(tile)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(title),
            )
            .when(selected, |row| {
                row.child(div().text_size(px(12.)).text_color(p.accent).child("✓"))
            })
            .child(self.record_bounds(id.as_ref()))
            .into_any_element()
    }

    /// Liste personnalisée du canal au démarrage : logo par salon, regroupée
    /// par espace quand tous les salons en ont un, recherche au-delà de quinze
    /// salons, hauteur bornée avec barre de défilement, entièrement dans la
    /// fenêtre. Peinte à la racine (comme le menu des membres) pour ne pas
    /// être rognée par la colonne de 280 px.
    pub(super) fn render_default_channel_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.default_channel_open
            || !self.overlay.as_ref().is_some_and(|overlay| {
                matches!(&overlay.kind, OverlayKind::Page(Page::Appearance))
            })
        {
            return div().into_any_element();
        }
        let Some(anchor) = self
            .module_bounds
            .borrow()
            .get("settings-default-channel")
            .copied()
        else {
            return div().into_any_element();
        };
        let p = self.palette;
        let candidates = self.default_channel_candidates();
        let searching = candidates.len() > 15;
        let query = self
            .default_channel_search
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let filtered: Vec<Salon> = candidates
            .iter()
            .filter(|room| query.is_empty() || room.name.to_lowercase().contains(&query))
            .cloned()
            .collect();
        // Regroupement par espace seulement quand chaque salon appartient à un
        // espace connu ; sinon l'ordre de la liste des salons reste la règle.
        let spaces: Vec<(String, Vec<String>)> = self
            .rooms
            .iter()
            .filter(|room| room.is_space)
            .map(|room| (room.name.clone(), room.space_children.clone()))
            .collect();
        let grouped = !spaces.is_empty()
            && filtered
                .iter()
                .all(|room| spaces.iter().any(|(_, children)| children.contains(&room.id)));
        let mut entries: Vec<(Option<String>, Salon)> = Vec::new();
        if grouped {
            for (name, children) in &spaces {
                for room in filtered.iter().filter(|room| children.contains(&room.id)) {
                    entries.push((Some(name.clone()), room.clone()));
                }
            }
            for room in filtered
                .iter()
                .filter(|room| !spaces.iter().any(|(_, children)| children.contains(&room.id)))
            {
                entries.push((None, room.clone()));
            }
        } else {
            entries.extend(filtered.into_iter().map(|room| (None, room)));
        }
        let row_height = 34.;
        let mut content_height = 8. + row_height;
        if searching {
            content_height += 42.;
        }
        let mut previous: Option<String> = None;
        for (space, _) in &entries {
            match space {
                Some(name) => {
                    if previous.as_deref() != Some(name.as_str()) {
                        content_height += 19.;
                    }
                    previous = Some(name.clone());
                }
                None => previous = None,
            }
        }
        content_height += row_height * entries.len() as f32;
        let viewport = window.viewport_size();
        let vw = f32::from(viewport.width);
        let vh = f32::from(viewport.height);
        let width = f32::from(anchor.size.width)
            .max(248.)
            .min(320.)
            .min(vw - 16.);
        let height = content_height.min(320.).min(vh - 16.);
        let left = f32::from(anchor.origin.x).clamp(8., (vw - width - 8.).max(8.));
        let below = f32::from(anchor.origin.y) + f32::from(anchor.size.height) + 4.;
        let top = if below + height <= vh - 8. {
            below
        } else {
            (f32::from(anchor.origin.y) - height - 4.).max(8.)
        }
        .clamp(8., (vh - height - 8.).max(8.));
        let mut content = div().flex().flex_col().p(px(4.));
        if searching {
            content = content.child(
                div()
                    .px(px(4.))
                    .pt(px(2.))
                    .pb(px(4.))
                    .child(
                        div()
                            .relative()
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(10.))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.high)
                            .child(
                                Input::new(&self.default_channel_search)
                                    .appearance(false)
                                    .bordered(false)
                                    .text_size(px(12.)),
                            )
                            .child(self.record_bounds("default-channel-search")),
                    )
                    .child(self.record_bounds("default-channel-search-row")),
            );
        }
        let none_selected = self.preferences.default_channel.is_empty();
        let none_tile = div()
            .size(px(18.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(IconName::X).size(px(12.)).text_color(p.muted))
            .into_any_element();
        content = content.child(self.default_channel_menu_row(
            "default-channel-option-none".into(),
            t("settings.noDefault").to_owned(),
            none_tile,
            none_selected,
            UiAction::SettingValue("default-channel", String::new()),
            cx,
        ));
        previous = None;
        for (space, room) in entries {
            if let Some(name) = &space {
                if previous.as_deref() != Some(name.as_str()) {
                    content = content.child(
                        div()
                            .px(px(10.))
                            .pt(px(7.))
                            .pb(px(2.))
                            .text_size(px(9.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.outline)
                            .child(name.to_uppercase()),
                    );
                }
                previous = Some(name.clone());
            } else {
                previous = None;
            }
            let key = format!("default-channel-option-{}", room.id);
            let tile = self.default_channel_tile(&room, 20., &key);
            let selected = self.preferences.default_channel == room.id;
            content = content.child(self.default_channel_menu_row(
                key.into(),
                room.name.clone(),
                tile,
                selected,
                UiAction::SettingValue("default-channel", room.id.clone()),
                cx,
            ));
        }
        let scroll_area = div()
            .id("default-channel-menu")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .max_h(px(height))
            .overflow_y_scroll()
            .rounded(px(12.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.default_channel_open = false;
                cx.notify();
            }))
            .child(self.record_bounds("default-channel-menu"))
            .child(content);
        self.with_scrollbar(
            "default-channel-menu",
            ScrollbarAxis::Vertical,
            scroll_area,
        )
        .into_any_element()
    }
}
