use super::*;
use crate::layout::{self, SidebarMode};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};

pub(super) struct ResizeSession {
    pub key: String,
    pub origin: Point<Pixels>,
    pub base: f32,
}

impl SionApp {
    pub(super) fn action_menu(
        &self,
        id: &str,
        items: Vec<(String, UiAction)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity().downgrade();
        Button::new(SharedString::from(id.to_owned()))
            .icon(IconName::Ellipsis)
            .ghost()
            .xsmall()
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
            "left" => "Gauche",
            "top" => "Haut",
            "bottom" => "Bas",
            _ => "Droite",
        };
        let view = cx.entity().downgrade();
        Button::new(SharedString::from(format!("position-{key}")))
            .label(if key == "espaces" {
                "⌄".to_owned()
            } else {
                format!("{label} ⌄")
            })
            .ghost()
            .xsmall()
            .dropdown_menu(move |mut menu, _, _| {
                for (zone, label) in [
                    ("left", "À gauche"),
                    ("right", "À droite"),
                    ("top", "En haut"),
                    ("bottom", "En bas"),
                    ("before", "Avant"),
                    ("after", "Après"),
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
        let mode = &self.preferences.layout.sidebar_mode;
        if *mode == SidebarMode::Hidden {
            return div()
                .w(px(8.))
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .child(
                    self.button("reveal-sidebar", "›", UiAction::SidebarReveal, cx)
                        .ghost()
                        .w(px(8.))
                        .h(px(64.)),
                )
                .into_any_element();
        }
        let compact = *mode == SidebarMode::Rail || f32::from(window.viewport_size().width) < 850.;
        let side = if self.preferences.layout.sidebar_side == "left" {
            "right"
        } else {
            "left"
        };
        let handle = self.resize_handle("sidebar", side, cx);
        let body = if compact {
            self.render_compact_channels(cx)
        } else {
            self.render_sidebar(window, cx)
        };
        div()
            .relative()
            .flex_shrink_0()
            .w(px(if compact {
                72.
            } else {
                self.preferences.layout.sidebar_width
            }))
            .h_full()
            .child(body)
            .child(handle)
            .into_any_element()
    }
    fn render_compact_channels(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut column = div()
            .id("compact-channels")
            .size_full()
            .rounded(px(20.))
            .border_1()
            .border_color(self.palette.border)
            .bg(self.palette.surface)
            .p_2()
            .flex()
            .flex_col()
            .items_center()
            .gap_3();
        column = column.child(self.icon_button(
            "expand-channels",
            IconName::PanelLeft,
            UiAction::SidebarFull,
            cx,
        ));
        let space = self
            .preferences
            .active_space
            .as_ref()
            .and_then(|id| self.rooms.iter().find(|room| &room.id == id));
        for room in self.rooms.iter().filter(|room| {
            !room.is_space
                && !room.is_soundboard
                && room.membership == "join"
                && space.is_none_or(|space| space.space_children.contains(&room.id))
        }) {
            column = column.child(
                self.button(
                    SharedString::from(format!("compact-{}", room.id)),
                    if room.has_voice {
                        "◖".into()
                    } else {
                        room.name.chars().take(2).collect::<String>()
                    },
                    UiAction::Room(room.id.clone()),
                    cx,
                )
                .ghost()
                .w(px(48.))
                .h(px(42.))
                .selected(self.preferences.active_room.as_ref() == Some(&room.id)),
            );
        }
        column
            .child(div().flex_1())
            .child(self.icon_button(
                "compact-profile",
                IconName::Users,
                UiAction::Page(Page::Profile),
                cx,
            ))
            .child(self.icon_button(
                "compact-settings",
                IconName::Settings,
                UiAction::Page(Page::Appearance),
                cx,
            ))
            .into_any_element()
    }
    fn render_navigation(&mut self, zone: &str, cx: &mut Context<Self>) -> AnyElement {
        let horizontal = layout::horizontal(zone);
        let p = self.palette;
        let mut nav = div()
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
            .p_2()
            .when(horizontal, |d| d.w_full().h(px(64.)))
            .when(!horizontal, |d| d.w(px(64.)).h_full().flex_col());
        nav = nav.child(
            div()
                .id("move-spaces")
                .cursor_move()
                .text_color(p.outline)
                .child("⠿")
                .on_drag(
                    panels::DraggedPanel {
                        key: "espaces".into(),
                        title: "Espaces".into(),
                    },
                    |panel, _, _, cx| cx.new(|_| panel.clone()),
                ),
        );
        nav = nav.child(
            self.icon_button(
                "direct-messages",
                IconName::MessageCircle,
                UiAction::Space(Some("@dm".into())),
                cx,
            )
            .w(px(40.))
            .h(px(40.)),
        );
        let mut spaces = div()
            .id("spaces-list")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .gap(px(12.))
            .items_center()
            .when(horizontal, |d| d.justify_center().overflow_x_scroll())
            .when(!horizontal, |d| d.flex_col().overflow_y_scroll());
        for space in self
            .rooms
            .iter()
            .filter(|room| room.is_space && room.membership == "join")
        {
            spaces = spaces.child(
                self.button(
                    SharedString::from(format!("space-{}", space.id)),
                    space.name.chars().take(2).collect::<String>(),
                    UiAction::Space(Some(space.id.clone())),
                    cx,
                )
                .ghost()
                .w(px(40.))
                .h(px(40.))
                .rounded_full()
                .font_family("Outfit")
                .text_color(p.accent)
                .bg(
                    if self.preferences.active_space.as_ref() == Some(&space.id) {
                        p.accent_container
                    } else {
                        p.high
                    },
                ),
            );
        }
        spaces = spaces.child(
            self.icon_button(
                "add-space",
                IconName::Plus,
                UiAction::Form(FormKind::CreateSpace, String::new()),
                cx,
            )
            .w(px(40.))
            .h(px(40.)),
        );
        nav = nav
            .child(spaces)
            .child(self.layout_menu("espaces", cx))
            .child(
                self.icon_button("sidebar-toggle", IconName::PanelLeft, UiAction::Sidebar, cx)
                    .w(px(40.))
                    .h(px(40.)),
            )
            .child(
                self.icon_button("all-spaces", IconName::House, UiAction::Space(None), cx)
                    .w(px(40.))
                    .h(px(40.)),
            )
            .child(
                self.icon_button(
                    "settings",
                    IconName::Settings,
                    UiAction::Page(Page::Appearance),
                    cx,
                )
                .w(px(40.))
                .h(px(40.)),
            );
        nav.child(self.record_bounds("espaces")).into_any_element()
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
