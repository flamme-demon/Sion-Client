use super::*;
use super::settings_kit::{KitButton, Segment};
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
        let body = div().flex().flex_col().gap(px(16.));
        match part {
            AppearancePart::Look => body
                .child(self.kit_section(Some(t("gpui.settingsWindow.captions.theme"))).child(self.theme_cards(cx)))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(16.))
                        .w_full()
                        .child(
                            self.kit_section(Some(t("settings.accent")))
                                .flex_1()
                                .child(self.accent_swatches(cx))
                                .child(self.kit_note(t("settings.accentHint"))),
                        )
                        .child(
                            self.kit_section(Some(t("gpui.textCard")))
                                .flex_1()
                                .child(self.text_size_group(cx)),
                        ),
                )
                .child(self.background_section(cx))
                .child(
                    self.kit_section(Some(t("gpui.settingsWindow.captions.customThemes")))
                        .child(self.kit_group(
                            "settings-appearance-card",
                            vec![
                                self.kit_action_row(
                                    "theme-import",
                                    IconName::Download,
                                    t("settings.themeImport"),
                                    None,
                                    UiAction::ThemeFile(false),
                                    cx,
                                )
                                .into_any_element(),
                                self.kit_action_row(
                                    "theme-export",
                                    IconName::Copy,
                                    t("settings.themeExport"),
                                    None,
                                    UiAction::CopyTheme,
                                    cx,
                                )
                                .into_any_element(),
                            ],
                        ))
                        .child(self.kit_note(t("settings.themeHint"))),
                ),
            AppearancePart::Locale => body.child(self.locale_section(cx)),
            AppearancePart::Backup => body.child(
                self.kit_section(Some(t("gpui.settingsWindow.captions.backup")))
                    .child(self.kit_group(
                        "settings-profile-card",
                        vec![
                            self.kit_row(
                                IconName::Upload,
                                t("gpui.settingsWindow.exportSettings"),
                                None,
                                Some(
                                    self.kit_button(
                                        "export-preferences",
                                        t("gpui.settingsWindow.export"),
                                        UiAction::ExportPreferences,
                                        KitButton::Ghost,
                                        true,
                                        cx,
                                    )
                                    .into_any_element(),
                                ),
                            )
                            .into_any_element(),
                            self.kit_row(
                                IconName::Download,
                                t("gpui.settingsWindow.importSettings"),
                                None,
                                Some(
                                    self.kit_button(
                                        "import-preferences",
                                        t("gpui.settingsWindow.import"),
                                        UiAction::ImportPreferences,
                                        KitButton::Ghost,
                                        true,
                                        cx,
                                    )
                                    .into_any_element(),
                                ),
                            )
                            .into_any_element(),
                        ],
                    ))
                    .child(self.kit_note(t("profile.hint"))),
            ),
        }
    }

    /// Vignettes des thèmes : un aperçu (fond, colonne, bulle, accent) et le
    /// nom, trois par rangée. Un thème importé garde sa croix de retrait.
    fn theme_cards(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut choices: Vec<(String, String)> = [
            ("sion-dark", "Dark"),
            ("sion-light", "Light"),
            ("sion-amoled", "AMOLED"),
        ]
        .into_iter()
        .map(|(id, name)| (id.into(), name.into()))
        .collect();
        choices.extend(
            self.preferences
                .custom_themes
                .iter()
                .map(|th| (th.id.clone(), th.name.clone())),
        );
        let mut grid = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(8.))
            .w_full()
            .child(self.record_bounds("settings-theme-grid"));
        for chunk in choices.chunks(3) {
            let mut row = div().flex().gap(px(8.)).w_full();
            for (id, name) in chunk {
                let active = self.preferences.theme_id == *id;
                let mut preference = self.preferences.clone();
                preference.theme_id = id.clone();
                if let Some(th) = self.preferences.custom_themes.iter().find(|th| th.id == *id) {
                    preference.theme_tokens = th.tokens.clone();
                    preference.dark = th.mode == "dark";
                } else {
                    preference.theme_tokens.clear();
                    preference.dark = id != "sion-light";
                }
                let colors = Palette::new(&preference);
                let preview = div()
                    .w_full()
                    .h(px(66.))
                    .flex()
                    .gap(px(4.))
                    .p(px(6.))
                    // Coins de la carte (12 px moins sa bordure de 2 px) :
                    // GPUI ne découpe les enfants qu'en rectangle.
                    .rounded_t(px(10.))
                    .bg(colors.background)
                    .child(div().w(px(22.)).h_full().rounded(px(3.)).bg(colors.card))
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .flex()
                            .flex_col()
                            .justify_end()
                            .gap(px(3.))
                            .child(div().h(px(6.)).w(relative(0.7)).rounded(px(3.)).bg(colors.highest))
                            .child(
                                div()
                                    .h(px(6.))
                                    .w(relative(0.5))
                                    .ml(relative(0.5))
                                    .rounded(px(3.))
                                    .bg(colors.accent),
                            ),
                    );
                let card = self
                    .bare_control(SharedString::from(id.clone()), UiAction::SelectTheme(id.clone()), cx)
                    .relative()
                    .w_full()
                    .flex_col()
                    .items_start()
                    .justify_start()
                    .rounded(px(12.))
                    .border_2()
                    .border_color(if active { p.accent } else { gpui::transparent_black() })
                    .bg(p.high)
                    .overflow_hidden()
                    .hover(move |style| style.border_color(if active { p.accent } else { p.outline_variant }))
                    .child(preview)
                    .child(
                        div()
                            .w_full()
                            .h(px(26.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(name.clone()))
                            .when(active, |d| {
                                d.child(Icon::new(IconName::Check).size(px(12.)).text_color(p.accent))
                            }),
                    )
                    .child(self.record_bounds(&format!("theme-{id}")));
                let mut cell = div().relative().flex_1().min_w_0().child(card);
                if id.starts_with("custom-") {
                    cell = cell.child(
                        self.bare_control(
                            SharedString::from(format!("theme-remove-{id}")),
                            UiAction::RemoveTheme(id.clone()),
                            cx,
                        )
                        .absolute()
                        .top(px(6.))
                        .right(px(6.))
                        .size(px(22.))
                        .rounded_full()
                        .bg(p.card)
                        .occlude()
                        .hover(move |style| style.bg(p.highest))
                        .child(Icon::new(IconName::X).size(px(12.)).text_color(p.muted)),
                    );
                }
                row = row.child(cell);
            }
            for _ in chunk.len()..3 {
                row = row.child(div().flex_1().min_w_0());
            }
            grid = grid.child(row);
        }
        grid
    }

    /// Pastilles d'accent (anneau autour de la couleur choisie) puis la roue
    /// des couleurs personnalisées.
    fn accent_swatches(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut accents = div()
            .relative()
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .items_center()
            .py(px(4.))
            .child(self.record_bounds("settings-accent-row"));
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
            let id = format!("accent-{}", value.unwrap_or(0));
            accents = accents.child(
                self.bare_control(
                    SharedString::from(id.clone()),
                    value
                        .map(UiAction::Accent)
                        .unwrap_or_else(|| UiAction::LayoutOption("accent-default", String::new())),
                    cx,
                )
                .relative()
                .size(px(26.))
                .p(px(2.))
                .rounded_full()
                .border_2()
                .border_color(if chosen { color } else { gpui::transparent_black() })
                .hover(move |style| style.border_color(if chosen { color } else { p.outline }))
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(t(key)).build(window, cx)
                })
                .child(div().size_full().rounded_full().bg(color))
                .child(self.record_bounds(&id)),
            );
        }
        let picker_focus = self.accent_picker.read(cx).focus_handle(cx);
        // La roue est peinte PAR-DESSUS le sélecteur : le bouton fantôme de
        // celui-ci (plus petit, calé en haut à gauche) montrait au survol un
        // carré sombre au milieu des couleurs. La roue n'a pas de zone de
        // clic : survol et clic atteignent le sélecteur, qui couvre les 26 px.
        accents.child(
            div()
                .id("accent-custom-wheel")
                .group("accent-custom-wheel")
                .relative()
                .size(px(26.))
                .capture_any_mouse_down(move |event, window, cx| {
                    if event.button == MouseButton::Left {
                        picker_focus.focus(window, cx);
                    }
                })
                .child(self.record_bounds("accent-custom"))
                .child(
                    // GPUI Kit 0.12 n'ouvre la palette que sur le bouton
                    // interne, taillé sur son icône : l'icône (transparente)
                    // prend les 26 px de la roue pour que tout clic l'ouvre.
                    ColorPicker::new(&self.accent_picker)
                        .icon(
                            Icon::new(IconName::Plus)
                                .size(px(26.))
                                .text_color(gpui::transparent_black()),
                        )
                        .xsmall()
                        .w(px(26.))
                        .h(px(26.)),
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
                                        center + point(px(angle.cos() * 9.), px(angle.sin() * 9.)),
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
                        .border_2()
                        .border_color(gpui::transparent_black())
                        .group_hover("accent-custom-wheel", |style| style.border_color(p.outline)),
                ),
        )
    }

    /// Taille du texte et une bulle d'exemple à cette taille.
    fn text_size_group(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let size = self.preferences.font_size as u32;
        let mut group = self.kit_group(
            "settings-text-card",
            vec![self
                .kit_row(
                    IconName::Type,
                    t("gpui.settingsWindow.size"),
                    None,
                    Some(
                        self.kit_stepper(
                            ("font-minus", UiAction::Font(-1.)),
                            format!("{size} px"),
                            ("font-plus", UiAction::Font(1.)),
                            cx,
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element()],
        );
        group = group.child(
            div().pl(px(40.)).pr(px(12.)).pt(px(4.)).pb(px(12.)).flex().child(
                div()
                    .max_w_full()
                    .px(px(11.))
                    .py(px(7.))
                    .rounded(px(12.))
                    .rounded_bl(px(4.))
                    .bg(p.highest)
                    .text_size(px(self.preferences.font_size))
                    .line_height(relative(1.35))
                    .text_color(p.text)
                    .child(t("gpui.settingsWindow.sample")),
            ),
        );
        group
    }

    /// Fonds des panneaux : une vignette par panneau, puis le détail de
    /// celui qui est sélectionné (image, effet, opacité, position).
    fn background_section(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        const SCOPES: [(&str, &str); 7] = [
            ("chat", "layout.chat"),
            ("channels", "layout.channels"),
            ("members", "members.title"),
            ("soundboard", "soundboard.title"),
            ("memeboard", "memeboard.title"),
            ("transcription", "transcript.title"),
            ("pins", "chat.pinnedList"),
        ];
        let current = self.settings_background_scope;
        let mut grid = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(8.))
            .w_full()
            .child(self.record_bounds("settings-background-tiles"));
        for chunk in SCOPES.chunks(4) {
            let mut row = div().flex().gap(px(8.)).w_full();
            for (scope, label) in chunk {
                let selected = *scope == current;
                let thumb = match self.background_thumbnail(scope) {
                    Some(thumb) => thumb,
                    None => div()
                        .w_full()
                        .h(px(30.))
                        .rounded(px(6.))
                        .border_1()
                        .border_dashed()
                        .border_color(p.outline_variant)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(Icon::new(IconName::Image).size(px(12.)).text_color(p.outline))
                        .into_any_element(),
                };
                row = row.child(
                    div().flex_1().min_w_0().flex().child(
                        self.bare_control(
                            SharedString::from(format!("bg-tile-{scope}")),
                            UiAction::BackgroundScope(scope),
                            cx,
                        )
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .flex_col()
                        .gap(px(4.))
                        .p(px(4.))
                        .rounded(px(9.))
                        .border_2()
                        .border_color(if selected { p.accent } else { gpui::transparent_black() })
                        .bg(p.high)
                        .hover(move |style| style.bg(p.highest))
                        .text_size(px(10.))
                        .text_color(p.muted)
                        .child(thumb)
                        .child(
                            div()
                                .w_full()
                                .text_center()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(t(label)),
                        )
                        .child(self.record_bounds(&format!("bg-tile-{scope}"))),
                    ),
                );
            }
            for _ in chunk.len()..4 {
                row = row.child(div().flex_1().min_w_0());
            }
            grid = grid.child(row);
        }
        let (index, (scope, label)) = SCOPES
            .iter()
            .copied()
            .enumerate()
            .find(|(_, (scope, _))| *scope == current)
            .unwrap_or((0, SCOPES[0]));
        let cfg = self.preferences.layout.backgrounds.get(scope).cloned();
        let mut buttons = div().flex().gap(px(6.)).flex_shrink_0().child(self.kit_button(
            format!("bg-pick-{scope}"),
            t(if cfg.is_some() {
                "gpui.settingsWindow.change"
            } else {
                "gpui.settingsWindow.choose"
            }),
            UiAction::BackgroundPick(scope.into()),
            KitButton::Ghost,
            true,
            cx,
        ));
        if cfg.is_some() {
            buttons = buttons.child(self.kit_button(
                format!("bg-remove-{scope}"),
                t("gpui.settingsWindow.remove"),
                UiAction::BackgroundOption(scope.into(), "clear", String::new()),
                KitButton::Ghost,
                true,
                cx,
            ));
        }
        let mut rows = vec![self
            .kit_row(
                IconName::Image,
                t(label),
                Some(
                    t(if cfg.is_some() {
                        "gpui.settingsWindow.customImage"
                    } else {
                        "gpui.settingsWindow.noImage"
                    })
                    .into(),
                ),
                Some(buttons.into_any_element()),
            )
            .child(self.record_bounds(&format!("settings-background-row-{scope}")))
            .into_any_element()];
        if let Some(cfg) = cfg {
            rows.push(
                self.kit_row(
                    IconName::Sliders,
                    t("gpui.settingsWindow.effect"),
                    None,
                    Some(
                        self.kit_segmented(
                            &format!("bg-mode-{scope}"),
                            vec![
                                Segment::new(
                                    format!("bg-mode-{scope}-veil"),
                                    t("layout.bgModeVeil"),
                                    UiAction::BackgroundOption(scope.into(), "mode", "veil".into()),
                                    cfg.mode != "blur",
                                ),
                                Segment::new(
                                    format!("bg-mode-{scope}-blur"),
                                    t("layout.bgModeBlur"),
                                    UiAction::BackgroundOption(scope.into(), "mode", "blur".into()),
                                    cfg.mode == "blur",
                                ),
                            ],
                            false,
                            cx,
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
            rows.push(
                self.kit_row(
                    IconName::Sliders,
                    t("layout.bgOpacity"),
                    None,
                    Some(
                        self.kit_slider(
                            &format!("bg-opacity-{scope}"),
                            &self.background_sliders[index],
                            format!("{} %", (cfg.opacity * 100.).round()),
                        )
                        .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
            let mut grid_cells = div()
                .relative()
                .flex()
                .flex_wrap()
                .w(px(48.))
                .gap(px(3.))
                .flex_shrink_0()
                .child(self.record_bounds(&format!("settings-background-grid-{scope}")));
            for anchor in ["tl", "tc", "tr", "ml", "mc", "mr", "bl", "bc", "br"] {
                let on = cfg.anchor == anchor;
                grid_cells = grid_cells.child(
                    self.bare_control(
                        SharedString::from(format!("bg-{scope}-{anchor}")),
                        UiAction::BackgroundOption(scope.into(), "anchor", anchor.into()),
                        cx,
                    )
                    .relative()
                    .size(px(14.))
                    .rounded(px(4.))
                    .bg(if on { p.accent } else { p.highest })
                    .hover(move |style| style.bg(if on { p.accent } else { p.outline_variant }))
                    .child(self.record_bounds(&format!("bg-{scope}-{anchor}"))),
                );
            }
            rows.push(
                self.kit_row(
                    IconName::Layout,
                    t("layout.bgPosition"),
                    None,
                    Some(grid_cells.into_any_element()),
                )
                .into_any_element(),
            );
        }
        self.kit_section(Some(t("layout.backgrounds")))
            .child(grid)
            .child(self.kit_group("settings-background-card", rows))
    }

    /// Vignette d'un fond déjà décodé (sinon une teinte d'accent) ; `None`
    /// quand le panneau n'a pas d'image.
    fn background_thumbnail(&self, scope: &str) -> Option<AnyElement> {
        let p = self.palette;
        let config = self.preferences.layout.backgrounds.get(scope)?;
        let key = crate::backgrounds::key(&config.path, config.mode == "blur");
        let Some(image) = self.background_frames.get(&key).cloned() else {
            return Some(
                div()
                    .w_full()
                    .h(px(30.))
                    .rounded(px(6.))
                    .bg(p.accent_container)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Image).size(px(12.)).text_color(p.on_accent_container))
                    .into_any_element(),
            );
        };
        Some(
            div()
                .w_full()
                .h(px(30.))
                .child(
                    canvas(
                        move |_, _, _| (),
                        move |bounds, _, window, _| {
                            let dimensions = image.size(0);
                            let width = u32::from(dimensions.width) as f32;
                            let height = u32::from(dimensions.height) as f32;
                            if width <= 0. || height <= 0. {
                                return;
                            }
                            let scale = (f32::from(bounds.size.width) / width)
                                .max(f32::from(bounds.size.height) / height);
                            let size = size(px(width * scale), px(height * scale));
                            let origin = point(
                                bounds.left() + (bounds.size.width - size.width) * 0.5,
                                bounds.top() + (bounds.size.height - size.height) * 0.5,
                            );
                            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                                let _ = window.paint_image(
                                    Bounds { origin, size },
                                    Bounds { origin, size },
                                    Corners::all(px(6.)),
                                    image.clone(),
                                    0,
                                    false,
                                );
                            });
                        },
                    )
                    .size_full(),
                )
                .into_any_element(),
        )
    }

    /// Langue, canal au démarrage et « Rejoindre en vocal », dans un groupe.
    fn locale_section(&mut self, cx: &mut Context<Self>) -> Div {
        let language = self.preferences.language.clone();
        let mut rows = vec![self
            .kit_row(
                IconName::Globe,
                t("settings.language"),
                None,
                Some(
                    self.kit_segmented(
                        "language-selector",
                        vec![
                            Segment::new(
                                "settings-language-system",
                                t("gpui.settingsWindow.languageSystem"),
                                UiAction::Language(""),
                                language != "fr" && language != "en",
                            ),
                            Segment::new(
                                "settings-language-fr",
                                t("settings.languageFr"),
                                UiAction::Language("fr"),
                                language == "fr",
                            ),
                            Segment::new(
                                "settings-language-en",
                                t("settings.languageEn"),
                                UiAction::Language("en"),
                                language == "en",
                            ),
                        ],
                        false,
                        cx,
                    )
                    .into_any_element(),
                ),
            )
            .into_any_element()];
        let field = self.default_channel_field(cx);
        rows.push(
            self.kit_row(
                IconName::Hash,
                t("settings.defaultChannel"),
                None,
                Some(div().w(px(220.)).flex_shrink_0().child(field).into_any_element()),
            )
            .into_any_element(),
        );
        if self
            .rooms
            .iter()
            .any(|r| r.id == self.preferences.default_channel && r.has_voice)
        {
            rows.push(
                self.kit_setting_row(
                    "auto-join-voice",
                    IconName::Headphone,
                    t("settings.autoJoinVoice"),
                    Some(t("settings.autoJoinVoiceDesc").into()),
                    self.preferences.auto_join_voice,
                    cx,
                )
                .into_any_element(),
            );
        }
        self.kit_section(None).child(self.kit_group("settings-locale-card", rows))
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
        // Même champ que les listes des lignes de réglage (`kit_select`).
        let mut field = self
            .bare_control(
                "settings-default-channel",
                UiAction::DefaultChannelPicker,
                cx,
            )
            .relative()
            .w_full()
            .h(px(30.))
            .px(px(10.))
            .gap(px(8.))
            .justify_start()
            .rounded(px(9.))
            .border_1()
            .border_color(if self.default_channel_open {
                p.accent
            } else {
                p.outline_variant
            })
            .hover(move |style| style.bg(p.highest))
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
            .child(Icon::new(IconName::ChevronDownThin).size(px(12.)).text_color(p.outline))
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
