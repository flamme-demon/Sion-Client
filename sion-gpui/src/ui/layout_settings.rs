use super::*;
use super::settings_kit::{KitButton, Segment};
use crate::layout::SidebarMode;

impl SionApp {
    /// Carte d'un affichage des fils : titre, badge éventuel, explication.
    /// La carte choisie prend la couleur d'accent.
    fn threads_view_card(
        &self,
        value: &'static str,
        title: &'static str,
        badge: Option<&'static str>,
        hint: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let selected = self.preferences.threads_view == value;
        let key = format!("settings-threads-{value}");
        self.bare_control(
            SharedString::from(key.clone()),
            UiAction::LayoutOption("threads-view", value.into()),
            cx,
        )
        .relative()
        .flex_1()
        .min_w(px(220.))
        .flex_col()
        .items_start()
        .justify_start()
        .gap(px(6.))
        .p(px(12.))
        .rounded(px(14.))
        .border_1()
        .border_color(if selected { p.accent } else { p.highest })
        .bg(if selected { p.accent_container } else { p.high })
        .child(self.record_bounds(&key))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(
                    div()
                        .flex_shrink_0()
                        .size(px(14.))
                        .rounded_full()
                        .border_2()
                        .border_color(if selected { p.accent } else { p.outline })
                        .when(selected, |d| {
                            d.flex().items_center().justify_center().child(
                                div().size(px(6.)).rounded_full().bg(p.accent),
                            )
                        }),
                )
                .child(title)
                .children(badge.map(|badge| {
                    div()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded_full()
                        .bg(p.highest)
                        .text_size(px(10.))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(p.muted)
                        .child(badge)
                })),
        )
        .child(
            div()
                .text_size(px(11.))
                .line_height(relative(1.4))
                .text_color(p.outline)
                .child(hint),
        )
    }

    /// « Zone droite », « Zone basse »… : le bord d'un module ou d'un
    /// panneau, dans les lignes de la rubrique.
    fn zone_area(zone: &str) -> &'static str {
        match zone {
            "left" => t("gpui.settingsWindow.zones.left"),
            "right" => t("gpui.settingsWindow.zones.right"),
            "top" => t("gpui.settingsWindow.zones.top"),
            _ => t("gpui.settingsWindow.zones.bottom"),
        }
    }

    /// Disposition : menu des salons, modules, tailles et reset global.
    /// Tauri n'a pas cette page ; ses poignées de glisser restent la
    /// référence pour les gestes, ces contrôles-ci les doublent.
    pub(super) fn layout_controls(&self, cx: &mut Context<Self>) -> Div {
        let layout = &self.preferences.layout;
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
        let mode = self.kit_segmented(
            "settings-disposition-sidebar-mode",
            modes
                .iter()
                .map(|(value, label, mode)| {
                    Segment::new(
                        format!("settings-disposition-sidebar-mode-{value}"),
                        *label,
                        UiAction::LayoutOption("sidebar-mode", (*value).into()),
                        *mode == layout.sidebar_mode,
                    )
                })
                .collect(),
            false,
            cx,
        );
        let right = layout.sidebar_side == "right";
        let side = self.kit_segmented(
            "settings-disposition-sidebar-side",
            vec![
                Segment::new(
                    "settings-disposition-sidebar-side-left",
                    t("gpui.edgeLeft"),
                    UiAction::LayoutOption("sidebar-side", "left".into()),
                    !right,
                ),
                Segment::new(
                    "settings-disposition-sidebar-side-right",
                    t("gpui.edgeRight"),
                    UiAction::LayoutOption("sidebar-side", "right".into()),
                    right,
                ),
            ],
            false,
            cx,
        );
        let spaces = self.kit_select(
            "disposition-navigation",
            crate::ui::desktop::zone_label(layout.navigation_position.as_str()).to_owned(),
            crate::layout::ZONES
                .iter()
                .map(|zone| {
                    (
                        crate::ui::desktop::zone_label(zone).to_owned(),
                        UiAction::LayoutOption("navigation", (*zone).into()),
                    )
                })
                .collect(),
            160.,
            cx,
        );
        body = body.child(
            self.kit_section(Some(t("gpui.settingsWindow.captions.sidebar"))).child(
                self.kit_group(
                    "settings-disposition-card",
                    vec![
                        self.kit_row(
                            IconName::Layout,
                            t("gpui.dispositionMenuState"),
                            Some(t("gpui.settingsWindow.sidebarModeHint").into()),
                            Some(mode.into_any_element()),
                        )
                        .into_any_element(),
                        self.kit_row(
                            IconName::Layout,
                            t("gpui.dispositionMenuSide"),
                            None,
                            Some(side.into_any_element()),
                        )
                        .into_any_element(),
                        self.kit_row(
                            IconName::Layout,
                            t("gpui.dispositionSpacesBar"),
                            None,
                            Some(spaces),
                        )
                        .into_any_element(),
                    ],
                ),
            ),
        );

        // ── Fils de discussion : affichage choisi par chacun ───────────────
        body = body.child(
            self.kit_section(Some(t("gpui.threads.settingsTitle")))
                .child(self.kit_note(t("gpui.threads.settingsHint")).mb(px(4.)))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .w_full()
                        .child(self.threads_view_card(
                            "conversation",
                            t("gpui.threads.conversationTitle"),
                            Some(t("gpui.threads.defaultBadge")),
                            t("gpui.threads.conversationHint"),
                            cx,
                        ))
                        .child(self.threads_view_card(
                            "separate",
                            t("gpui.threads.separateTitle"),
                            None,
                            t("gpui.threads.separateHint"),
                            cx,
                        )),
                )
                .child(self.kit_note(t("gpui.threads.settingsBoth"))),
        );

        // ── Modules : nom, zone courante, ordre, interrupteur ──────────────
        let mut modules = Vec::new();
        for key in crate::layout::PANELS {
            let open = self.preferences.panels.iter().any(|panel| panel == key);
            let zone = self
                .preferences
                .panel_positions
                .get(key)
                .map(String::as_str)
                .unwrap_or("right");
            let mut hint = Self::zone_area(zone).to_owned();
            if !open {
                hint = format!("{hint} · {}", t("gpui.settingsWindow.hidden"));
            }
            let controls = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .flex_shrink_0()
                .child(self.kit_icon_button(
                    format!("module-{key}-earlier"),
                    IconName::ChevronUp,
                    UiAction::MovePanel(key.into(), "before".into()),
                    Some("gpui.dispositionMoveEarlier"),
                    cx,
                ))
                .child(self.kit_icon_button(
                    format!("module-{key}-later"),
                    IconName::ChevronDownThin,
                    UiAction::MovePanel(key.into(), "after".into()),
                    Some("gpui.dispositionMoveLater"),
                    cx,
                ))
                .child(
                    self.bare_control(
                        SharedString::from(format!("module-{key}-toggle")),
                        UiAction::Panel(key),
                        cx,
                    )
                    .relative()
                    .ml(px(4.))
                    .rounded_full()
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(t(if open {
                            "gpui.dispositionHide"
                        } else {
                            "gpui.dispositionShow"
                        }))
                        .build(window, cx)
                    })
                    .child(self.kit_switch(open))
                    .child(self.record_bounds(&format!("module-{key}-toggle"))),
                );
            modules.push(
                self.kit_row(
                    IconName::Layout,
                    super::panels::panel_title(key),
                    Some(hint.into()),
                    Some(controls.into_any_element()),
                )
                .child(self.record_bounds(&format!("module-{key}")))
                .into_any_element(),
            );
        }
        body = body.child(
            self.kit_section(Some(t("gpui.dispositionModules")))
                .child(self.kit_group("settings-modules-card", modules))
                .child(self.kit_note(t("gpui.dispositionModuleHint"))),
        );

        // ── Tailles des panneaux ───────────────────────────────────────────
        let mut sizes = Vec::new();
        let width = layout.sidebar_width;
        sizes.push(
            self.kit_row(
                IconName::Layout,
                t("gpui.settingsWindow.sidebarWidth"),
                None,
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(self.kit_stepper(
                            (
                                "sidebar-width-minus",
                                UiAction::LayoutOption("sidebar-width", (width - 20.).to_string()),
                            ),
                            format!("{} px", width as u32),
                            (
                                "sidebar-width-plus",
                                UiAction::LayoutOption("sidebar-width", (width + 20.).to_string()),
                            ),
                            cx,
                        ))
                        .child(self.kit_icon_button(
                            "sidebar-width-reset",
                            IconName::RefreshCw,
                            UiAction::LayoutOption("reset-sidebar-width", String::new()),
                            Some("gpui.settingsWindow.resetSize"),
                            cx,
                        ))
                        .into_any_element(),
                ),
            )
            .child(self.record_bounds("sidebar-width"))
            .into_any_element(),
        );
        for zone in crate::layout::ZONES {
            let size = layout.size(zone);
            let option = match zone {
                "left" => "size-left",
                "right" => "size-right",
                "top" => "size-top",
                _ => "size-bottom",
            };
            sizes.push(
                self.kit_row(
                    IconName::Layout,
                    Self::zone_area(zone),
                    None,
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(self.kit_stepper(
                                (
                                    &format!("size-{zone}-minus"),
                                    UiAction::LayoutOption(option, (size - 20.).to_string()),
                                ),
                                format!("{} px", size as u32),
                                (
                                    &format!("size-{zone}-plus"),
                                    UiAction::LayoutOption(option, (size + 20.).to_string()),
                                ),
                                cx,
                            ))
                            .child(self.kit_icon_button(
                                format!("size-{zone}-reset"),
                                IconName::RefreshCw,
                                UiAction::LayoutOption("reset-zone", zone.into()),
                                Some("gpui.settingsWindow.resetSize"),
                                cx,
                            ))
                            .into_any_element(),
                    ),
                )
                .child(self.record_bounds(&format!("size-{zone}")))
                .into_any_element(),
            );
        }
        body = body.child(
            self.kit_section(Some(t("gpui.dispositionPanelSizes")))
                .child(self.kit_group("settings-sizes-card", sizes))
                .child(self.kit_note(t("gpui.dispositionPanelSizesHint"))),
        );

        // ── Reset global ───────────────────────────────────────────────────
        body.child(
            self.kit_section(None)
                .child(self.kit_group(
                    "settings-layout-reset-card",
                    vec![self
                        .kit_row(
                            IconName::RefreshCw,
                            t("gpui.layoutReset"),
                            Some(t("gpui.dispositionResetScope").into()),
                            Some(
                                self.kit_button(
                                    "layout-reset",
                                    t("gpui.settingsWindow.reset"),
                                    UiAction::LayoutOption("reset-layout", String::new()),
                                    KitButton::Ghost,
                                    true,
                                    cx,
                                )
                                .into_any_element(),
                            ),
                        )
                        .into_any_element()],
                ))
                .child(
                    self.kit_note(t("gpui.dispositionAdvancedHint"))
                        .relative()
                        .child(self.record_bounds("settings-disposition-advanced-hint")),
                ),
        )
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
