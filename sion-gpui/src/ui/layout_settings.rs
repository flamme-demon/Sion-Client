use super::*;
use crate::layout::SidebarMode;

impl SionApp {
    /// Contrôle instrumenté : `record_bounds` enveloppe le bouton pour que le
    /// harnais clique un rectangle mesuré, jamais une distance devinée.
    pub(super) fn instrumented(&self, key: &str, control: impl IntoElement) -> Div {
        div()
            .relative()
            .flex_shrink_0()
            .child(self.record_bounds(key))
            .child(control)
    }

    /// Pastille de valeur d'une taille (menu, panneau), alignée à droite.
    pub(super) fn size_value(&self, text: String) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .text_size(px(11.))
            .text_color(self.palette.muted)
            .child(text)
    }

    /// Un bouton de pas (− / +) ou de retour à la taille par défaut. Les trois
    /// boutons d'une ligne font exactement 26 px : les colonnes restent
    /// alignées malgré des libellés de largeurs différentes.
    pub(super) fn step_button(
        &self,
        key: String,
        label: &'static str,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Div {
        let button = self
            .button(SharedString::from(key.clone()), label, action, cx)
            .w(px(26.))
            .h(px(26.))
            .p(px(0.));
        self.instrumented(&key, button)
    }

    /// Libellé court d'un bord du bureau, pour une ligne de module à 280 px.
    fn short_zone_label(zone: &str) -> &'static str {
        match zone {
            "left" => t("gpui.edgeLeft"),
            "right" => t("gpui.edgeRight"),
            "top" => t("gpui.edgeTop"),
            _ => t("gpui.edgeBottom"),
        }
    }

    /// Sélecteur déroulant d'une option de disposition : même champ que
    /// « Langue » (`settings_select`), avec son libellé au-dessus.
    fn layout_select(
        &self,
        id: &str,
        label: &'static str,
        selected: String,
        choices: Vec<(String, UiAction)>,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .min_w_0()
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(self.palette.muted)
                    .child(t(label)),
            )
            .child(self.settings_select(id, selected, choices, cx))
    }

    /// Section « Disposition avancée » : repliée par défaut, en bas de
    /// Paramètres → Avancé. Un en-tête cliquable avec chevron ouvre les trois
    /// cartes de l'ancienne page Disposition ; Tauri n'a pas cette page, ses
    /// poignées de glisser restent la référence pour les gestes.
    pub(super) fn layout_advanced_section(
        &self,
        open: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let mut section = div().flex().flex_col().gap(px(12.)).flex_shrink_0();
        let header = self
            .control(
                "settings-disposition-advanced",
                UiAction::DispositionAdvanced,
                cx,
            )
            .relative()
            .w_full()
            .justify_start()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .rounded(px(16.))
            .bg(p.card)
            .child(
                div()
                    .relative()
                    .w(px(12.))
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(if open { "▾" } else { "▸" })
                    .child(self.record_bounds("settings-disposition-advanced-chevron")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_ellipsis()
                    .child(t("gpui.dispositionAdvanced")),
            )
            .child(self.record_bounds("settings-disposition-advanced"));
        section = section.child(header);
        if open {
            section = section
                .child(
                    div()
                        .relative()
                        .px(px(4.))
                        .text_size(px(11.))
                        .line_height(relative(1.45))
                        .text_color(p.muted)
                        .child(t("gpui.dispositionAdvancedHint"))
                        .child(self.record_bounds("settings-disposition-advanced-hint")),
                )
                .child(self.layout_controls(cx));
        }
        section
    }

    /// Les trois cartes de disposition : menu des salons, modules, tailles et
    /// reset global. Tauri n'a pas cette page ; ses poignées de glisser
    /// restent la référence pour les gestes, ces contrôles-ci les doublent
    /// dans les réglages (l'entrée du menu Compte a été retirée).
    pub(super) fn layout_controls(&self, cx: &mut Context<Self>) -> Div {
        let mut body = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.record_bounds("page-disposition"));

        // ── Menu des salons ────────────────────────────────────────────────
        let modes = [
            ("full", t("gpui.sidebarFull"), SidebarMode::Full),
            ("rail", t("gpui.sidebarRail"), SidebarMode::Rail),
            ("hidden", t("gpui.sidebarHidden"), SidebarMode::Hidden),
        ];
        let mode_label = modes
            .iter()
            .find(|(_, _, mode)| *mode == self.preferences.layout.sidebar_mode)
            .map(|(_, label, _)| (*label).to_owned())
            .unwrap_or_else(|| t("gpui.sidebarFull").to_owned());
        let mut disposition = self
            .settings_card_keyed("settings-disposition-card")
            .gap(px(10.))
            .child(self.heading(t("profile.section.disposition")))
            .child(self.caption(t("gpui.sidebarModeHint")))
            .child(self.layout_select(
                "disposition-sidebar-mode",
                "gpui.dispositionMenuState",
                mode_label,
                modes
                    .iter()
                    .map(|(value, label, _)| {
                        (
                            (*label).to_owned(),
                            UiAction::LayoutOption("sidebar-mode", (*value).into()),
                        )
                    })
                    .collect(),
                cx,
            ));
        let side_label = if self.preferences.layout.sidebar_side == "right" {
            t("gpui.sidebarRight")
        } else {
            t("gpui.sidebarLeft")
        };
        disposition = disposition.child(self.layout_select(
            "disposition-sidebar-side",
            "gpui.dispositionMenuSide",
            side_label.to_owned(),
            vec![
                (
                    t("gpui.sidebarLeft").to_owned(),
                    UiAction::LayoutOption("sidebar-side", "left".into()),
                ),
                (
                    t("gpui.sidebarRight").to_owned(),
                    UiAction::LayoutOption("sidebar-side", "right".into()),
                ),
            ],
            cx,
        ));
        let spaces_label = crate::ui::desktop::zone_label(
            self.preferences.layout.navigation_position.as_str(),
        );
        disposition = disposition
            .child(self.layout_select(
                "disposition-navigation",
                "gpui.dispositionSpacesBar",
                spaces_label.to_owned(),
                crate::layout::ZONES
                    .iter()
                    .map(|zone| {
                        (
                            crate::ui::desktop::zone_label(zone).to_owned(),
                            UiAction::LayoutOption("navigation", (*zone).into()),
                        )
                    })
                    .collect(),
                cx,
            ))
            .child(self.caption(t("gpui.dragHint")));
        body = body.child(disposition);

        // ── Modules : nom, zone courante, ordre, interrupteur ──────────────
        let p = self.palette;
        let mut modules = self
            .settings_card_keyed("settings-modules-card")
            .gap(px(8.))
            .child(self.heading(t("gpui.dispositionModules")))
            .child(self.caption(t("gpui.dispositionModuleHint")));
        for key in crate::layout::PANELS {
            let open = self.preferences.panels.iter().any(|panel| panel == key);
            let zone = self
                .preferences
                .panel_positions
                .get(key)
                .map(String::as_str)
                .unwrap_or("right");
            let earlier = self
                .button(
                    SharedString::from(format!("module-{key}-earlier")),
                    "↑",
                    UiAction::MovePanel(key.into(), "before".into()),
                    cx,
                )
                .w(px(18.))
                .h(px(18.))
                .p(px(0.))
                .text_size(px(12.))
                .tooltip(t("gpui.dispositionMoveEarlier"));
            let later = self
                .button(
                    SharedString::from(format!("module-{key}-later")),
                    "↓",
                    UiAction::MovePanel(key.into(), "after".into()),
                    cx,
                )
                .w(px(18.))
                .h(px(18.))
                .p(px(0.))
                .text_size(px(12.))
                .tooltip(t("gpui.dispositionMoveLater"));
            let hover = if open {
                self.hover_fill(p.accent)
            } else {
                p.highest
            };
            let toggle = self
                .bare_control(
                    SharedString::from(format!("module-{key}-toggle")),
                    UiAction::Panel(key),
                    cx,
                )
                .relative()
                .w(px(34.))
                .h(px(18.))
                .rounded_full()
                .bg(if open { p.accent } else { p.high })
                .hover(move |style| style.bg(hover))
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(t(if open {
                        "gpui.dispositionHide"
                    } else {
                        "gpui.dispositionShow"
                    }))
                    .build(window, cx)
                })
                .child(
                    div()
                        .absolute()
                        .top(px(2.))
                        .left(px(if open { 18. } else { 2. }))
                        .size(px(14.))
                        .rounded_full()
                        .bg(if open { p.on_accent } else { p.muted }),
                );
            // Une seule ligne : nom, zone actuelle, ↑ ↓, interrupteur. Le nom
            // garde l'ellipse quand il est long, les commandes restent fixes.
            let row = div()
                .relative()
                .flex()
                .items_center()
                .gap(px(2.))
                .min_w_0()
                .py(px(3.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(11.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(super::panels::panel_title(key)),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(9.))
                        .text_color(p.muted)
                        .child(Self::short_zone_label(zone)),
                )
                .child(self.instrumented(&format!("module-{key}-earlier"), earlier))
                .child(self.instrumented(&format!("module-{key}-later"), later))
                .child(self.instrumented(&format!("module-{key}-toggle"), toggle));
            modules = modules.child(row.child(self.record_bounds(&format!("module-{key}"))));
        }
        body = body.child(modules);

        // ── Tailles des panneaux ───────────────────────────────────────────
        let mut sizes = self
            .settings_card_keyed("settings-sizes-card")
            .gap(px(10.))
            .child(self.heading(t("gpui.dispositionPanelSizes")))
            .child(self.caption(t("gpui.dispositionPanelSizesHint")));
        for zone in crate::layout::ZONES {
            let size = self.preferences.layout.size(zone);
            let mut row = div()
                .flex()
                .items_center()
                .gap(px(4.))
                .min_w_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(t_args(
                            "gpui.zoneSize",
                            &[
                                ("edge", crate::ui::desktop::zone_label(zone).to_string()),
                                ("size", (size as u32).to_string()),
                            ],
                        )),
                )
                .child(self.step_button(
                    format!("size-{zone}-minus"),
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
                .child(self.step_button(
                    format!("size-{zone}-plus"),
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
                ))
                .child(self.step_button(
                    format!("size-{zone}-reset"),
                    "↺",
                    UiAction::LayoutOption("reset-zone", zone.into()),
                    cx,
                ));
            row = row.child(self.record_bounds(&format!("size-{zone}")));
            sizes = sizes.child(row);
        }
        let width = self.preferences.layout.sidebar_width;
        sizes = sizes
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .min_w_0()
                    .child(self.size_value(t_args(
                        "gpui.dispositionSidebarWidth",
                        &[("size", (width as u32).to_string())],
                    )))
                    .child(self.step_button(
                        "sidebar-width-minus".into(),
                        "−",
                        UiAction::LayoutOption("sidebar-width", (width - 20.).to_string()),
                        cx,
                    ))
                    .child(self.step_button(
                        "sidebar-width-plus".into(),
                        "+",
                        UiAction::LayoutOption("sidebar-width", (width + 20.).to_string()),
                        cx,
                    ))
                    .child(self.step_button(
                        "sidebar-width-reset".into(),
                        "↺",
                        UiAction::LayoutOption("reset-sidebar-width", String::new()),
                        cx,
                    ))
                    .child(self.record_bounds("sidebar-width")),
            )
            .child(
                self.instrumented(
                    "layout-reset",
                    self.button(
                        "layout-reset",
                        t("gpui.layoutReset"),
                        UiAction::LayoutOption("reset-layout", String::new()),
                        cx,
                    )
                    .ghost()
                    .w_full(),
                ),
            )
            // Portée du reset, écrite dans l'interface : Tauri n'a que le
            // double-clic par poignée et `resetSidebar`.
            .child(self.caption(t("gpui.dispositionResetScope")));
        body = body.child(sizes);

        body
    }
}

#[cfg(test)]
mod disposition_tests {
    use crate::layout::{default_size, placement_rect};

    #[test]
    fn a_zone_reset_returns_the_tauri_default_size() {
        assert_eq!(default_size("left"), 360.);
        assert_eq!(default_size("right"), 360.);
        assert_eq!(default_size("top"), 280.);
        assert_eq!(default_size("bottom"), 280.);
        // La même règle que le double-clic de la poignée.
        let mut layout = crate::layout::DesktopLayout::default();
        layout.set_size("left", 500.);
        layout.set_size("left", default_size("left"));
        assert_eq!(layout.size("left"), 360.);
    }

    #[test]
    fn the_preview_slot_is_the_module_not_the_zone() {
        // Colonne de 358 px de large et 800 px de haut : deux cartes de 394 px.
        // L'aperçu prend la largeur du module (358), pas celle de la zone ni
        // celle de la conversation.
        let slot = placement_rect([1060., 24., 358., 800.], false, 2, 0);
        assert_eq!(slot, [1060., 24., 358., 394.]);
        // Cinq cartes dans 800 px : la part calculée (150 px) tombe sous le
        // plancher de 180 px, exactement comme la colonne qui défile.
        assert_eq!(
            placement_rect([1060., 24., 358., 800.], false, 5, 4)[3],
            180.
        );
    }
}
