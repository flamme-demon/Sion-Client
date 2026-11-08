use super::*;
use crate::layout::SidebarMode;

impl SionApp {
    pub(super) fn layout_controls(&self, cx: &mut Context<Self>) -> Div {
        let card = || self.settings_card().gap(px(12.));
        let mut body = div().flex().flex_col().gap(px(16.));
        let mut disposition = card().child(self.heading(t("profile.section.disposition")));
        let mut modes = div().flex().flex_wrap().gap_2();
        for (value, label, mode) in [
            ("full", t("gpui.sidebarFull"), SidebarMode::Full),
            ("rail", t("gpui.sidebarRail"), SidebarMode::Rail),
            ("hidden", t("gpui.sidebarHidden"), SidebarMode::Hidden),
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
            .child(self.caption(t("gpui.sidebarModeHint")))
            .child(modes)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        self.button(
                            "menu-left",
                            t("gpui.sidebarLeft"),
                            UiAction::LayoutOption("sidebar-side", "left".into()),
                            cx,
                        )
                        .selected(self.preferences.layout.sidebar_side == "left"),
                    )
                    .child(
                        self.button(
                            "menu-right",
                            t("gpui.sidebarRight"),
                            UiAction::LayoutOption("sidebar-side", "right".into()),
                            cx,
                        )
                        .selected(self.preferences.layout.sidebar_side == "right"),
                    ),
            );
        let mut nav = div().flex().flex_wrap().gap_2();
        for (zone, label) in [
            ("left", t("layout.panelLeft")),
            ("right", t("layout.panelRight")),
            ("top", t("layout.zoneTop")),
            ("bottom", t("layout.panelBottom")),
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
        disposition = disposition
            .child(self.caption(t("gpui.spacesNavigation")))
            .child(nav)
            .child(self.caption(t("gpui.dragHint")));
        for zone in crate::layout::ZONES {
            let size = self.preferences.layout.size(zone);
            disposition = disposition.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().flex_1().child(t_args(
                            "gpui.zoneSize",
                            &[
                                (
                                    "edge",
                                    t(match zone {
                                        "left" => "gpui.edgeLeft",
                                        "right" => "gpui.edgeRight",
                                        "top" => "gpui.edgeTop",
                                        _ => "gpui.edgeBottom",
                                    })
                                    .into(),
                                ),
                                ("size", (size as u32).to_string()),
                            ],
                        )),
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
                t("gpui.layoutReset"),
                UiAction::LayoutOption("reset-layout", String::new()),
                cx,
            )
            .ghost(),
        );
        body = body.child(disposition).child(
            self.settings_card()
                .gap(px(12.))
                .child(self.heading(t("settings.tabShortcuts")))
                .child(self.settings_switch(
                    "global-shortcuts",
                    t("gpui.ui.enable_shortcuts_in_the_background"),
                    None,
                    self.preferences.global_shortcuts,
                    cx,
                ))
                .child(self.settings_switch(
                    "push-to-talk",
                    t("gpui.ui.push_to_talk"),
                    None,
                    self.preferences.push_to_talk,
                    cx,
                ))
                .child(
                    self.control("record-shortcut-push", UiAction::RecordShortcut("push"), cx)
                        .relative()
                        .px(px(14.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(self.palette.outline_variant)
                        .text_size(px(12.))
                        .child(self.record_bounds("record-shortcut-push"))
                        .child(if self.recording_shortcut == Some("push") {
                            t("settings.pressKey").to_owned()
                        } else {
                            self.preferences.push_shortcut.to_uppercase()
                        }),
                ),
        );

        body.child(
            card()
                .child(self.heading(t("screenShare.title")))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            self.button(
                                "share-inline",
                                t("gpui.shareInline"),
                                UiAction::LayoutOption("share-dock", "inline".into()),
                                cx,
                            )
                            .selected(!self.preferences.layout.share_floating),
                        )
                        .child(
                            self.button(
                                "share-floating",
                                t("gpui.shareFloat"),
                                UiAction::LayoutOption("share-dock", "floating".into()),
                                cx,
                            )
                            .selected(self.preferences.layout.share_floating),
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
                .child(self.heading(t("gpui.textProfile")))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(self.caption(t_args(
                            "gpui.fontSize",
                            &[("size", (self.preferences.font_size as u32).to_string())],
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
                            t("profile.exportButton"),
                            UiAction::ExportPreferences,
                            cx,
                        ))
                        .child(self.button(
                            "import-preferences",
                            t("profile.importButton"),
                            UiAction::ImportPreferences,
                            cx,
                        )),
                ),
        )
    }
}
