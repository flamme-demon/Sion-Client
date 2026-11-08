use super::*;
use crate::layout::{self, SidebarMode};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};

pub(super) struct ResizeSession {
    pub key: String,
    pub origin: Point<Pixels>,
    pub base: f32,
}

impl SionApp {
    pub(super) fn labeled_menu(
        &self,
        id: String,
        label: String,
        items: Vec<(String, UiAction)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let audio_device = id.starts_with("audio-device-") || id == "ui-language" || id.starts_with("settings-");
        let view = cx.entity().downgrade();
        Button::new(SharedString::from(id))
            .label(label)
            .ghost()
            .xsmall()
            .h(px(if audio_device { 36. } else { 28. }))
            .w(px(if audio_device { 212. } else { 126. }))
            .rounded(px(if audio_device { 12. } else { 8. }))
            .border(px(if audio_device{2.}else{1.}))
            .border_color(self.palette.outline_variant)
            .bg(self.palette.high)
            .text_size(px(if audio_device { 12. } else { 11. }))
            .dropdown_menu(move |mut menu, _, _| {
                for (label, action) in &items {
                    let view = view.clone();
                    let action = action.clone();
                    menu = menu.item(PopupMenuItem::new(label.clone()).on_click(
                        move |_, window, cx| {
                            let _ =
                                view.update(cx, |this, cx| this.act(action.clone(), window, cx));
                        },
                    ));
                }
                menu
            })
            .into_any_element()
    }
    pub(super) fn action_menu(
        &self,
        id: &str,
        items: Vec<(String, UiAction)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        Button::new(SharedString::from(id.to_owned()))
            .icon(if id == "sort-channels" {
                IconName::Sort
            } else {
                IconName::Ellipsis
            })
            .ghost()
            .xsmall()
            .when(id == "sort-channels", |b| {
                b.w(px(22.)).h(px(22.)).p(px(4.)).rounded(px(4.))
            })
            .dropdown_menu(move |mut menu, _, _| {
                for (label, action) in &items {
                    let view = view.clone();
                    let action = action.clone();
                    menu = menu.item(PopupMenuItem::new(label.clone()).on_click(
                        move |_, window, cx| {
                            let _ =
                                view.update(cx, |this, cx| this.act(action.clone(), window, cx));
                        },
                    ));
                }
                menu
            })
            .into_any_element()
    }
    pub(super) fn layout_menu(&self, key: &str, cx: &mut Context<Self>) -> AnyElement {
        let key = key.to_owned();
        let zone = if key == "espaces" {
            self.preferences.layout.navigation_position.as_str()
        } else {
            self.preferences
                .panel_positions
                .get(&key)
                .map(String::as_str)
                .unwrap_or("right")
        };
        let label = match zone {
            "left" => t("layout.panelLeft"),
            "top" => t("gpui.ui.at_the_top"),
            "bottom" => t("layout.panelBottom"),
            _ => t("layout.panelRight"),
        };
        let view = cx.entity().downgrade();
        Button::new(SharedString::from(format!("position-{key}")))
            .label(if key == "espaces" {
                "⌄".to_owned()
            } else {
                label.to_owned()
            })
            .ghost()
            .xsmall()
            .w(px(90.))
            .h(px(24.))
            .text_size(px(10.))
            .font_weight(FontWeight::NORMAL)
            .dropdown_menu(move |mut menu, _, _| {
                for (zone, label) in [
                    ("left", t("layout.panelLeft")),
                    ("right", t("layout.panelRight")),
                    ("top", t("gpui.ui.at_the_top")),
                    ("bottom", t("layout.panelBottom")),
                    ("before", t("layout.panelEarlier")),
                    ("after", t("layout.panelLater")),
                ] {
                    if key == "espaces" && matches!(zone, "before" | "after") {
                        continue;
                    }
                    let view = view.clone();
                    let key = key.clone();
                    menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.act(UiAction::MovePanel(key.clone(), zone.into()), window, cx)
                        });
                    }));
                }
                menu
            })
            .into_any_element()
    }
    pub(super) fn resize_handle(
        &self,
        key: &str,
        side: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = key.to_owned();
        let side = side.to_owned();
        let horizontal = matches!(side.as_str(), "top" | "bottom");
        div()
            .id(SharedString::from(format!("resize-{key}")))
            .absolute()
            .when(side == "left", |d| {
                d.left(px(-10.)).top_0().bottom_0().w(px(8.))
            })
            .when(side == "right", |d| {
                d.right(px(-10.)).top_0().bottom_0().w(px(8.))
            })
            .when(side == "top", |d| {
                d.top(px(-10.)).left_0().right_0().h(px(8.))
            })
            .when(side == "bottom", |d| {
                d.bottom(px(-10.)).left_0().right_0().h(px(8.))
            })
            .cursor(if horizontal {
                CursorStyle::ResizeUpDown
            } else {
                CursorStyle::ResizeLeftRight
            })
            .when(key == "sidebar", |d| {
                d.w(px(6.))
                    .when(side == "right", |d| d.right_0())
                    .when(side == "left", |d| d.left_0())
            })
            .hover(|style| style.bg(self.palette.accent.opacity(0.3)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let base = if key == "sidebar" {
                        if this.preferences.layout.sidebar_mode == SidebarMode::Rail {
                            189.
                        } else {
                            this.preferences.layout.sidebar_width
                        }
                    } else if key == "share" {
                        this.preferences.layout.share_height_vh
                    } else {
                        this.preferences.layout.size(&key)
                    };
                    if event.click_count == 2 {
                        if key == "sidebar" {
                            this.preferences.layout.sidebar_width = 260.;
                            this.preferences.layout.sidebar_mode = SidebarMode::Full;
                        } else if key == "share" {
                            this.preferences.layout.share_height_vh = 50.;
                        } else {
                            this.preferences
                                .layout
                                .set_size(&key, if layout::horizontal(&key) { 280. } else { 360. });
                        }
                        this.persist();
                    } else {
                        this.resizing = Some(ResizeSession {
                            key: key.clone(),
                            origin: event.position,
                            base,
                        });
                    }
                    cx.notify();
                }),
            )
            .into_any_element()
    }
    pub(super) fn resize_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = &self.resizing else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.resizing = None;
            self.persist();
            return;
        }
        let delta = if layout::horizontal(&drag.key) || drag.key == "share" {
            f32::from(event.position.y - drag.origin.y)
        } else {
            f32::from(event.position.x - drag.origin.x)
        };
        let sign = if drag.key == "right"
            || drag.key == "bottom"
            || (drag.key == "sidebar" && self.preferences.layout.sidebar_side == "right")
        {
            -1.
        } else {
            1.
        };
        let value = drag.base + delta * sign;
        if drag.key == "sidebar" {
            self.preferences.layout.resize_sidebar(value);
        } else if drag.key == "share" {
            self.preferences.layout.share_height_vh = (drag.base
                + delta / f32::from(window.viewport_size().height) * 100.)
                .clamp(8., 85.);
        } else {
            self.preferences.layout.set_size(&drag.key, value);
        }
        cx.notify();
    }
    pub(super) fn render_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = f32::from(window.viewport_size().width);
        let navigation = self.preferences.layout.navigation_position.clone();
        let side = self.preferences.layout.sidebar_side.clone();
        let mut main = div()
            .id("main-area")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .relative()
            .child(self.record_bounds("main"));
        if navigation == "top" {
            main = main.child(self.render_navigation("top", cx));
        }
        if self.has_zone("top") {
            main = main.child(self.render_zone("top", window, cx));
        }
        let mut conversation = div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .relative()
            .flex()
            .gap(px(12.));
        if width >= 1100. && self.has_zone("left") {
            conversation = conversation.child(self.render_zone("left", window, cx));
        }
        conversation = conversation.child(self.render_chat(window, cx));
        if width >= 1100. && self.has_zone("right") {
            conversation = conversation.child(self.render_zone("right", window, cx));
        }
        if width < 1100. {
            for zone in ["left", "right"] {
                if self.has_zone(zone) {
                    conversation = conversation.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .when(zone == "left", |d| d.left_0())
                            .when(zone == "right", |d| d.right_0())
                            .shadow_lg()
                            .child(self.render_zone(zone, window, cx)),
                    );
                }
            }
        }
        main = main.child(conversation);
        if self.has_zone("bottom") {
            main = main.child(self.render_zone("bottom", window, cx));
        }
        if navigation == "bottom" {
            main = main.child(self.render_navigation("bottom", cx));
        }
        let mut row = div().size_full().p(px(12.)).flex().gap(px(12.)).relative();
        if navigation == "left" {
            row = row.child(self.render_navigation("left", cx));
        }
        if side == "left" {
            row = row.child(self.render_channels(window, cx));
        }
        row = row.child(main);
        if side == "right" {
            row = row.child(self.render_channels(window, cx));
        }
        if navigation == "right" {
            row = row.child(self.render_navigation("right", cx));
        }
        if let Some(page) = self
            .overlay
            .as_ref()
            .and_then(|overlay| match &overlay.kind {
                OverlayKind::Page(page) if page.settings_panel() => Some(page.clone()),
                _ => None,
            })
        {
            row = row.child(self.render_settings_panel(page, window, cx));
        }
        #[cfg(feature = "native-voice")]
        if !self.videos.is_empty() && self.preferences.layout.share_floating {
            row = row.child(self.floating_share(window, cx));
        }
        row = row
            .child(self.record_bounds("workspace"))
            .on_drag_move(cx.listener(
                |this, event: &DragMoveEvent<panels::DraggedPanel>, _, cx| {
                    let key = event.drag(cx).key.clone();
                    let target = this.target_at(&key, event.event.position, event.bounds);
                    if this.drop_target != target {
                        this.drop_target = target;
                        cx.notify();
                    }
                },
            ))
            .on_drop(cx.listener(|this, panel: &panels::DraggedPanel, _, cx| {
                if let Some(target) = this.drop_target.take() {
                    if panel.key == "espaces" {
                        this.preferences.layout.navigation_position = target.zone;
                    } else {
                        crate::layout::place(
                            &mut this.preferences.panels,
                            &mut this.preferences.panel_positions,
                            &panel.key,
                            &target.zone,
                            target.before.as_deref(),
                        );
                    }
                    this.persist();
                    cx.notify();
                }
            }));
        if cx.has_active_drag() {
            if let Some(target) = &self.drop_target {
                let bounds = target.bounds;
                let p = self.palette;
                row = row.child(
                    div().absolute().inset_0().child(
                        canvas(
                            move |_, _, _| (),
                            move |_, _, window, _| {
                                window.paint_quad(fill(bounds, p.accent.opacity(0.18)));
                                window.paint_quad(outline(bounds, p.accent, BorderStyle::Solid));
                            },
                        )
                        .size_full(),
                    ),
                );
            }
        }
        row.into_any_element()
    }
    fn render_channels(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.preferences.layout.sidebar_mode == SidebarMode::Hidden {
            return div()
                .relative()
                .w(px(8.))
                .h_full()
                .flex_shrink_0()
                .child(self.record_bounds("channels"))
                .child(
                    div()
                        .id("reveal-sidebar")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.act(UiAction::SidebarReveal, window, cx)
                        }))
                        .absolute()
                        .top(relative(0.5))
                        .mt(px(-32.))
                        .w(px(6.))
                        .h(px(64.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(self.palette.outline.opacity(0.5))
                        .bg(self.palette.card)
                        .hover(|d| d.w(px(20.)).bg(self.palette.high))
                        .child("›"),
                )
                .into_any_element();
        }
        let compact = self.preferences.layout.sidebar_mode == SidebarMode::Rail
            || f32::from(window.viewport_size().width) < 850.;
        let width = if compact {
            72.
        } else {
            self.preferences.layout.sidebar_width
        };
        let right = self.preferences.layout.sidebar_side == "right";
        let body = if compact {
            self.render_compact_channels(cx)
        } else {
            self.render_sidebar(window, cx)
        };
        div()
            .relative()
            .flex()
            .flex_shrink_0()
            .w(px(width + 6.))
            .h_full()
            .child(self.record_bounds("channels"))
            .when(right, |d| d.child(div().w(px(6.)).h_full()))
            .child(div().w(px(width)).h_full().flex_shrink_0().child(body))
            .when(!right, |d| d.child(div().w(px(6.)).h_full()))
            .child(self.resize_handle("sidebar", if right { "left" } else { "right" }, cx))
            .into_any_element()
    }
    fn render_compact_channels(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let dm = self.preferences.active_space.as_deref() == Some("@dm");
        let space = self
            .preferences
            .active_space
            .as_ref()
            .and_then(|id| self.rooms.iter().find(|r| &r.id == id))
            .cloned();
        let rooms: Vec<_> = self
            .rooms
            .iter()
            .filter(|r| {
                !r.is_space
                    && !r.is_soundboard
                    && if dm {
                        r.is_dm
                    } else {
                        !r.is_dm
                            && space
                                .as_ref()
                                .is_none_or(|s| s.space_children.contains(&r.id))
                    }
            })
            .cloned()
            .collect();
        let mut list = div()
            .id("compact-channel-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(6.))
            .py(px(4.))
            .flex()
            .flex_col()
            .gap(px(2.));
        if !dm && space.is_some() {
            list = list.child(
                self.control("compact-browse", UiAction::Page(Page::Space), cx)
                    .py(px(9.))
                    .my(px(4.))
                    .border_1()
                    .border_color(p.border)
                    .rounded(px(12.))
                    .child(Icon::new(IconName::Plus).size(px(16.))),
            );
        }
        for room in rooms {
            let icon = if room.has_voice && !room.voice_users.is_empty() {
                let mut people = div().flex().items_center();
                for (index, person) in room.voice_users.iter().take(3).enumerate() {
                    let avatar =
                        self.avatar_tile(person.avatar_url.as_deref(), &person.name, 20., true);
                    people = people.child(
                        div()
                            .size(px(20.))
                            .when(index > 0, |d| d.ml(px(-7.)))
                            .child(avatar),
                    );
                }
                if room.voice_users.len() > 3 {
                    people = people.child(
                        div()
                            .ml(px(-6.))
                            .min_w(px(16.))
                            .px(px(2.))
                            .rounded_full()
                            .bg(p.highest)
                            .text_size(px(9.))
                            .child(format!("+{}", room.voice_users.len() - 3)),
                    );
                }
                people.into_any_element()
            } else {
                self.channel_icon(&room, true)
            };
            list = list.child(
                self.control(
                    SharedString::from(format!("compact-{}", room.id)),
                    UiAction::Room(room.id.clone()),
                    cx,
                )
                .w_full()
                .relative()
                .child(self.record_bounds(&format!("compact-room-{}", room.id)))
                .on_hover(cx.listener({
                    let id = room.id.clone();
                    move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            let bounds = this
                                .module_bounds
                                .borrow()
                                .get(&format!("compact-room-{id}"))
                                .copied();
                            if let Some(bounds) = bounds {
                                this.queue_voice_hover(Some((id.clone(), bounds)), cx);
                            }
                        } else {
                            this.queue_voice_hover(None, cx);
                        }
                    }
                }))
                .py(px(9.))
                .rounded(px(12.))
                .when(room.has_voice, |d| {
                    let id = room.id.clone();
                    d.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            if event.click_count == 2 {
                                this.act(UiAction::JoinVoice(id.clone()), window, cx);
                            }
                        }),
                    )
                })
                .when(
                    self.preferences.active_room.as_ref() == Some(&room.id),
                    |d| d.bg(p.high),
                )
                .child(icon),
            );
        }
        div()
            .relative()
            .size_full()
            .rounded(px(20.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(self.background_layer("channels", cx))
            .child(list)
            .child(self.render_account_card(true, cx))
            .into_any_element()
    }
    fn render_navigation(&mut self, zone: &str, cx: &mut Context<Self>) -> AnyElement {
        let horizontal = layout::horizontal(zone);
        let p = self.palette;
        let hidden = self.preferences.layout.sidebar_mode == SidebarMode::Hidden;
        let tools_width = if hidden { 157. } else { 70. };
        let drag = div()
            .id("move-spaces")
            .w(px(18.))
            .flex_shrink_0()
            .cursor_move()
            .text_size(px(18.))
            .text_color(p.outline)
            .child("⠿")
            .on_drag(
                panels::DraggedPanel {
                    key: "espaces".into(),
                    title: t("admin.actions.sectionSpaces").into(),
                },
                |panel, _, _, cx| cx.new(|_| panel.clone()),
            );
        let dm = self
            .control("direct-messages", UiAction::Space(Some("@dm".into())), cx)
            .size(px(40.))
            .rounded_full()
            .bg(p.high)
            .when(
                self.preferences.active_space.as_deref() == Some("@dm"),
                |d| d.bg(p.high),
            )
            .child(Icon::new(IconName::MessageCircle).size(px(24.)));
        let left = div()
            .relative()
            .flex()
            .items_center()
            .flex_shrink_0()
            .when(horizontal, |d| d.w(px(tools_width)).h_full())
            .when(!horizontal, |d| d.flex_col().w_full().gap(px(10.)))
            .child(drag)
            .child(
                div()
                    .when(horizontal, |d| d.absolute().left(px(30.)))
                    .child(dm),
            );
        let mut spaces = div()
            .id("spaces-list")
            .min_w_0()
            .min_h_0()
            .flex_1()
            .flex()
            .items_center()
            .gap(px(12.))
            .when(horizontal, |d| {
                d.justify_center().overflow_x_scroll().px(px(4.)).py(px(6.))
            })
            .when(!horizontal, |d| d.flex_col().overflow_y_scroll());
        let rooms: Vec<_> = self.rooms.iter().filter(|r| r.is_space).cloned().collect();
        for space in rooms {
            let selected = self.preferences.active_space.as_ref() == Some(&space.id);
            let image = if space.icon.is_some() {
                self.avatar_tile(space.icon.as_deref(), &space.name, 40., true)
            } else {
                div()
                    .size_full()
                    .rounded_full()
                    .bg(if selected {
                        p.high.blend(p.accent.opacity(0.12))
                    } else {
                        p.high
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(14.))
                    .child(
                        space
                            .name
                            .chars()
                            .take(2)
                            .collect::<String>()
                            .to_uppercase(),
                    )
                    .into_any_element()
            };
            let selected = self.preferences.active_space.as_ref() == Some(&space.id);
            spaces = spaces.child(
                self.control(
                    SharedString::from(format!("space-{}", space.id)),
                    UiAction::Space(Some(space.id.clone())),
                    cx,
                )
                .relative()
                .size(px(40.))
                .rounded_full()
                .child(image)
                .when(selected, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(px(-5.))
                            .left(px(12.))
                            .w(px(16.))
                            .h(px(3.))
                            .rounded_full()
                            .bg(p.accent),
                    )
                })
                .when(space.membership == "invite", |d| {
                    d.child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .text_size(px(10.))
                            .rounded_full()
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .child("!"),
                    )
                }),
            );
        }
        spaces = spaces.child(
            self.control(
                "add-space",
                UiAction::Form(FormKind::CreateSpace, String::new()),
                cx,
            )
            .size(px(40.))
            .rounded_full()
            .border_1()
            .border_dashed()
            .border_color(p.outline)
            .child(Icon::new(IconName::Plus).size(px(24.))),
        );
        let mut tools = div()
            .relative()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(12.))
            .flex_shrink_0()
            .when(horizontal, |d| d.w(px(tools_width)))
            .when(!horizontal, |d| d.w_full().flex_col());
        tools = tools
            .child(
                div()
                    .when(horizontal, |d| d.w(px(1.)).h(px(24.)))
                    .when(!horizontal, |d| d.w(px(24.)).h(px(1.)))
                    .bg(p.border),
            )
            .child(
                self.control("sidebar-toggle", UiAction::Sidebar, cx)
                    .size(px(40.))
                    .rounded_full()
                    .child(Icon::new(IconName::ExpandSidebar).size(px(24.))),
            );
        if hidden {
            let name = self
                .profile_name
                .clone()
                .unwrap_or_else(|| self.user_id().into());
            let url = self.profile_avatar.clone();
            let avatar = self.avatar_tile(url.as_deref(), &name, 36., true);
            tools = tools
                .child(
                    self.control("hidden-account", UiAction::Page(Page::Profile), cx)
                        .size(px(40.))
                        .rounded_full()
                        .child(avatar),
                )
                .child(
                    self.control("settings", UiAction::Page(Page::Appearance), cx)
                        .size(px(40.))
                        .rounded_full()
                        .child(Icon::new(IconName::Settings).size(px(24.))),
                );
        }
        div()
            .id("spaces-navigation")
            .relative()
            .rounded(px(20.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(12.))
            .when(horizontal, |d| d.w_full().h(px(64.)).px(px(10.)).py(px(8.)))
            .when(!horizontal, |d| {
                d.w(px(64.)).h_full().px(px(6.)).py(px(10.)).flex_col()
            })
            .child(left)
            .child(spaces)
            .child(tools)
            .child(self.record_bounds("espaces"))
            .into_any_element()
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct DropTarget {
    pub zone: String,
    pub before: Option<String>,
    pub bounds: Bounds<Pixels>,
}
impl SionApp {
    pub(super) fn record_bounds(&self, key: &str) -> AnyElement {
        let key = key.to_owned();
        let bounds = self.module_bounds.clone();
        #[cfg(debug_assertions)]
        let trace = if self.preview_mode {
            Some(self.backend.directory.join("preview-layout.json"))
        } else {
            None
        };
        div()
            .absolute()
            .inset_0()
            .child(
                canvas(
                    move |area, _, _| {
                        let _previous = bounds.borrow_mut().insert(key, area);
                        #[cfg(debug_assertions)]
                        if _previous != Some(area) {
                            if let Some(path) = &trace {
                                let value: serde_json::Map<String, Value> = bounds
                                    .borrow()
                                    .iter()
                                    .map(|(key, area)| {
                                        (
                                            key.clone(),
                                            json!([
                                                f32::from(area.origin.x),
                                                f32::from(area.origin.y),
                                                f32::from(area.size.width),
                                                f32::from(area.size.height)
                                            ]),
                                        )
                                    })
                                    .collect();
                                let _ = crate::config::private_write(
                                    path,
                                    serde_json::to_string(&value).unwrap().as_bytes(),
                                );
                            }
                        }
                    },
                    |_, _, _, _| {},
                )
                .size_full(),
            )
            .into_any_element()
    }
    fn target_at(
        &self,
        key: &str,
        pointer: Point<Pixels>,
        workspace: Bounds<Pixels>,
    ) -> Option<DropTarget> {
        let map = self.module_bounds.borrow();
        let root = if key == "espaces" {
            workspace
        } else {
            *map.get("main")?
        };
        if !root.contains(&pointer) {
            return None;
        }
        let mut zone = None;
        for candidate in crate::layout::ZONES {
            if key == "espaces" {
                if self.preferences.layout.navigation_position == candidate
                    && map
                        .get("espaces")
                        .is_some_and(|area| area.contains(&pointer))
                {
                    zone = Some(candidate);
                    break;
                }
            } else if self.has_zone(candidate)
                && map
                    .get(&format!("zone-{candidate}"))
                    .is_some_and(|area| area.contains(&pointer))
            {
                zone = Some(candidate);
                break;
            }
        }
        let zone = zone.or_else(|| {
            if pointer.y >= root.bottom() - root.size.height * 0.26 {
                Some("bottom")
            } else if pointer.y < root.top() + root.size.height * 0.26 {
                Some("top")
            } else if pointer.x < root.left() + root.size.width * 0.24 {
                Some("left")
            } else if pointer.x >= root.right() - root.size.width * 0.24 {
                Some("right")
            } else {
                None
            }
        })?;
        let horizontal = crate::layout::horizontal(zone);
        let mut before = None;
        let mut bounds = if key == "espaces" {
            let mut area = root;
            if horizontal {
                area.size.height = px(64.);
                if zone == "bottom" {
                    area.origin.y = root.bottom() - px(64.);
                }
            } else {
                area.size.width = px(64.);
                if zone == "right" {
                    area.origin.x = root.right() - px(64.);
                }
            }
            area
        } else if let Some(area) = map
            .get(&format!("zone-{zone}"))
            .filter(|_| self.has_zone(zone))
        {
            *area
        } else {
            let mut area = root;
            if horizontal {
                area.size.height = px(self
                    .preferences
                    .layout
                    .size(zone)
                    .min(f32::from(root.size.height) * 0.45));
                if zone == "bottom" {
                    area.origin.y = root.bottom() - area.size.height;
                }
            } else {
                area.size.width = px(self
                    .preferences
                    .layout
                    .size(zone)
                    .min(f32::from(root.size.width) * 0.45));
                if zone == "right" {
                    area.origin.x = root.right() - area.size.width;
                }
            }
            area
        };
        if key != "espaces" {
            let cards: Vec<_> = self
                .preferences
                .panels
                .iter()
                .filter(|id| {
                    self.preferences
                        .panel_positions
                        .get(*id)
                        .map(String::as_str)
                        .unwrap_or("right")
                        == zone
                })
                .filter_map(|id| map.get(id).map(|area| (id, area)))
                .collect();
            if let Some((_, area)) = cards
                .iter()
                .find(|(id, area)| id.as_str() == key && area.contains(&pointer))
            {
                before = Some(key.into());
                bounds = **area;
            } else if let Some((id, area)) = cards.iter().find(|(id, area)| {
                id.as_str() != key
                    && if horizontal {
                        pointer.x < area.left() + area.size.width * 0.5
                    } else {
                        pointer.y < area.top() + area.size.height * 0.5
                    }
            }) {
                before = Some((*id).clone());
                bounds = **area;
                if horizontal {
                    bounds.size.width = bounds.size.width * 0.5;
                } else {
                    bounds.size.height = bounds.size.height * 0.5;
                }
            } else if let Some((_, area)) = cards.last() {
                bounds = **area;
                if horizontal {
                    bounds.origin.x += bounds.size.width * 0.5;
                    bounds.size.width = bounds.size.width * 0.5;
                } else {
                    bounds.origin.y += bounds.size.height * 0.5;
                    bounds.size.height = bounds.size.height * 0.5;
                }
            }
        }
        Some(DropTarget {
            zone: zone.into(),
            before,
            bounds,
        })
    }
}
