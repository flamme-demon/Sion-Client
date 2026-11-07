use super::*;
use crate::layout::SidebarMode;
use gpui_component::color_picker::ColorPicker;

impl SionApp {
    pub(super) fn appearance_controls(&self, cx: &mut Context<Self>) -> Div {
        let card = || {
            div()
                .p_4()
                .rounded(px(16.))
                .bg(self.palette.card)
                .flex()
                .flex_col()
                .gap_3()
        };
        let mut themes = div().flex().flex_col().gap(px(6.));
        for (id, label, colors) in [
            ("sion-dark", "Sion Dark", [0x101114, 0x25292e, 0xa9c8ff]),
            ("sion-light", "Sion Light", [0xffffff, 0xe8edf4, 0x315d99]),
            ("sion-amoled", "Sion AMOLED", [0x000000, 0x191919, 0xa9c8ff]),
        ] {
            let selected = self.preferences.theme_id == id;
            let mut swatches = div().flex().items_center();
            for (i, color) in colors.iter().enumerate() {
                swatches = swatches.child(
                    div()
                        .size(px(15.))
                        .rounded_full()
                        .border_1()
                        .border_color(self.palette.outline)
                        .bg(rgb(*color))
                        .when(i > 0, |d| d.ml(px(-4.))),
                );
            }
            themes = themes.child(
                self.control(id, UiAction::LayoutOption("theme", id.into()), cx)
                    .w_full()
                    .justify_start()
                    .gap(px(10.))
                    .px(px(12.))
                    .h(px(38.))
                    .rounded(px(12.))
                    .border(px(if selected { 2. } else { 1. }))
                    .border_color(if selected {
                        self.palette.accent
                    } else {
                        self.palette.border
                    })
                    .when(selected, |d| d.bg(self.palette.secondary_container))
                    .text_size(px(12.))
                    .text_color(self.palette.text)
                    .child(swatches)
                    .child(div().flex_1().child(label))
                    .when(selected, |d| d.child("✓")),
            );
        }
        let mut accents = div().flex().flex_wrap().gap(px(8.)).items_center();
        for (name, value) in [
            ("Bleu", 0x83aaf1),
            ("Vert", 0x3a9d4a),
            ("Sarcelle", 0x00897b),
            ("Violet", 0x7e57c2),
            ("Rose", 0xd81b60),
            ("Orange", 0xf57c00),
            ("Rouge", 0xe53935),
            ("Jaune", 0xfbc02d),
        ] {
            accents = accents.child(
                self.control(
                    SharedString::from(format!("accent-{value}")),
                    if name == "Bleu" {
                        UiAction::LayoutOption("accent-default", String::new())
                    } else {
                        UiAction::Accent(value)
                    },
                    cx,
                )
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(name).build(window, cx)
                })
                .size(px(28.))
                .rounded_full()
                .bg({
                    let scheme = material_colors::scheme::variant::SchemeTonalSpot::new(
                        material_colors::hct::Hct::new(material_colors::color::Rgb::from_u32(
                            value,
                        )),
                        self.preferences.dark,
                        Some(0.),
                    )
                    .scheme;
                    let c = scheme.primary();
                    rgb((u32::from(c.red) << 16) | (u32::from(c.green) << 8) | u32::from(c.blue))
                })
                .border_1()
                .border_color(self.palette.border)
                .when(
                    self.preferences.accent_custom == Some(value)
                        || name == "Bleu" && self.preferences.accent_custom.is_none(),
                    |d| d.border_2().border_color(self.palette.text).child("✓"),
                ),
            );
        }
        accents = accents.child(ColorPicker::new(&self.accent_picker));
        let mut body = div().flex().flex_col().gap_4().child(
            card()
                .child(div().text_size(px(14.)).child("Apparence"))
                .child(themes)
                .child(self.caption("Couleur d’accent"))
                .child(accents)
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(self.button(
                            "theme-import",
                            "Importer un thème",
                            UiAction::ThemeFile(false),
                            cx,
                        ))
                        .child(self.button(
                            "theme-export",
                            "Exporter le thème",
                            UiAction::ThemeFile(true),
                            cx,
                        )),
                ),
        );
        let mut disposition = card().child(self.heading("Disposition"));
        let mut modes = div().flex().flex_wrap().gap_2();
        for (value, label, mode) in [
            ("full", "Déployé", SidebarMode::Full),
            ("rail", "Rail d'icônes", SidebarMode::Rail),
            ("hidden", "Masqué", SidebarMode::Hidden),
        ] {
            modes = modes.child(
                self.button(
                    value,
                    label,
                    UiAction::LayoutOption("sidebar-mode", value.into()),
                    cx,
                )
                .selected(self.preferences.layout.sidebar_mode == mode),
            );
        }
        disposition = disposition
            .child(self.caption("Menu des salons · Ctrl+B pour changer d'état"))
            .child(modes)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        self.button(
                            "menu-left",
                            "Menu à gauche",
                            UiAction::LayoutOption("sidebar-side", "left".into()),
                            cx,
                        )
                        .selected(self.preferences.layout.sidebar_side == "left"),
                    )
                    .child(
                        self.button(
                            "menu-right",
                            "Menu à droite",
                            UiAction::LayoutOption("sidebar-side", "right".into()),
                            cx,
                        )
                        .selected(self.preferences.layout.sidebar_side == "right"),
                    ),
            );
        let mut nav = div().flex().flex_wrap().gap_2();
        for (zone, label) in [
            ("left", "À gauche"),
            ("right", "À droite"),
            ("top", "En haut"),
            ("bottom", "En bas"),
        ] {
            nav = nav.child(
                self.button(
                    SharedString::from(format!("nav-{zone}")),
                    label,
                    UiAction::LayoutOption("navigation", zone.into()),
                    cx,
                )
                .selected(self.preferences.layout.navigation_position == zone),
            );
        }
        disposition=disposition.child(self.caption("Navigation des espaces")).child(nav).child(self.caption("Les modules se déplacent par leur poignée ⠿. Tire leur bord pour les redimensionner ; double-clique sur le bord pour rétablir la taille."));
        for zone in crate::layout::ZONES {
            let size = self.preferences.layout.size(zone);
            disposition = disposition.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(format!("Zone {zone} · {} px", size as u32)),
                    )
                    .child(self.button(
                        SharedString::from(format!("size-{zone}-minus")),
                        "−",
                        UiAction::LayoutOption(
                            match zone {
                                "left" => "size-left",
                                "right" => "size-right",
                                "top" => "size-top",
                                _ => "size-bottom",
                            },
                            (size - 20.).to_string(),
                        ),
                        cx,
                    ))
                    .child(self.button(
                        SharedString::from(format!("size-{zone}-plus")),
                        "+",
                        UiAction::LayoutOption(
                            match zone {
                                "left" => "size-left",
                                "right" => "size-right",
                                "top" => "size-top",
                                _ => "size-bottom",
                            },
                            (size + 20.).to_string(),
                        ),
                        cx,
                    )),
            );
        }
        disposition = disposition.child(
            self.button(
                "layout-reset",
                "Réinitialiser la disposition",
                UiAction::LayoutOption("reset-layout", String::new()),
                cx,
            )
            .ghost(),
        );
        body = body.child(disposition);
        let mut backgrounds = card().child(self.heading("Fonds des modules"));
        for (scope, label) in [
            ("chat", "Conversation"),
            ("channels", "Salons"),
            ("soundboard", "Soundboard"),
            ("memeboard", "Memeboard"),
            ("members", "Membres"),
            ("pins", "Épinglés"),
            ("transcription", "Transcription"),
        ] {
            let mut controls = div().flex().flex_col().gap_2().child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(label))
                    .child(self.button(
                        SharedString::from(format!("bg-pick-{scope}")),
                        "Choisir…",
                        UiAction::BackgroundPick(scope.into()),
                        cx,
                    ))
                    .child(
                        self.button(
                            SharedString::from(format!("bg-clear-{scope}")),
                            "Retirer",
                            UiAction::BackgroundOption(scope.into(), "clear", String::new()),
                            cx,
                        )
                        .ghost(),
                    ),
            );
            if let Some(config) = self.preferences.layout.backgrounds.get(scope) {
                controls = controls.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            self.button(
                                SharedString::from(format!("bg-mode-{scope}")),
                                if config.mode == "blur" {
                                    "Flou"
                                } else {
                                    "Voile"
                                },
                                UiAction::BackgroundOption(
                                    scope.into(),
                                    "mode",
                                    if config.mode == "blur" {
                                        "veil"
                                    } else {
                                        "blur"
                                    }
                                    .into(),
                                ),
                                cx,
                            ),
                        )
                        .child(
                            self.caption(format!("Opacité : {} %", (config.opacity * 100.) as u32)),
                        )
                        .child(self.button(
                            SharedString::from(format!("bg-minus-{scope}")),
                            "−",
                            UiAction::BackgroundOption(
                                scope.into(),
                                "opacity",
                                (config.opacity - 0.1).to_string(),
                            ),
                            cx,
                        ))
                        .child(self.button(
                            SharedString::from(format!("bg-plus-{scope}")),
                            "+",
                            UiAction::BackgroundOption(
                                scope.into(),
                                "opacity",
                                (config.opacity + 0.1).to_string(),
                            ),
                            cx,
                        )),
                );
                let mut anchors = div().flex().flex_wrap().gap_1();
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
                    anchors = anchors.child(
                        self.button(
                            SharedString::from(format!("bg-{scope}-{anchor}")),
                            label,
                            UiAction::BackgroundOption(scope.into(), "anchor", anchor.into()),
                            cx,
                        )
                        .ghost()
                        .selected(config.anchor == anchor),
                    );
                }
                controls = controls.child(anchors);
            }
            backgrounds = backgrounds.child(controls);
        }
        body.child(backgrounds)
            .child(
                card()
                    .child(self.heading("Partage d'écran"))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                self.button(
                                    "share-inline",
                                    "Dans la conversation",
                                    UiAction::LayoutOption("share-dock", "inline".into()),
                                    cx,
                                )
                                .selected(!self.preferences.layout.share_floating),
                            )
                            .child(
                                self.button(
                                    "share-floating",
                                    "Carte flottante",
                                    UiAction::LayoutOption("share-dock", "floating".into()),
                                    cx,
                                )
                                .selected(self.preferences.layout.share_floating),
                            ),
                    )
                    .child(self.caption(format!(
                        "Hauteur maximale : {} % de la fenêtre",
                        self.preferences.layout.share_height_vh as u32
                    )))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.button(
                                "share-height-minus",
                                "−",
                                UiAction::LayoutOption(
                                    "share-height",
                                    (self.preferences.layout.share_height_vh - 5.).to_string(),
                                ),
                                cx,
                            ))
                            .child(self.button(
                                "share-height-plus",
                                "+",
                                UiAction::LayoutOption(
                                    "share-height",
                                    (self.preferences.layout.share_height_vh + 5.).to_string(),
                                ),
                                cx,
                            )),
                    ),
            )
            .child(
                card()
                    .child(self.heading("Texte et profil"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(self.caption(format!(
                                "Taille du texte : {} px",
                                self.preferences.font_size as u32
                            )))
                            .child(self.button("font-minus", "−", UiAction::Font(-1.), cx))
                            .child(self.button("font-plus", "+", UiAction::Font(1.), cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.button(
                                "export-preferences",
                                "Exporter le profil",
                                UiAction::ExportPreferences,
                                cx,
                            ))
                            .child(self.button(
                                "import-preferences",
                                "Importer le profil",
                                UiAction::ImportPreferences,
                                cx,
                            )),
                    ),
            )
    }
}
