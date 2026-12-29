use super::*;
use crate::layout::{self, SidebarMode};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};

pub(super) struct ResizeSession {
    pub key: String,
    pub origin: Point<Pixels>,
    pub base: f32,
}

/// State of the layout gesture and of the focus of its surfaces: grabbed
/// module, current pointer, closing cross to focus and focus given back to the
/// opener. The focus handles are kept by a stable key: a handle created again
/// at each render would lose the focus.
#[derive(Default)]
pub(super) struct DispositionState {
    /// Module being dragged (key of `panels`, or `espaces`).
    pub dragging: Option<String>,
    /// Pointer during the drag, in window coordinates.
    pub pointer: Option<Point<Pixels>>,
    /// Module whose cross must take the focus at the next render.
    pub pending_focus: Option<String>,
    /// Focus given back when the module that held it closes.
    pub return_focus: Option<FocusHandle>,
    /// Last focus snapshot written for the harness.
    #[cfg(debug_assertions)]
    pub focus_snapshot: String,
    focus: RefCell<std::collections::BTreeMap<String, FocusHandle>>,
}

/// Label of an edge in the position list ("Top" and not "At the top").
pub(super) fn zone_label(zone: &str) -> &'static str {
    match zone {
        "left" => t("layout.panelLeft"),
        "right" => t("layout.panelRight"),
        "top" => t("layout.zoneTop"),
        "bottom" => t("layout.panelBottom"),
        _ => t("layout.panelRight"),
    }
}

impl SionApp {
    /// True when the cross of `panel` really holds the focus.
    pub(super) fn panel_close_focused(&self, panel: &str, window: &Window) -> bool {
        self.disposition
            .focus
            .borrow()
            .get(&format!("close-{panel}"))
            .is_some_and(|handle| handle.is_focused(window))
    }

    /// Module whose cross holds the focus: Escape closes it before any other
    /// surface.
    pub(super) fn focused_panel(&self, window: &Window) -> Option<&'static str> {
        let handles = self.disposition.focus.borrow();
        crate::layout::PANELS.into_iter().find(|panel| {
            handles
                .get(&format!("close-{panel}"))
                .is_some_and(|handle| handle.is_focused(window))
        })
    }

    /// Focus trace of the harness (preview mode): layout keys that hold the
    /// focus of the window, and focus given back to the opener.
    #[cfg(debug_assertions)]
    pub(super) fn record_focus(&mut self, window: &Window) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let mut keys: Vec<String> = self
                .disposition
                .focus
                .borrow()
                .iter()
                .filter(|(_, handle)| handle.is_focused(window))
                .map(|(key, _)| key.clone())
                .collect();
            keys.sort();
            let returned = self
                .disposition
                .return_focus
                .as_ref()
                .is_some_and(|handle| handle.is_focused(window));
            let snapshot = json!({
                "focused": keys,
                "return_focused": returned,
                "app_focused": self.focus.is_focused(window),
            })
            .to_string();
            if self.disposition.focus_snapshot != snapshot {
                self.disposition.focus_snapshot = snapshot.clone();
                let _ = crate::config::private_write(
                    &self.backend.directory.join("preview-focus.json"),
                    snapshot.as_bytes(),
                );
            }
        }
    }

    /// Stable focus handle of a layout surface (cross of a module, resizing
    /// handle, handle of the spaces).
    pub(super) fn disposition_focus(&self, key: &str, cx: &mut Context<Self>) -> FocusHandle {
        if let Some(handle) = self.disposition.focus.borrow().get(key) {
            return handle.clone();
        }
        let handle = cx.focus_handle();
        self.disposition
            .focus
            .borrow_mut()
            .insert(key.to_owned(), handle.clone());
        handle
    }
}

impl SionApp {
    pub(super) fn labeled_menu(
        &self,
        id: String,
        label: String,
        items: Vec<(String, UiAction)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let audio_device =
            id.starts_with("audio-device-") || id == "ui-language" || id.starts_with("settings-");
        let view = cx.entity().downgrade();
        Button::new(SharedString::from(id))
            .label(label)
            .ghost()
            .xsmall()
            .h(px(if audio_device { 36. } else { 28. }))
            .w(px(if audio_device { 212. } else { 126. }))
            .rounded(px(if audio_device { 12. } else { 8. }))
            .border(px(if audio_device { 2. } else { 1. }))
            .border_color(self.palette.outline_variant)
            .bg(self.palette.high)
            .text_size(px(if audio_device { 12. } else { 11. }))
            .dropdown_menu(actions_menu(items, view))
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
            .dropdown_menu(actions_menu(items, view))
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
        let label = zone_label(zone);
        let current = zone.to_owned();
        let view = cx.entity().downgrade();
        // Position selector: `surface-container-low` background, radius 6,
        // native chevron, current value displayed, and a separate "Order" group
        // for Before/After.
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
            .px(px(2.))
            .rounded(px(6.))
            .border_1()
            .border_color(self.palette.outline_variant)
            .bg(self.palette.card)
            .text_size(px(10.))
            .font_weight(FontWeight::NORMAL)
            .dropdown_caret(key != "espaces")
            .dropdown_menu(move |mut menu, _, _| {
                for zone in ["left", "right", "top", "bottom"] {
                    let view = view.clone();
                    let key = key.clone();
                    menu = menu.item(
                        PopupMenuItem::new(zone_label(zone))
                            .checked(zone == current)
                            .on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.act(
                                        UiAction::MovePanel(key.clone(), zone.into()),
                                        window,
                                        cx,
                                    )
                                });
                            }),
                    );
                }
                // Before/After have no meaning for the bar of the spaces: it
                // lies on a whole edge, without a neighbour.
                if key != "espaces" {
                    menu = menu.separator().label(t("layout.panelOrder"));
                    for (position, label) in [
                        ("before", t("layout.panelEarlier")),
                        ("after", t("layout.panelLater")),
                    ] {
                        let view = view.clone();
                        let key = key.clone();
                        menu =
                            menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.act(
                                        UiAction::MovePanel(key.clone(), position.into()),
                                        window,
                                        cx,
                                    )
                                });
                            }));
                    }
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
        // Keyboard: arrows of 8 px towards the outside of the panel, Home/End
        // for the limits. From the rail, the anchor is the unfolding threshold,
        // as with the pointer.
        let grow = match side.as_str() {
            "right" => "arrowright",
            "left" => "arrowleft",
            "bottom" => "arrowdown",
            _ => "arrowup",
        };
        let shrink = match side.as_str() {
            "right" => "arrowleft",
            "left" => "arrowright",
            "bottom" => "arrowup",
            _ => "arrowdown",
        };
        let (minimum, maximum) = if key == "sidebar" {
            (72., 400.)
        } else if key == "share" {
            (8., 85.)
        } else if horizontal {
            (100., 520.)
        } else {
            (300., 520.)
        };
        let tooltip_key = if key == "sidebar" {
            "layout.resizeSidebar"
        } else {
            "layout.resizePanel"
        };
        let described = key.clone();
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
            .track_focus(&self.disposition_focus(&format!("resize-{key}"), cx))
            .tab_stop(true)
            .focus(|style| style.bg(self.palette.accent.opacity(0.35)))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(t(tooltip_key)).build(window, cx)
            })
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                let pressed = event.keystroke.key.as_str();
                if !matches!(
                    pressed,
                    "arrowleft" | "arrowright" | "arrowup" | "arrowdown" | "home" | "end"
                ) {
                    return;
                }
                let (base, step) = if described == "sidebar" {
                    (
                        if this.preferences.layout.sidebar_mode == SidebarMode::Rail {
                            189.
                        } else {
                            this.preferences.layout.sidebar_width
                        },
                        8.,
                    )
                } else if described == "share" {
                    (
                        this.preferences.layout.share_height_vh,
                        8. / f32::from(window.viewport_size().height).max(1.) * 100.,
                    )
                } else {
                    (this.preferences.layout.size(&described), 8.)
                };
                let value = if pressed == grow {
                    base + step
                } else if pressed == shrink {
                    base - step
                } else if pressed == "home" {
                    minimum
                } else {
                    maximum
                };
                match described.as_str() {
                    "sidebar" => this.preferences.layout.resize_sidebar(value),
                    "share" => {
                        this.preferences.layout.share_height_vh = value.clamp(8., 85.);
                    }
                    other => this.preferences.layout.set_size(other, value),
                }
                cx.stop_propagation();
                this.persist();
                cx.notify();
            }))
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
        // Focus trace for the harness (preview mode only).
        #[cfg(debug_assertions)]
        self.record_focus(window);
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
            main = main.child({
                let _span = frame_trace::span("nav_top");
                self.render_navigation("top", cx)
            });
        }
        if self.has_zone("top") {
            main = main.child({
                let _span = frame_trace::span("zone_top");
                self.render_zone("top", window, cx)
            });
        }
        let mut conversation = div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .relative()
            .flex()
            .gap(px(12.));
        if width >= layout::NARROW_WIDTH && self.has_zone("left") {
            conversation = conversation.child({
                let _span = frame_trace::span("zone_left");
                self.render_zone("left", window, cx)
            });
        }
        conversation = conversation.child({
            let _span = frame_trace::span("chat");
            self.render_chat_or_library(window, cx)
        });
        if width >= layout::NARROW_WIDTH && self.has_zone("right") {
            conversation = conversation.child({
                let _span = frame_trace::span("zone_right");
                self.render_zone("right", window, cx)
            });
        }
        if width < layout::NARROW_WIDTH {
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
            main = main.child({
                let _span = frame_trace::span("zone_bottom");
                self.render_zone("bottom", window, cx)
            });
        }
        if navigation == "bottom" {
            main = main.child({
                let _span = frame_trace::span("nav_bottom");
                self.render_navigation("bottom", cx)
            });
        }
        let mut row = div().size_full().p(px(12.)).flex().gap(px(12.)).relative();
        if navigation == "left" {
            row = row.child({
                let _span = frame_trace::span("nav_left");
                self.render_navigation("left", cx)
            });
        }
        if side == "left" {
            row = row.child({
                let _span = frame_trace::span("channels");
                self.render_channels(window, cx)
            });
        }
        row = row.child(main);
        if side == "right" {
            row = row.child({
                let _span = frame_trace::span("channels");
                self.render_channels(window, cx)
            });
        }
        if navigation == "right" {
            row = row.child({
                let _span = frame_trace::span("nav_right");
                self.render_navigation("right", cx)
            });
        }
        if !self.share_keys().is_empty() && self.preferences.layout.share_floating {
            row = row.child({
                let _span = frame_trace::span("floating_share");
                self.floating_share(window, cx)
            });
        }
        if !cx.has_active_drag() && self.disposition.dragging.is_some() {
            self.disposition.dragging = None;
            self.disposition.pointer = None;
        }
        row = row
            .child(self.record_bounds("workspace"))
            .on_drag_move(cx.listener(
                |this, event: &DragMoveEvent<panels::DraggedPanel>, _, cx| {
                    let key = event.drag(cx).key.clone();
                    this.disposition.dragging = Some(key.clone());
                    this.disposition.pointer = Some(event.event.position);
                    let target = this.target_at(&key, event.event.position, event.bounds);
                    if this.drop_target != target {
                        this.drop_target = target;
                    }
                    // The card follows the pointer: one render per move.
                    cx.notify();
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
            let origin = self
                .module_bounds
                .borrow()
                .get("workspace")
                .map(|area| area.origin)
                .unwrap_or_else(|| point(px(0.), px(0.)));
            let target = self.drop_target.clone();
            if let Some(target) = &target {
                // The rectangle of the MODULE in its final place (computed width and
                // height), not that of the whole zone.
                let bounds = target.bounds;
                row = row.child(
                    div()
                        .absolute()
                        .left(px(f32::from(bounds.origin.x - origin.x)))
                        .top(px(f32::from(bounds.origin.y - origin.y)))
                        .w(px(f32::from(bounds.size.width).max(1.)))
                        .h(px(f32::from(bounds.size.height).max(1.)))
                        .rounded(px(20.))
                        .border_1()
                        .border_color(self.palette.accent)
                        .bg(self.palette.accent.opacity(0.12))
                        .child(self.record_bounds("drop-preview")),
                );
            }
            if let Some(key) = self.disposition.dragging.clone() {
                let viewport = window.viewport_size();
                let width = 230f32.min(f32::from(viewport.width) - 16.);
                let pointer = self.disposition.pointer.unwrap_or(origin);
                let x = (f32::from(pointer.x) + 18.)
                    .clamp(8., (f32::from(viewport.width) - width - 8.).max(8.));
                let y = (f32::from(pointer.y) + 18.)
                    .clamp(8., (f32::from(viewport.height) - 112.).max(8.));
                let p = self.palette;
                // 230 px card: title, destination, "Release to place".
                let mut card = div()
                    .absolute()
                    .left(px(x - f32::from(origin.x)))
                    .top(px(y - f32::from(origin.y)))
                    .w(px(width))
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .px(px(14.))
                    .py(px(12.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(p.accent)
                    .bg(p.card)
                    .text_color(p.accent)
                    .text_size(px(12.))
                    .shadow_lg()
                    .child(self.record_bounds("drag-card"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::BOLD)
                            .child(div().text_color(p.outline).child("⠿"))
                            .child(panels::panel_title(&key)),
                    )
                    .child(
                        div().child(
                            target
                                .as_ref()
                                .map(|target| zone_label(&target.zone))
                                .unwrap_or_else(|| t("layout.moveToEdge")),
                        ),
                    );
                if target.is_some() {
                    card = card.child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(t("layout.dropPanelHere")),
                    );
                }
                row = row.child(card);
            }
        }
        row.into_any_element()
    }
    fn render_channels(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.preferences.layout.sidebar_mode == SidebarMode::Hidden {
            // The chevron and the radius are reversed following the side of the
            // menu, and the handle is stuck to the edge of the window.
            let right = self.preferences.layout.sidebar_side == "right";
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
                        .tooltip(|window, cx| {
                            gpui_component::tooltip::Tooltip::new(t("layout.showSidebar"))
                                .build(window, cx)
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.act(UiAction::SidebarReveal, window, cx)
                        }))
                        .absolute()
                        .top(relative(0.5))
                        .mt(px(-32.))
                        .when(right, |d| d.right_0().rounded_l(px(8.)))
                        .when(!right, |d| d.left_0().rounded_r(px(8.)))
                        .w(px(6.))
                        .h(px(64.))
                        .border_1()
                        .border_color(self.palette.outline.opacity(0.5))
                        .bg(self.palette.card)
                        .hover(|d| d.w(px(20.)).bg(self.palette.high))
                        .child(if right { "‹" } else { "›" }),
                )
                .into_any_element();
        }
        let compact = self.preferences.layout.sidebar_mode == SidebarMode::Rail
            || f32::from(window.viewport_size().width) < layout::NARROW_WIDTH;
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
    /// A room tile of the compact column: icon, stacked voice participants,
    /// hover that positions the voice bubble.
    fn compact_room(
        &mut self,
        room: &Salon,
        pending: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let mut icon = div().flex().flex_col().items_center().gap(px(4.)).child(
            div()
                .relative()
                .size(px(20.))
                .child(self.channel_icon(room, true, true))
                .when(pending > 0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(-3.))
                            .right(px(-3.))
                            .min_w(px(9.))
                            .h(px(9.))
                            .rounded_full()
                            .bg(p.error),
                    )
                })
                .child(self.record_bounds(&format!("compact-icon-{}", room.id))),
        );
        let occupants = self.voice_people(room);
        if room.has_voice && !occupants.is_empty() {
            icon = icon.child(
                div()
                    .relative()
                    .flex()
                    .justify_center()
                    .child(self.voice_avatar_stack(&occupants, 20., "voice", true))
                    .child(self.record_bounds(&format!("compact-people-{}", room.id))),
            );
        }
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
        // Right click: same menu as in the wide rail.
        .on_mouse_down(
            MouseButton::Right,
            cx.listener({
                let id = room.id.clone();
                move |this, event: &MouseDownEvent, _, cx| {
                    this.open_room_menu(id.clone(), event.position, cx);
                    cx.stop_propagation();
                }
            }),
        )
        .when(
            self.preferences.active_room.as_ref() == Some(&room.id),
            |d| d.bg(p.high),
        )
        .child(icon)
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
        let rooms = self.sidebar_rooms();
        // Fixed header: the "+" stays outside the scroll of the list. The
        // administration room is not pinned there (it opens from the
        // Administration window).
        let unread = self.unread();
        let mut header = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(2.))
            .px(px(6.))
            .pt(px(4.));
        if !dm && space.is_some() {
            header = header.child(
                // A square of the size of a room, with a thin solid border.
                self.compact_add(
                    "compact-browse",
                    UiAction::SpaceBrowse(self.preferences.active_space.clone().unwrap_or_default()),
                    cx,
                ),
            );
        } else if !dm {
            // Home: the "+" opens Discover, the public directory.
            header = header.child(
                self.compact_add("compact-discover", UiAction::Page(Page::Discover), cx)
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("gpui.ui.discover_channels"))
                            .build(window, cx)
                    }),
            );
        }
        for room in rooms {
            list = list.child(self.compact_room(&room, unread.room(&room.id), cx));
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
            .child(header)
            .child(list)
            .child(self.render_account_card(true, cx))
            .into_any_element()
    }
    /// The "+" of the narrow channel column, the size of a room.
    fn compact_add(&self, id: &'static str, action: UiAction, cx: &mut Context<Self>) -> Stateful<Div> {
        self.control(id, action, cx)
            .relative()
            .child(self.record_bounds(id))
            .size(px(44.))
            .my(px(4.))
            .border_1()
            .border_color(self.palette.border)
            .rounded(px(12.))
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(IconName::Plus).size(px(22.)))
    }
    /// Unread badge shared by the direct messages button and the spaces: "99+"
    /// beyond 99. `key` is the trace of the harness for the top right corner of
    /// the element that carries it.
    fn unread_badge(&self, count: usize, key: &str) -> Div {
        let p = self.palette;
        let label: SharedString = if count > 99 {
            "99+".into()
        } else {
            count.to_string().into()
        };
        div()
            .absolute()
            .top(px(-4.))
            .right(px(-4.))
            .min_w(px(16.))
            .h(px(16.))
            .px(px(4.))
            .rounded_full()
            .bg(p.error)
            .text_color(p.on_error)
            .text_size(px(10.))
            .font_weight(FontWeight::SEMIBOLD)
            .flex()
            .items_center()
            .justify_center()
            .child(label)
            .child(self.record_bounds(key))
    }
    fn render_navigation(&mut self, zone: &str, cx: &mut Context<Self>) -> AnyElement {
        let horizontal = layout::horizontal(zone);
        let p = self.palette;
        let hidden = self.preferences.layout.sidebar_mode == SidebarMode::Hidden;
        // Tools: separator, downloads (52 px with the gap), toggle of the
        // column, account and settings when it is hidden, admin.
        let tools_width = (if hidden { 157. } else { 70. })
            + 52.
            + if self.server_admin() { 52. } else { 0. };
        let drag = div()
            .id("move-spaces")
            .w(px(18.))
            .flex_shrink_0()
            .cursor_move()
            .text_size(px(18.))
            .text_color(p.outline)
            .track_focus(&self.disposition_focus("move-spaces", cx))
            .tab_stop(true)
            .focus(|style| style.text_color(p.accent))
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("layout.moveSpaces")).build(window, cx)
            })
            // Arrows: the bar lies on the target edge.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let zone = match event.keystroke.key.as_str() {
                    "arrowleft" => "left",
                    "arrowright" => "right",
                    "arrowup" => "top",
                    "arrowdown" => "bottom",
                    _ => return,
                };
                cx.stop_propagation();
                if this.preferences.layout.navigation_position != zone {
                    this.preferences.layout.navigation_position = zone.into();
                    this.persist();
                    cx.notify();
                }
            }))
            .child("⠿")
            .on_drag(
                panels::DraggedPanel {
                    key: "espaces".into(),
                },
                |panel, _, _, cx| cx.new(|_| panel.clone()),
            );
        let unread = self.unread();
        let dm = self
            .control("direct-messages", UiAction::Space(Some("@dm".into())), cx)
            .relative()
            .size(px(40.))
            .child(self.record_bounds("direct-messages"))
            .rounded_full()
            .bg(p.high)
            .when(
                self.preferences.active_space.as_deref() == Some("@dm"),
                |d| d.bg(p.high),
            )
            .child(Icon::new(IconName::MessageCircle).size(px(24.)))
            // Sum of the unread counts of the direct messages on their button
            // of the rail, invitations and active one left out by `compter`.
            .when(unread.dms > 0, |d| {
                d.child(self.unread_badge(unread.dms, "direct-messages-badge"))
            })
            // Right click on the direct messages category: "Clean the empty
            // conversations".
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.open_room_menu("@dm".into(), event.position, cx);
                    cx.stop_propagation();
                }),
            );
        // Home: the rooms stored in no joined space. The button only exists
        // when there are some; without an active space, it is the selected one.
        // Its badge adds up their unread counts, like that of a space.
        let home = self.has_home_rooms().then(|| {
            let selected = self.preferences.active_space.is_none();
            self.control("home", UiAction::Space(None), cx)
                .relative()
                .size(px(40.))
                .child(self.record_bounds("home"))
                .rounded_full()
                .bg(if selected {
                    p.high.blend(p.accent.opacity(0.12))
                } else {
                    p.high
                })
                .child(Icon::new(IconName::House).size(px(22.)))
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new(t("gpui.home.tooltip")).build(window, cx)
                })
                .when(selected, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(px(-5.))
                            .left(px(12.))
                            .w(px(16.))
                            .h(px(3.))
                            .rounded_full()
                            .bg(p.accent)
                            .child(self.record_bounds("home-selected")),
                    )
                })
                .when(unread.home > 0, |d| {
                    d.child(self.unread_badge(unread.home, "home-badge"))
                })
        });
        // The width reserved on the left (`tools_width`, at least 122 px) holds
        // the handle, the home and the direct messages button.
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
                    .flex()
                    .items_center()
                    .when(horizontal, |d| d.absolute().left(px(30.)).gap(px(12.)))
                    .when(!horizontal, |d| d.flex_col().gap(px(10.)))
                    .children(home)
                    .child(dm),
            );
        // The wave of an invitation overflows by 24 px: the side margin of the
        // bar takes it in, otherwise the horizontal scroll would cut it.
        let invitations = self.rooms.iter().any(|room| room.is_space && room.membership == "invite");
        let mut spaces = div()
            .id("spaces-list")
            .min_w_0()
            .min_h_0()
            .flex_1()
            .flex()
            .items_center()
            .gap(px(12.))
            .when(horizontal, |d| {
                d.justify_center()
                    .overflow_x_scroll()
                    .px(px(if invitations { 26. } else { 4. }))
                    .py(px(6.))
            })
            .when(!horizontal, |d| {
                d.flex_col()
                    .overflow_y_scroll()
                    .when(invitations, |d| d.py(px(26.)))
            });
        let rooms: Vec<_> = self.rooms.iter().filter(|r| r.is_space).cloned().collect();
        let pulse = self.invite_pulsing();
        // The label, the wave and the jump leave the bar, which crops
        // everything that overflows: the invited icon is painted on top, except
        // when a page or a non-deferred window covers the bar.
        let debord = self.dock_uncovered();
        for space in rooms {
            let selected = self.preferences.active_space.as_ref() == Some(&space.id);
            let pending = unread.space(&space.id);
            let image = if space.icon.is_some() {
                self.bare_tile(space.icon.as_deref(), &space.name, 40., true)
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
            let invitation = space.membership == "invite";
            let bouton = self
                .control(
                    SharedString::from(format!("space-{}", space.id)),
                    UiAction::Space(Some(space.id.clone())),
                    cx,
                )
                .relative()
                .size(px(40.))
                .child(self.record_bounds(&format!("space-{}", space.id)))
                .rounded_full()
                .child(image)
                // The "!" alone says nothing: the hover names the invitation,
                // and an accent ring surrounds it as long as it waits.
                .when(invitation, |d| {
                    let texte = t_args(
                        "gpui.spaceInvitationPending",
                        &[("space", space.name.clone())],
                    );
                    let anneau = format!("space-invite-ring-{}", space.id);
                    d.tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(texte.clone()).build(window, cx)
                    })
                    .child(
                        div()
                            .absolute()
                            .top(px(-3.))
                            .left(px(-3.))
                            .size(px(46.))
                            // The probe measures the inside of a border: it
                            // goes in the outer box, the ring inside.
                            .child(self.record_bounds(&anneau))
                            .child(
                                div()
                                    .size_full()
                                    .rounded_full()
                                    .border_3()
                                    .border_color(p.accent),
                            ),
                    )
                })
                // Back to Sion or arriving invitation: a wide wave leaves the
                // ring and fades, at the pace of the bounce.
                .when(invitation && pulse, |d| {
                    d.child(
                        div()
                            .absolute()
                            .rounded_full()
                            .border_3()
                            .border_color(p.accent)
                            .with_animation(
                                SharedString::from(format!("space-invite-pulse-{}", space.id)),
                                Animation::new(INVITE_BEAT)
                                    .repeat()
                                    .with_easing(|t| 1. - (1. - t) * (1. - t)),
                                |onde, delta| {
                                    let marge = 3. + 21. * delta;
                                    onde.top(px(-marge))
                                        .left(px(-marge))
                                        .size(px(40. + 2. * marge))
                                        .opacity(1. - delta)
                                },
                            ),
                    )
                })
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener({
                        let id = space.id.clone();
                        move |this, event: &MouseDownEvent, _, cx| {
                            this.space_menu = Some((id.clone(), event.position));
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }),
                )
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
                .when(pending > 0, |d| {
                    d.child(self.unread_badge(pending, &format!("space-badge-{}", space.id)))
                })
                // Requests to join the space (moderators): badge at the bottom
                // right, which opens the Access tab.
                .when(space.knock_requests > 0, |d| {
                    let id = space.id.clone();
                    let key = format!("space-knock-badge-{}", space.id);
                    let count = space.knock_requests;
                    d.child(
                        div()
                            .id(SharedString::from(key.clone()))
                            .absolute()
                            .bottom(px(-2.))
                            .right(px(-2.))
                            .min_w(px(16.))
                            .h(px(16.))
                            .px(px(3.))
                            .rounded_full()
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .text_size(px(9.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(count.to_string())
                            .child(self.record_bounds(&key))
                            .tooltip(knock_tooltip(count))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_space_dialog(
                                    id.clone(),
                                    spaces::SpaceTab::Access,
                                    window,
                                    cx,
                                );
                            })),
                    )
                })
                // Horizontal bar: the "Invitation" label above the icon tells
                // what is waiting. It follows the bounce.
                .when(invitation && pending == 0 && horizontal, |d| {
                    let key = format!("space-invite-badge-{}", space.id);
                    d.child(
                        div()
                            .absolute()
                            .top(px(-27.))
                            .left(px(-30.))
                            .w(px(100.))
                            .flex()
                            .justify_center()
                            .child(
                                div()
                                    .relative()
                                    .px(px(8.))
                                    .py(px(2.))
                                    .rounded_full()
                                    .bg(p.accent)
                                    .text_color(p.on_accent)
                                    .text_size(px(10.))
                                    .font_weight(FontWeight::BOLD)
                                    .whitespace_nowrap()
                                    .child(t("gpui.spaceInvitationBadge").to_owned())
                                    .child(self.record_bounds(&key)),
                            ),
                    )
                })
                // Vertical bar: the label would cover the icon above, the "!"
                // stays. The invitation comes after the counter: an unread message
                // counts more. Same template as the counter (16 px, top right
                // corner): without a size, the "!" would shrink to a line.
                .when(invitation && pending == 0 && !horizontal, |d| {
                    let key = format!("space-invite-badge-{}", space.id);
                    d.child(
                        div()
                            .absolute()
                            .top(px(-4.))
                            .right(px(-4.))
                            .size(px(16.))
                            .rounded_full()
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .text_size(px(10.))
                            .font_weight(FontWeight::BOLD)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child("!")
                            .child(self.record_bounds(&key)),
                    )
                });
            // During the pulse, the whole icon jumps with its ring and its
            // label: the movement can be seen from the corner of the eye.
            let bouton = if invitation && pulse {
                bouton
                    .with_animation(
                        SharedString::from(format!("space-invite-bounce-{}", space.id)),
                        Animation::new(INVITE_BEAT).repeat(),
                        |bouton, delta| bouton.top(px(-invite_bounce(delta))),
                    )
                    .into_any_element()
            } else {
                bouton.into_any_element()
            };
            spaces = if invitation && debord {
                spaces.child(Debord::new(bouton, px(INVITE_OVERFLOW), horizontal))
            } else {
                spaces.child(bouton)
            };
        }
        spaces = spaces.child(
            self.control(
                "add-space",
                UiAction::AddSpace,
                cx,
            )
            .relative()
            .child(self.record_bounds("add-space"))
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("spaces.add")).build(window, cx)
            })
            .w(px(40.))
            .h(px(40.))
            .rounded(px(16.))
            .border_1()
            .border_dashed()
            .border_color(p.outline)
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(IconName::Plus).size(px(22.))),
        );
        let axis = if horizontal {
            ScrollbarAxis::Horizontal
        } else {
            ScrollbarAxis::Vertical
        };
        // The rail keeps its scroll but without a bar: on a column of icons, it
        // would read as a defect.
        let _ = axis;
        spaces = spaces.track_scroll(&self.scroll_handle("spaces"));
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
            .child(self.render_downloads_button(40., cx))
            .child(
                self.control("sidebar-toggle", UiAction::Sidebar, cx)
                    .relative()
                    .child(self.record_bounds("sidebar-toggle"))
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
        if self.server_admin() {
            tools = tools.child(self.admin_control("rail-admin", 40., cx));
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

/// Geometry probe that can be reused outside a method of `SionApp`: the menus
/// built in a `PopupMenu` entity cannot capture `&self`, but can capture the
/// map and the path of the trace.
const LAYOUT_ANCHORS: &[&str] = &[
    "library-stage",
    "soundboard",
    "memeboard",
    "board-trim-overview",
    "channels",
    "chat",
    "chat-message-list",
    "downloads-button",
    "global-error",
    "header",
    "main",
    "members",
    "profile",
    "settings-default-channel",
    "settings-transcription-card",
    "url",
    "voice-hover-card",
    "voice-reference-progress",
    "workspace",
];

pub(super) fn bounds_probe(
    bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    trace: Option<std::path::PathBuf>,
    key: String,
) -> AnyElement {
    bounds_probe_inset(bounds, trace, key, (0., 0.))
}

/// Measured surfaces, for the checks that drive the preview.
#[cfg(debug_assertions)]
fn write_bounds(path: &std::path::Path, bounds: &HashMap<String, Bounds<Pixels>>) {
    let value: serde_json::Map<String, Value> = bounds
        .iter()
        .map(|(key, area)| {
            let area = [
                f32::from(area.origin.x),
                f32::from(area.origin.y),
                f32::from(area.size.width),
                f32::from(area.size.height),
            ];
            (key.clone(), json!(area))
        })
        .collect();
    let _ = crate::config::private_write(path, serde_json::to_string(&value).unwrap().as_bytes());
}

/// Probe placed `inset` inside (horizontal, vertical inner margin) and that
/// records the whole box, inset added back. For a direct child of a
/// **scrolling** area with an inner margin: GPUI measures the scrollable height
/// on the bounds of the direct children then adds the margin
/// (`vendor/gpui-pre/src/elements/div.rs`, `content_size` then `scroll_max`). A
/// probe over the whole box would therefore count the margin twice and the area
/// would scroll by as much.
pub(super) fn bounds_probe_inset(
    bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    trace: Option<std::path::PathBuf>,
    key: String,
    inset: (f32, f32),
) -> AnyElement {
    #[cfg(not(debug_assertions))]
    let _ = &trace;
    let (inset_x, inset_y) = (px(inset.0), px(inset.1));
    div()
        .absolute()
        .top(inset_y)
        .bottom(inset_y)
        .left(inset_x)
        .right(inset_x)
        .child(
            canvas(
                move |area, window, cx| {
                    let area = Bounds {
                        origin: point(area.origin.x - inset_x, area.origin.y - inset_y),
                        size: size(
                            area.size.width + inset_x * 2.,
                            area.size.height + inset_y * 2.,
                        ),
                    };
                    let anchor = LAYOUT_ANCHORS.contains(&key.as_str());
                    let board = matches!(key.as_str(), "soundboard" | "memeboard");
                    let _previous = bounds.borrow_mut().insert(key, area);
                    // The Account panel, the banners, the hover cards and the
                    // drop-down lists are placed at render from these bounds, so
                    // those of the previous frame. A known anchor that moves
                    // (resized window) asks for one more frame so that they
                    // settle again: without it, GPUI does not draw again and the
                    // Account panel would stay set on the old size, over the
                    // profile line. Only the anchors count: a probe key painted
                    // in two places of a same frame (voice avatar of the rail
                    // and of the list) would alternate endlessly.
                    let first_board = board && _previous.is_none();
                    if first_board || (anchor && _previous.is_some_and(|previous| previous != area))
                    {
                        window.defer(cx, |window, _| window.refresh());
                    }
                    #[cfg(debug_assertions)]
                    if _previous != Some(area)
                        && let Some(path) = &trace {
                            write_bounds(path, &bounds.borrow());
                        }
                },
                |_, _, _, _| {},
            )
            .size_full(),
        )
        .into_any_element()
}

impl SionApp {
    /// Removes a family of volatile keys and writes the trace at once. A closed
    /// surface no longer repaints: without this write, the file would keep its
    /// last bounds and the harness would believe it is still open.
    pub(super) fn forget_preview_bounds(&self, prefix: &str) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let mut bounds = self.module_bounds.borrow_mut();
            let avant = bounds.len();
            bounds.retain(|key, _| !key.starts_with(prefix));
            if bounds.len() != avant {
                write_bounds(&self.backend.directory.join("preview-layout.json"), &bounds);
            }
        }
        #[cfg(not(debug_assertions))]
        let _ = prefix;
    }

    pub(super) fn record_bounds(&self, key: &str) -> AnyElement {
        #[cfg(debug_assertions)]
        let trace = if self.preview_mode {
            Some(self.backend.directory.join("preview-layout.json"))
        } else {
            None
        };
        #[cfg(not(debug_assertions))]
        let trace: Option<std::path::PathBuf> = None;
        bounds_probe(self.module_bounds.clone(), trace, key.to_owned())
    }

    /// [`Self::record_bounds`] for a direct child of a scrolling area with an
    /// inner margin `padding` (horizontal, vertical): same recorded rectangle,
    /// without lengthening the scrollable area (see [`bounds_probe_inset`]).
    pub(super) fn record_scroll_bounds(&self, key: &str, padding: (f32, f32)) -> AnyElement {
        #[cfg(debug_assertions)]
        let trace = if self.preview_mode {
            Some(self.backend.directory.join("preview-layout.json"))
        } else {
            None
        };
        #[cfg(not(debug_assertions))]
        let trace: Option<std::path::PathBuf> = None;
        bounds_probe_inset(self.module_bounds.clone(), trace, key.to_owned(), padding)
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
        let zone_bounds = if key == "espaces" {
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
        if key == "espaces" {
            return Some(DropTarget {
                zone: zone.into(),
                before,
                bounds: zone_bounds,
            });
        }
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
            // On itself, in its zone: the card keeps its place.
            return Some(DropTarget {
                zone: zone.into(),
                before: Some(key.into()),
                bounds: **area,
            });
        }
        if let Some((id, _area)) = cards.iter().find(|(id, area)| {
            id.as_str() != key
                && if horizontal {
                    pointer.x < area.left() + area.size.width * 0.5
                } else {
                    pointer.y < area.top() + area.size.height * 0.5
                }
        }) {
            before = Some((*id).clone());
        }
        // The exact place of the module once dropped (width of the module,
        // share of the zone): it is the rectangle that the preview paints, not
        // the whole zone.
        let order: Vec<String> = self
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
            .cloned()
            .collect();
        let (count, index) = crate::layout::placement_position(&order, key, before.as_deref());
        let slot = crate::layout::placement_rect(
            [
                f32::from(zone_bounds.origin.x),
                f32::from(zone_bounds.origin.y),
                f32::from(zone_bounds.size.width),
                f32::from(zone_bounds.size.height),
            ],
            horizontal,
            count,
            index,
        );
        Some(DropTarget {
            zone: zone.into(),
            before,
            bounds: Bounds {
                origin: point(px(slot[0]), px(slot[1])),
                size: gpui::Size {
                    width: px(slot[2]),
                    height: px(slot[3]),
                },
            },
        })
    }
}

impl SionApp {
    /// Context menu of a space: link of the space (for those who already have
    /// an account), invitation without an account, management and members.
    pub(super) fn render_space_menu(
        &mut self,
        space: &str,
        position: gpui::Point<Pixels>,
        fenetre: gpui::Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let identifiant = space.to_owned();
        // "Members" does not exist for a space that is not joined yet.
        let invitation = self
            .rooms
            .iter()
            .find(|room| room.id == space)
            .map(|room| room.membership == "invite")
            .unwrap_or(false);
        // The menu must fit in the window: near a bottom or right edge, it is
        // brought back inside, 8 px margin.
        let largeur = px(260.);
        let hauteur = px(if invitation { 96. } else { 168. });
        let x = position.x.min(fenetre.width - largeur - px(8.)).max(px(8.));
        let y = position
            .y
            .min(fenetre.height - hauteur - px(8.))
            .max(px(8.));
        let mut menu = div()
            .id("space-menu")
            .absolute()
            .left(x)
            .top(y)
            .w(largeur)
            .p(px(6.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(self.record_bounds("space-menu"));
        let mut entrees = vec![
            (
                "space-share-invite",
                IconName::Send,
                t("spaces.copySpaceLink"),
                UiAction::CopyInvite(identifiant.clone()),
            ),
            // Nothing to manage before joining: the invitation opens.
            if invitation {
                (
                    "space-view-invitation",
                    IconName::UserPlus,
                    t("gpui.spaceViewInvitation"),
                    UiAction::SpaceDialog(identifiant.clone(), "general".into()),
                )
            } else {
                (
                    "space-manage",
                    IconName::Settings,
                    t("spaces.manageSpace"),
                    UiAction::SpaceDialog(identifiant.clone(), "general".into()),
                )
            },
        ];
        if !invitation {
            // The link of the space only serves those who already have an
            // account.
            entrees.push((
                "space-newcomer",
                IconName::UserPlus,
                t("spaces.inviteWithoutAccount"),
                UiAction::SpaceNewcomer(identifiant.clone()),
            ));
            entrees.push((
                "space-members",
                IconName::Users,
                t("spaces.members"),
                UiAction::SpaceDialog(identifiant.clone(), "members".into()),
            ));
        }
        for (cle, icone, libelle, action) in entrees {
            let action_id = identifiant.clone();
            menu = menu.child(
                div()
                    .id(cle)
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .text_color(p.text)
                    .hover(|d| d.bg(p.high).cursor_pointer())
                    .child(self.record_bounds(&format!("space-menu-{cle}")))
                    .child(Icon::new(icone).size(px(16.)).text_color(p.outline))
                    .child(libelle)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            this.space_menu = None;
                            if matches!(action, UiAction::SpaceDialog(_, _) | UiAction::SpaceNewcomer(_))
                                && !invitation
                            {
                                // The window targets this space, not the one
                                // that was active before the right click.
                                this.act(UiAction::Space(Some(action_id.clone())), window, cx);
                            }
                            this.act(action.clone(), window, cx);
                            cx.notify();
                        }),
                    ),
            );
        }
        menu.into_any_element()
    }
}

/// Free height above and below the bar for an invitation: the label (27 px)
/// carried by the jump (14 px), and the wave (24 px).
const INVITE_OVERFLOW: f32 = 48.;

/// Paints its child after the rest of the window, cropped like the bar that
/// contains it in the direction in which it scrolls, but free to overflow by
/// `marge` in the other one (in height for the horizontal bar, on the sides for
/// the vertical rail). `deferred` alone would let it overflow everywhere: an
/// icon scrolled out of sight would be drawn over the neighbouring tools.
struct Debord {
    enfant: Option<AnyElement>,
    marge: Pixels,
    horizontal: bool,
}

impl Debord {
    fn new(enfant: AnyElement, marge: Pixels, horizontal: bool) -> Self {
        Self { enfant: Some(enfant), marge, horizontal }
    }
}

impl Element for Debord {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let enfant = self.enfant.as_mut().expect("Debord sans enfant");
        (enfant.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        _cx: &mut App,
    ) {
        let Some(enfant) = self.enfant.take() else {
            return;
        };
        let barre = window.content_mask().bounds;
        let (x, y) = if self.horizontal {
            (px(0.), self.marge)
        } else {
            (self.marge, px(0.))
        };
        let masque = ContentMask {
            bounds: Bounds::from_corners(
                point(barre.origin.x - x, barre.origin.y - y),
                point(barre.bottom_right().x + x, barre.bottom_right().y + y),
            ),
        };
        let origine = window.element_offset();
        window.defer_draw(enfant, origine, 0, Some(masque));
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}

/// One beat of the pulse of the invitations: a bounce and a wave.
pub(super) const INVITE_BEAT: Duration = Duration::from_millis(1200);

/// Height of the jump of the icon of an invitation, in px, at the time `t` of a
/// beat: a large jump then a small one, and the icon settles.
pub(super) fn invite_bounce(t: f32) -> f32 {
    let bosse = |debut: f32, fin: f32, hauteur: f32| {
        if (debut..=fin).contains(&t) {
            hauteur * ((t - debut) / (fin - debut) * std::f32::consts::PI).sin()
        } else {
            0.
        }
    };
    // `sin(π)` is a hair below zero: the icon does not go under the ground.
    (bosse(0., 0.45, 14.) + bosse(0.45, 0.75, 6.)).max(0.)
}

/// A room offered by "Choose rooms" (MSC2946).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ChooseRoom {
    pub id: String,
    pub name: String,
    pub topic: Option<String>,
    pub avatar_url: Option<String>,
    /// Sub-space: sorted first, without a useful box to tick.
    pub space: bool,
    pub joined: bool,
    /// `content.suggested` of the `m.space.child` link of the parent, never a
    /// field of the child room.
    pub suggested: bool,
    /// `content.via` routing servers of the same link: without them, a
    /// federated room cannot be joined.
    pub via: Vec<String>,
    /// What the window offers from the join rule of the room.
    pub access: RoomAccess,
    /// Open to the members of this space (public, or restricted to this space):
    /// joined at once when entering the space.
    pub common: bool,
}

/// Join rule of a room offered by "Choose rooms".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RoomAccess {
    /// Joined through the selection.
    Open,
    /// `knock`, or `knock_restricted` outside this space: a request.
    OnRequest,
    /// `invite` (or unknown closed rule): only on invitation.
    InviteOnly,
}

/// Join rule of a hierarchy entry (MSC2946: `join_rule` and `allowed_room_ids`
/// are fields of the child room). A missing rule stays open: the server will
/// decide.
pub(super) fn room_access(room: &Value, espace: &str) -> (RoomAccess, bool) {
    let autorise = room
        .get("allowed_room_ids")
        .and_then(Value::as_array)
        .is_some_and(|ids| ids.iter().any(|id| id.as_str() == Some(espace)));
    match room.get("join_rule").and_then(Value::as_str) {
        None => (RoomAccess::Open, false),
        Some("public") => (RoomAccess::Open, true),
        Some("restricted" | "knock_restricted") if autorise => (RoomAccess::Open, true),
        // Restricted to another room or space: the server may admit it, but it
        // does not belong to this one.
        Some("restricted") => (RoomAccess::Open, false),
        Some("knock" | "knock_restricted") => (RoomAccess::OnRequest, false),
        Some(_) => (RoomAccess::InviteOnly, false),
    }
}

/// A membership to ask the engine for, routing servers included.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct JoinRequest {
    pub room: String,
    pub name: String,
    pub via: Vec<String>,
}

/// Sort key equivalent to `localeCompare`: the first level ignores the case and
/// the diacritics, the second one separates two names that only differ by their
/// accents (`École` before `Ecole`).
fn collation_key(nom: &str) -> (String, String) {
    (fold_search(nom), nom.to_lowercase())
}

/// Rooms of the window, in order: spaces, then recommended ones, then name.
///
/// MSC2946: `suggested` and `via` are not fields of the child room, they live
/// in the `children_state` of the parent (`m.space.child`, `state_key` = id of
/// the child). A child without a link, or without a `via` server, is not
/// offered.
pub(super) fn choose_rooms(
    hierarchie: Option<&Value>,
    espace: &str,
    rejoints: &HashSet<String>,
    terme: &str,
) -> Vec<ChooseRoom> {
    let Some(hierarchie) = hierarchie else {
        return Vec::new();
    };
    let Some(rooms) = hierarchie.get("rooms").and_then(Value::as_array) else {
        return Vec::new();
    };
    let racine = rooms
        .iter()
        .find(|room| room.get("room_id").and_then(Value::as_str) == Some(espace));
    let mut liste = Vec::new();
    for lien in racine
        .and_then(|room| room.get("children_state"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if lien.get("type").and_then(Value::as_str) != Some("m.space.child") {
            continue;
        }
        // `via` missing or empty: the room cannot be routed, it is ignored.
        let Some(via) = lien
            .pointer("/content/via")
            .and_then(Value::as_array)
            .map(|via| {
                via.iter()
                    .filter_map(Value::as_str)
                    .filter(|serveur| !serveur.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .filter(|via: &Vec<String>| !via.is_empty())
        else {
            continue;
        };
        let Some(id) = lien.get("state_key").and_then(Value::as_str) else {
            continue;
        };
        if id == espace {
            continue;
        }
        // A link whose target is not in the hierarchy page is ignored (the
        // space may point to a room that cannot be read).
        let Some(room) = rooms
            .iter()
            .find(|room| room.get("room_id").and_then(Value::as_str) == Some(id))
        else {
            continue;
        };
        let name = room
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or(id)
            .to_owned();
        let topic = room
            .get("topic")
            .and_then(Value::as_str)
            .filter(|topic| !topic.trim().is_empty())
            .map(str::to_owned);
        // The search covers the complete name and topic.
        if !terme.is_empty()
            && !format!("{name} {}", topic.as_deref().unwrap_or_default())
                .to_lowercase()
                .contains(terme)
        {
            continue;
        }
        let (access, common) = room_access(room, espace);
        liste.push(ChooseRoom {
            id: id.to_owned(),
            name,
            topic,
            avatar_url: room
                .get("avatar_url")
                .and_then(Value::as_str)
                .map(str::to_owned),
            space: room.get("room_type").and_then(Value::as_str) == Some("m.space"),
            joined: rejoints.contains(id),
            suggested: lien
                .pointer("/content/suggested")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            via,
            access,
            common,
        });
    }
    liste.sort_by(|a, b| {
        b.space
            .cmp(&a.space)
            .then_with(|| b.suggested.cmp(&a.suggested))
            .then_with(|| collation_key(&a.name).cmp(&collation_key(&b.name)))
            .then_with(|| a.id.cmp(&b.id))
    });
    liste
}

/// Memberships to ask for the current selection, with the `via` of the parent
/// link and without the rooms already joined. The order stays that of the
/// displayed list (sub-spaces then recommended ones then name); the sub-spaces
/// are not joined through this window, they are explored.
pub(super) fn selected_join_requests(
    hierarchie: Option<&Value>,
    espace: &str,
    rejoints: &HashSet<String>,
    selection: &HashSet<String>,
) -> Vec<JoinRequest> {
    choose_rooms(hierarchie, espace, rejoints, "")
        .into_iter()
        .filter(|salle| {
            !salle.space
                && !salle.joined
                && salle.access == RoomAccess::Open
                && selection.contains(&salle.id)
        })
        .map(|salle| JoinRequest {
            room: salle.id,
            name: salle.name,
            via: salle.via,
        })
        .collect()
}

#[cfg(any(debug_assertions, test))]
pub(super) fn space_browse_fixture(espace: &str) -> Value {
    let lien = |id: &str, via: Value, suggested: bool| {
        json!({
            "type": "m.space.child",
            "state_key": id,
            "content": { "via": via, "suggested": suggested },
        })
    };
    json!({
        "rooms": [
            {
                "room_id": espace,
                "name": "La communauté",
                "room_type": "m.space",
                "children_state": [
                    lien("!preview-sub:sion.test", json!(["sion.test"]), true),
                    lien("!preview-1:sion.test", json!(["sion.test"]), true),
                    lien("!preview-nouveau:sion.test", json!(["sion.test"]), true),
                    lien("!preview-2:sion.test", json!(["sion.test"]), false),
                    lien("!preview-archive:sion.test", json!(["sion.test"]), false),
                    lien("!preview-novia:sion.test", json!([]), true),
                    lien("!preview-demande:sion.test", json!(["sion.test"]), false),
                    lien("!preview-prive:sion.test", json!(["sion.test"]), false),
                ],
            },
            {
                "room_id": "!preview-sub:sion.test",
                "name": "Sous-espace",
                "topic": "Le coin des projets",
                "room_type": "m.space",
                "avatar_url": Value::Null,
                "children_state": [],
            },
            {
                "room_id": "!preview-1:sion.test",
                "join_rule": "public",
                "name": "Annonces",
                "topic": "Community Space: #ManjaroLinux:matrix.org | Website: https://manjaro.org | Forum: https://forum.manjaro.org",
                "avatar_url": Value::Null,
                "children_state": [],
            },
            {
                "room_id": "!preview-nouveau:sion.test",
                "join_rule": "restricted",
                "allowed_room_ids": [espace],
                "name": "Nouveau salon",
                "topic": "À découvrir",
                "avatar_url": Value::Null,
                "children_state": [],
            },
            {
                "room_id": "!preview-2:sion.test",
                "join_rule": "restricted",
                "allowed_room_ids": [espace],
                "name": "Développement",
                "topic": "Compilation et parité",
                "avatar_url": Value::Null,
                "children_state": [],
            },
            {
                "room_id": "!preview-archive:sion.test",
                "name": "Archive",
                "topic": "Anciens sujets",
                "avatar_url": Value::Null,
                "children_state": [],
            },
            {
                "room_id": "!preview-novia:sion.test",
                "name": "Sans serveur",
                "avatar_url": Value::Null,
                "children_state": [],
            },
            {
                "room_id": "!preview-demande:sion.test",
                "name": "Sur demande",
                "topic": "On y entre sur demande",
                "join_rule": "knock",
                "avatar_url": Value::Null,
                "children_state": [],
            },
            {
                "room_id": "!preview-prive:sion.test",
                "name": "Privé",
                "join_rule": "invite",
                "avatar_url": Value::Null,
                "children_state": [],
            },
            {
                "room_id": "!preview-orphan:sion.test",
                "name": "Orphelin",
                "avatar_url": Value::Null,
                "children_state": [],
            },
        ],
    })
}

impl SionApp {
    /// "Choose rooms": hierarchy of the space, search, multiple selection and
    /// grouped joining.
    pub(super) fn render_choose_rooms(
        &mut self,
        space: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        // A hierarchy already loaded for another space is useless: throw it
        // away, otherwise the window shows the rooms of the previous space.
        if self
            .space_rooms
            .as_ref()
            .is_some_and(|(connu, _)| connu != space)
        {
            self.space_rooms = None;
            self.space_pending = false;
            self.space_request = None;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode && self.space_rooms.is_none() {
            self.space_rooms = Some((space.to_owned(), space_browse_fixture(space)));
        }
        if self.space_rooms.is_none() && !self.space_pending {
            // The request goes through the channel of the backend: it must run
            // on its Tokio runtime. Calling it from the GPUI executor makes
            // reqwest panic ("no reactor running").
            let id = self.next_request();
            self.space_pending = true;
            self.space_request = Some((id, space.to_owned()));
            self.backend.dispatch(Action::Query {
                id,
                kind: Query::SpaceHierarchy,
                room: space.to_owned(),
                term: String::new(),
            });
        }
        let terme = self.space_search.read(cx).value().trim().to_lowercase();
        if let Some((connu, _)) = &self.space_rooms
            && connu != space {
                return div().into_any_element();
            }
        // `suggested` and `via` live in the `children_state` of the parent:
        // `choose_rooms`, tested below, reads and sorts them.
        let mut rejoints: HashSet<String> = self
            .rooms
            .iter()
            .filter(|room| room.membership != "invite")
            .map(|room| room.id.clone())
            .collect();
        // The successful memberships of the window count at once, before the
        // synchronisation has filled `rooms`: the list says "Already joined".
        rejoints.extend(self.space_joined_rooms.iter().cloned());
        let salons = choose_rooms(
            self.space_rooms.as_ref().map(|(_, valeur)| valeur),
            space,
            &rejoints,
            &terme,
        );
        let mut liste = div()
            .id("choose-rooms")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pt(px(14.))
            .flex()
            .flex_col()
            .gap(px(6.));
        if self.space_pending {
            liste = liste.child(
                div()
                    .p(px(16.))
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(t("gpui.ui.choose_rooms_loading")),
            );
        }
        for salle in &salons {
            let id = salle.id.as_str();
            let rejoint = salle.joined;
            // Only an open room can be ticked: on request or on invitation,
            // joining would fail.
            let selectionnable = !rejoint && salle.access == RoomAccess::Open;
            let choisi = selectionnable && self.space_selection.contains(id);
            let cle = salle.id.clone();
            let avatar = salle
                .avatar_url
                .as_deref()
                .and_then(|url| self.backend.media_url(url));
            let mut colonne = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(p.text)
                        .text_ellipsis()
                        .child(salle.name.clone()),
                );
            // Complete topic, only shortened by the ellipsis of its line.
            if let Some(topic) = &salle.topic {
                colonne = colonne.child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .text_ellipsis()
                        .child(topic.clone()),
                );
            }
            let mut ligne = div()
                .id(SharedString::from(format!("choose-{id}")))
                .relative()
                .mx(px(20.))
                .flex()
                .items_center()
                .gap(px(12.))
                .px(px(12.))
                .py(px(12.))
                .rounded(px(12.))
                .child(self.record_bounds(&format!("choose-room-{id}")))
                .bg(if choisi {
                    // color-mix(in srgb, primary 12%, surface-container-high)
                    let a: gpui::Rgba = p.accent.into();
                    let h: gpui::Rgba = p.high.into();
                    gpui::Rgba {
                        r: 0.12 * a.r + 0.88 * h.r,
                        g: 0.12 * a.g + 0.88 * h.g,
                        b: 0.12 * a.b + 0.88 * h.b,
                        a: 1.0,
                    }
                    .into()
                } else {
                    p.high
                })
                .when(selectionnable, |d| d.hover(|d| d.bg(p.highest).cursor_pointer()))
                .when(selectionnable, |d| {
                    d.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            if this.space_join_pending {
                                return;
                            }
                            if !this.space_selection.insert(cle.clone()) {
                                this.space_selection.remove(&cle);
                            }
                            cx.notify();
                        }),
                    )
                })
                // Square 20 px box, radius 6 px.
                .child(
                    div()
                        .flex_shrink_0()
                        .size(px(20.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(if choisi || rejoint {
                            p.accent
                        } else {
                            p.outline_variant
                        })
                        .bg(if choisi || rejoint { p.accent } else { p.high })
                        .when(rejoint, |d| d.opacity(0.5))
                        .when(!rejoint && !selectionnable, |d| d.opacity(0.35))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(choisi || rejoint, |d| {
                            d.child(
                                Icon::new(IconName::Check)
                                    .size(px(13.))
                                    .text_color(p.on_accent),
                            )
                        }),
                )
                // 36 px avatar, radius 10 px, accent/15 background.
                .child({
                    let url = avatar.as_deref();
                    let icone = if salle.space {
                        IconName::Users
                    } else {
                        IconName::Hash
                    };
                    let mut av = self.logo_frame(36.);
                    if let Some(url) = url {
                        av = av.child(self.watch_image(url, 64));
                        if let Some(image) = self.images.get(url) {
                            av.child(
                                img(image.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Cover)
                                    .rounded(px(10.)),
                            )
                            .into_any_element()
                        } else {
                            av.child(Icon::new(icone).size(px(20.)))
                                .into_any_element()
                        }
                    } else {
                        av.child(Icon::new(icone).size(px(20.)))
                            .into_any_element()
                    }
                })
                .child(colonne);
            // "Already joined", otherwise "Recommended", only on a room: a
            // sub-space shows "Explore ›" instead.
            if !salle.space {
                if rejoint {
                    ligne = ligne.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(self.record_bounds(&format!("choose-joined-{id}")))
                            .child(t("spaces.alreadyJoined")),
                    );
                } else if salle.access == RoomAccess::OnRequest {
                    let envoi = self.space_knock_requests.values().any(|salon| salon == id);
                    let envoyee = self.preferences.knocked.iter().any(|salon| salon == id);
                    let libelle = if envoi {
                        t("common.sending")
                    } else if envoyee {
                        t("bienvenue.asked")
                    } else {
                        t("gpui.access.knock")
                    };
                    let bouton = self.directory_row_button(
                        format!("choose-knock-{id}"),
                        libelle,
                        !envoi && !envoyee,
                        cx,
                    );
                    let cible = (salle.id.clone(), salle.via.clone());
                    ligne = ligne.child(if envoi || envoyee {
                        bouton
                    } else {
                        bouton.on_click(cx.listener(move |this, _, _, cx| {
                            this.browse_knock(cible.0.clone(), cible.1.clone(), cx);
                        }))
                    });
                } else if salle.access == RoomAccess::InviteOnly {
                    ligne = ligne.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(self.record_bounds(&format!("choose-invite-only-{id}")))
                            .child(t("channels.accessInvite")),
                    );
                } else if salle.suggested {
                    ligne = ligne.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(p.accent)
                            .child(self.record_bounds(&format!("choose-suggested-{id}")))
                            .child(t("gpui.ui.recommended")),
                    );
                }
            }
            liste = liste.child(ligne);
        }
        let choisis: Vec<String> = self
            .space_selection
            .iter()
            .filter(|id| !rejoints.contains(*id))
            .cloned()
            .collect();
        div()
            .size_full()
            .flex()
            .flex_col()
            // Help text, then search field: the title and the space subtitle
            // are already in the bar of the dialog (mod.rs).
            .child(
                div()
                    .px(px(20.))
                    .pt(px(16.))
                    .pb(px(0.))
                    .text_size(px(12.))
                    .line_height(relative(1.6))
                    .text_color(p.muted)
                    .child(t("gpui.ui.choose_rooms_help")),
            )
            .child(
                div()
                    .px(px(20.))
                    .pt(px(14.))
                    .pb(px(14.))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(t("gpui.ui.search_channel")),
                    )
                    .child(Input::new(&self.space_search).large()),
            )
            // Joining errors, one line per room.
            .when_some(self.space_join_error.clone(), |d, erreur| {
                d.child(
                    div()
                        .id("choose-join-error")
                        .mx(px(20.))
                        .mb(px(8.))
                        .p(px(10.))
                        .rounded(px(10.))
                        .bg(p.error.opacity(0.1))
                        .text_color(p.error)
                        .text_size(px(11.))
                        .line_height(relative(1.5))
                        .child(self.record_bounds("choose-join-error"))
                        .child(erreur),
                )
            })
            .child(liste)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .mx(px(20.))
                    .pt(px(14.))
                    .pb(px(14.))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(t_args(
                                "gpui.ui.rooms_selected",
                                &[("count", choisis.len().to_string())],
                            )),
                    )
                    .child(
                        self.button(
                            "choose-done",
                            t("common.done"),
                            UiAction::CloseSpaceDialog,
                            cx,
                        )
                        .ghost()
                        .with_size(gpui_component::Size::Medium),
                    )
                    .child(
                        div()
                            .relative()
                            .child(self.record_bounds("choose-join"))
                            .child(
                                self.button(
                                    "choose-join",
                                    t("gpui.ui.join_selection"),
                                    UiAction::JoinSelected,
                                    cx,
                                )
                                .primary()
                                .large()
                                .disabled(choisis.is_empty() || self.space_join_pending),
                            ),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{choose_rooms, invite_bounce, selected_join_requests, space_browse_fixture, JoinRequest};
    use serde_json::{Value, json};
    use std::collections::HashSet;

    #[test]
    fn le_rebond_part_du_sol_et_s_y_repose() {
        assert_eq!(invite_bounce(0.), 0.);
        assert!(invite_bounce(0.8).abs() < f32::EPSILON && invite_bounce(1.).abs() < f32::EPSILON);
        // Large jump of about 14 px, then a small one, never going down.
        let pic = (0..=100).map(|i| invite_bounce(i as f32 / 100.)).fold(0., f32::max);
        assert!((13.5..=14.).contains(&pic), "{pic}");
        assert!((0..=100).all(|i| invite_bounce(i as f32 / 100.) >= 0.));
        assert!((invite_bounce(0.6) - 6.).abs() < 0.2);
    }

    fn rejoints(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    fn ids(salons: &[super::ChooseRoom]) -> Vec<&str> {
        salons.iter().map(|salle| salle.id.as_str()).collect()
    }

    #[test]
    fn le_suggested_vient_du_lien_du_parent_pas_du_salon_enfant() {
        // MSC2946: `suggested` is in the content of the m.space.child of the
        // parent. A `suggested` field on the child room (wrong form) must count
        // neither one way nor the other.
        let hierarchie = json!({
            "rooms": [
                {
                    "room_id": "!espace:test",
                    "room_type": "m.space",
                    "children_state": [
                        {"type": "m.space.child", "state_key": "!lien:test",
                         "content": {"via": ["test"], "suggested": true}},
                        {"type": "m.space.child", "state_key": "!faux:test",
                         "content": {"via": ["test"], "suggested": false}},
                        {"type": "m.room.power_levels", "state_key": "",
                         "content": {"suggested": true}},
                    ],
                },
                {"room_id": "!lien:test", "name": "Lien", "suggested": false},
                {"room_id": "!faux:test", "name": "Faux", "suggested": true},
            ],
        });
        let salons = choose_rooms(Some(&hierarchie), "!espace:test", &rejoints(&[]), "");
        assert_eq!(ids(&salons), ["!lien:test", "!faux:test"]);
        assert!(salons[0].suggested, "le lien du parent recommande le salon");
        assert!(!salons[1].suggested, "le champ du salon enfant est ignoré");
    }

    #[test]
    fn les_enfants_sans_lien_ou_sans_via_sont_ecartes() {
        let hierarchie = json!({
            "rooms": [
                {
                    "room_id": "!espace:test",
                    "children_state": [
                        {"type": "m.space.child", "state_key": "!ok:test",
                         "content": {"via": ["test"]}},
                        {"type": "m.space.child", "state_key": "!vide:test",
                         "content": {"via": [], "suggested": true}},
                        {"type": "m.space.child", "state_key": "!sansvia:test",
                         "content": {"suggested": true}},
                    ],
                },
                {"room_id": "!ok:test", "name": "Ok"},
                {"room_id": "!vide:test", "name": "Via vide"},
                {"room_id": "!sansvia:test", "name": "Sans via"},
                {"room_id": "!orphelin:test", "name": "Jamais listé"},
            ],
        });
        let salons = choose_rooms(Some(&hierarchie), "!espace:test", &rejoints(&[]), "");
        assert_eq!(ids(&salons), ["!ok:test"]);
    }

    #[test]
    fn l_ordre_suit_espaces_puis_recommandes_puis_nom() {
        let hierarchie = space_browse_fixture("!preview-space:sion.test");
        let salons = choose_rooms(
            Some(&hierarchie),
            "!preview-space:sion.test",
            &rejoints(&["!preview-1:sion.test", "!preview-2:sion.test"]),
            "",
        );
        assert_eq!(
            ids(&salons),
            [
                "!preview-sub:sion.test",
                "!preview-1:sion.test",
                "!preview-nouveau:sion.test",
                "!preview-archive:sion.test",
                "!preview-2:sion.test",
                "!preview-prive:sion.test",
                "!preview-demande:sion.test",
            ],
            "sous-espace, puis recommandés, puis alphabétique"
        );
        assert!(salons[0].space);
        assert!(salons[1].joined && salons[1].suggested);
        assert!(!salons[2].joined && salons[2].suggested);
        assert!(!salons[3].suggested);
        // "Sans serveur" (empty via) and "Orphelin" (no link) are gone.
        assert!(!salons.iter().any(|salle| salle.name == "Sans serveur"));
        assert!(!salons.iter().any(|salle| salle.name == "Orphelin"));
    }

    #[test]
    fn le_tri_ignore_la_casse_et_les_accents() {
        let hierarchie = json!({
            "rooms": [
                {"room_id": "!espace:test", "children_state": [
                    {"type": "m.space.child", "state_key": "!e:test", "content": {"via": ["test"]}},
                    {"type": "m.space.child", "state_key": "!b:test", "content": {"via": ["test"]}},
                    {"type": "m.space.child", "state_key": "!a:test", "content": {"via": ["test"]}},
                ]},
                {"room_id": "!e:test", "name": "école"},
                {"room_id": "!b:test", "name": "Banane"},
                {"room_id": "!a:test", "name": "abricot"},
            ],
        });
        let salons = choose_rooms(Some(&hierarchie), "!espace:test", &rejoints(&[]), "");
        // localeCompare: "abricot" < "Banane" < "école" (folded accents).
        assert_eq!(ids(&salons), ["!a:test", "!b:test", "!e:test"]);
    }

    #[test]
    fn la_recherche_porte_sur_le_sujet_complet_et_le_sujet_n_est_pas_coupe() {
        let hierarchie = space_browse_fixture("!preview-space:sion.test");
        let sujet = "Community Space: #ManjaroLinux:matrix.org | Website: https://manjaro.org | Forum: https://forum.manjaro.org";
        assert!(sujet.chars().count() > 60);
        let salons = choose_rooms(
            Some(&hierarchie),
            "!preview-space:sion.test",
            &rejoints(&[]),
            "forum.manjaro",
        );
        assert_eq!(ids(&salons), ["!preview-1:sion.test"]);
        assert_eq!(salons[0].topic.as_deref(), Some(sujet));
        // The term looked for beyond the 60th character must still find the room.
        let salons = choose_rooms(
            Some(&hierarchie),
            "!preview-space:sion.test",
            &rejoints(&[]),
            "https://forum.manjaro.org",
        );
        assert_eq!(ids(&salons), ["!preview-1:sion.test"]);
    }

    #[test]
    fn une_hierarchie_absente_ou_inconnue_ne_propose_rien() {
        assert!(choose_rooms(None, "!espace:test", &rejoints(&[]), "").is_empty());
        let autre = json!({"rooms": [{"room_id": "!autre:test", "children_state": [
            {"type": "m.space.child", "state_key": "!x:test", "content": {"via": ["test"]}}
        ]}]});
        assert!(choose_rooms(Some(&autre), "!espace:test", &rejoints(&[]), "").is_empty());
    }

    #[test]
    fn les_requetes_de_join_transmettent_le_via_du_lien_parent() {
        let hierarchie = json!({
            "rooms": [
                {
                    "room_id": "!espace:test",
                    "children_state": [
                        {"type": "m.space.child", "state_key": "!a:test",
                         "content": {"via": ["a.test", "b.test"], "suggested": true}},
                        {"type": "m.space.child", "state_key": "!b:test",
                         "content": {"via": ["b.test"]}},
                        {"type": "m.space.child", "state_key": "!sans:test",
                         "content": {"via": []}},
                    ],
                },
                {"room_id": "!a:test", "name": "A"},
                {"room_id": "!b:test", "name": "B"},
                {"room_id": "!sans:test", "name": "Sans via"},
            ],
        });
        let selection = rejoints(&["!a:test", "!b:test", "!sans:test"]);
        let demandes = selected_join_requests(
            Some(&hierarchie),
            "!espace:test",
            &rejoints(&[]),
            &selection,
        );
        assert_eq!(
            demandes,
            vec![
                JoinRequest {
                    room: "!a:test".into(),
                    name: "A".into(),
                    via: vec!["a.test".into(), "b.test".into()],
                },
                JoinRequest {
                    room: "!b:test".into(),
                    name: "B".into(),
                    via: vec!["b.test".into()],
                },
            ],
            "via du lien parent, serveurs dans l'ordre, salon sans via écarté"
        );
    }

    #[test]
    fn la_selection_ne_rejoint_ni_un_salon_deja_rejoint_ni_un_sous_espace() {
        let hierarchie = space_browse_fixture("!preview-space:sion.test");
        let selection = rejoints(&[
            "!preview-nouveau:sion.test",
            "!preview-1:sion.test",
            "!preview-sub:sion.test",
        ]);
        let demandes = selected_join_requests(
            Some(&hierarchie),
            "!preview-space:sion.test",
            &rejoints(&["!preview-1:sion.test"]),
            &selection,
        );
        assert_eq!(
            demandes,
            vec![JoinRequest {
                room: "!preview-nouveau:sion.test".into(),
                name: "Nouveau salon".into(),
                via: vec!["sion.test".into()],
            }]
        );
    }

    #[test]
    fn la_fixture_couvre_les_cas_du_verificateur() {
        let fixture = space_browse_fixture("!preview-space:sion.test");
        let rooms: &Vec<Value> = fixture["rooms"].as_array().unwrap();
        let racine = rooms
            .iter()
            .find(|room| room["room_id"] == "!preview-space:sion.test")
            .unwrap();
        let liens = racine["children_state"].as_array().unwrap();
        assert_eq!(liens.len(), 8);
        // A room on request and a private room, for the labels of the rule.
        let regle = |id: &str| {
            rooms
                .iter()
                .find(|room| room["room_id"] == id)
                .and_then(|room| room["join_rule"].as_str())
        };
        assert_eq!(regle("!preview-demande:sion.test"), Some("knock"));
        assert_eq!(regle("!preview-prive:sion.test"), Some("invite"));
        assert!(liens.iter().any(|lien| lien["content"]["via"]
            .as_array()
            .unwrap()
            .is_empty()));
        // The "Orphelin" room exists in the answer but is not linked.
        assert!(rooms
            .iter()
            .any(|room| room["room_id"] == "!preview-orphan:sion.test"));
    }
}
