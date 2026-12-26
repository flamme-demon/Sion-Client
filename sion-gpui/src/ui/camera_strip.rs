//! Strip of the cameras above the chat.
//!
//! A camera is not a share: it has its own 200 px tiles, its name (`camera.you`
//! for the published local track), its icon, and no sound nor share pointer
//! control. The enlargement is a dedicated surface closed by Escape; the system
//! PiP reuses the existing player, which already hides sound and mouse for a
//! `camera:` key.
//!
//! The private preview never appears here: the local key is only admitted when
//! the current attempt is really `Published`, and a remote frame only when its
//! current SID is active. A late picture left in the mailbox is rejected at the
//! insertion (see `receive_voice`).
use super::*;

impl SionApp {
    /// Cameras visible in the strip, local track first then the peers in a
    /// stable order. A camera opened in a PiP or detached leaves the strip like
    /// a share, so as not to show the same stream twice. The catalogue comes
    /// from the engine: a camera without a first picture (or suspended) keeps
    /// its tile and can still be selected.
    pub(super) fn camera_keys(&self) -> Vec<String> {
        self.video_catalog()
            .into_iter()
            .filter(|stream| stream.kind == meeting::MeetingKind::Camera)
            .map(|stream| stream.key)
            .filter(|key| !self.pips.contains_key(key) && !self.popouts.contains_key(key))
            .filter(|key| !self.meeting_owns(key))
            .collect()
    }

    /// Presentation guard, independent of the engine: the unpublished preview
    /// stays private even if a local frame lingered in `videos`.
    pub(super) fn camera_key_admitted(&self, key: &str) -> bool {
        if key == crate::camera::PREVIEW_KEY {
            self.voice.camera_state.published()
        } else {
            self.backend.voice.camera_frame_allowed(key)
        }
    }

    pub(super) fn render_camera_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let keys = self.camera_keys();
        if self.voice.room.is_none() || keys.is_empty() {
            return div().into_any_element();
        }
        let p = self.palette;
        let mut strip = div()
            .id("camera-strip")
            .relative()
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_start()
            .gap(px(8.))
            .px(px(12.))
            .py(px(8.))
            .overflow_x_scroll()
            .child(self.record_scroll_bounds("camera-strip", (12., 8.)));
        for key in keys {
            let frame = self.stream_frame(&key);
            let frame_none = frame.is_none();
            let placeholder = self.stream_placeholder(&key);
            let name = self.camera_display_name(&key);
        let group = SharedString::from(format!("camera-card-{key}"));
        // Glyph tinted directly on the `Icon`: `Icon::new` resolves its colour
        // when it is built and inherits neither the `text_color` nor the
        // `group_hover` of the parent. Translucent dark background + white 16
        // px glyph, whole container hidden at rest and revealed when the tile
        // is hovered.
        let meeting = div()
            .id(SharedString::from(format!("camera-meeting-{key}")))
            .flex()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.outline_variant)
            .bg(rgba(0x000000bb))
            .hover(|style| style.bg(rgba(0x000000ee)))
            .cursor_pointer()
            .on_click(cx.listener({
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    // Detaching imposes no focus, the automatic choice prefers
                    // a screen share.
                    this.act(UiAction::MeetingShow(None), window, cx);
                }
            }))
            .child(self.record_bounds(&format!("camera-meeting-{key}")))
            .child(
                Icon::new(IconName::Float)
                    .size(px(16.))
                    .text_color(rgb(0xffffff)),
            )
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("camera.floatPip")).build(window, cx)
            });
        let pip = div()
            .id(SharedString::from(format!("camera-pip-{key}")))
            .flex()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded(px(8.))
            .border_1()
            .border_color(p.outline_variant)
            .bg(rgba(0x000000bb))
            .hover(|style| style.bg(rgba(0x000000ee)))
            .cursor_pointer()
            .on_click(cx.listener({
                let key = key.clone();
                move |this, _, window, cx| {
                    // The click must not open the enlargement set on the parent
                    // media at the same time.
                    cx.stop_propagation();
                    this.act(UiAction::Pip(key.clone()), window, cx);
                }
            }))
            .child(self.record_bounds(&format!("camera-pip-{key}")))
            .child(
                Icon::new(IconName::NativePip)
                    .size(px(16.))
                    .text_color(rgb(0xffffff)),
            )
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("gpui.ui.pip")).build(window, cx)
            });
        let actions = div()
            .id(SharedString::from(format!("camera-actions-{key}")))
            .absolute()
            .top(px(6.))
            .right(px(6.))
            .flex()
            .items_center()
            .gap(px(4.))
            .opacity(0.)
            .group_hover(group.clone(), |style| style.opacity(1.))
            .child(meeting)
            .child(pip);
            let media = div()
                .id(SharedString::from(format!("camera-media-{key}")))
                .relative()
                .w_full()
                .h(px(113.))
                .overflow_hidden()
                .cursor_pointer()
                .bg(rgb(0x000000))
                .on_click(cx.listener({
                    let key = key.clone();
                    move |this, _, window, cx| {
                        this.act(UiAction::CameraEnlarge(key.clone()), window, cx)
                    }
                }))
                .child(self.record_bounds(&format!("camera-enlarge-{key}")))
                .when_some(frame, |media, frame| {
                    media.child(
                        img(frame)
                            .w_full()
                            .h_full()
                            .object_fit(ObjectFit::Contain),
                    )
                })
                .when(frame_none, |media| {
                    media.child(
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .px(px(6.))
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(placeholder),
                    )
                })
                .child(actions);
            let tile = div()
                .id(SharedString::from(format!("camera-tile-{key}")))
                .group(group)
                .relative()
                .flex_shrink_0()
                .w(px(200.))
                .overflow_hidden()
                .rounded(px(12.))
                .border_1()
                .border_color(p.outline_variant)
                .bg(p.card)
                .flex()
                .flex_col()
                .child(self.record_bounds(&format!("camera-tile-{key}")))
                .child(media)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .px(px(8.))
                        .py(px(5.))
                        .text_size(px(11.))
                        .text_color(p.text)
                        .when(self.preview_mode, |row| {
                            row.child(self.record_bounds(&format!("camera-name-{key}")))
                        })
                        .child(Icon::new(IconName::CameraOn).size(px(13.)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(name),
                        )
                        // ✦ of the published local tile: opens the effects
                        // without restarting the capture nor the track.
                        .when(key == crate::camera::PREVIEW_KEY, |row| {
                            row.child(
                                self.bare_control(
                                    "camera-effects-local",
                                    UiAction::CameraEffectsOpen,
                                    cx,
                                )
                                .size(px(22.))
                                .p_0()
                                .rounded(px(6.))
                                .text_size(px(13.))
                                .text_color(p.accent)
                                .hover(|style| style.bg(p.high))
                                .child("✦")
                                .child(self.record_bounds("camera-effects-local"))
                                .tooltip(|window, cx| {
                                    gpui_component::tooltip::Tooltip::new(t(
                                        "camera.effects.title",
                                    ))
                                    .build(window, cx)
                                }),
                            )
                        }),
                );
            strip = strip.child(tile);
        }
        strip.into_any_element()
    }

    /// Dedicated enlargement of a camera: same name, a PiP and a cross, no
    /// share control. Escape closes it (handled by `CloseOverlay`).
    pub(super) fn render_camera_expanded(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(key) = self.camera_expanded.as_ref() else {
            return div().into_any_element();
        };
        if !self.camera_key_admitted(key) {
            return div().into_any_element();
        }
        let frame = self.stream_frame(key);
        let frame_none = frame.is_none();
        let placeholder = self.stream_placeholder(key);
        let p = self.palette;
        let name = self.camera_display_name(key);
        div()
            .id("camera-expanded-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(16.))
            .bg(rgba(0x000000cc))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.camera_expanded = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("camera-expanded")
                    .relative()
                    .flex()
                    .flex_col()
                    .w(px(1000.))
                    .max_w_full()
                    .max_h_full()
                    .rounded(px(20.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(self.record_bounds("camera-expanded"))
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_between()
                            .gap(px(12.))
                            .px(px(16.))
                            .py(px(10.))
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(Icon::new(IconName::CameraOn).size(px(16.)))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(name),
                                    )
                                    .when(self.preview_mode, |row| {
                                        row.child(self.record_bounds("camera-expanded-name"))
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(
                                        self.bare_control(
                                            SharedString::from(format!(
                                                "camera-expanded-meeting-{key}"
                                            )),
                                            UiAction::MeetingShow(None),
                                            cx,
                                        )
                                        .size(px(32.))
                                        .p_0()
                                        .rounded(px(8.))
                                        .text_color(p.muted)
                                        .hover(|style| style.text_color(p.accent))
                                        .child(
                                            self.record_bounds("camera-expanded-meeting"),
                                        )
                                        .child(Icon::new(IconName::Float).size(px(18.)))
                                        .tooltip(|window, cx| {
                                            gpui_component::tooltip::Tooltip::new(t(
                                                "camera.floatPip",
                                            ))
                                            .build(window, cx)
                                        }),
                                    )
                                    .child(
                                        self.bare_control(
                                            SharedString::from(format!(
                                                "camera-expanded-pip-{key}"
                                            )),
                                            UiAction::Pip(key.clone()),
                                            cx,
                                        )
                                        .size(px(32.))
                                        .p_0()
                                        .rounded(px(8.))
                                        .text_color(p.muted)
                                        .hover(|style| style.text_color(p.accent))
                                        .child(
                                            self.record_bounds("camera-expanded-pip"),
                                        )
                                        .child(Icon::new(IconName::NativePip).size(px(18.)))
                                        .tooltip(|window, cx| {
                                            gpui_component::tooltip::Tooltip::new(t(
                                                "gpui.ui.pip",
                                            ))
                                            .build(window, cx)
                                        }),
                                    )
                                    .child(
                                        self.icon_control(
                                            ("camera-expanded-close", 0u32),
                                            IconName::X,
                                            UiAction::CameraCloseEnlarged,
                                            cx,
                                        )
                                        .relative()
                                        .child(self.record_bounds("camera-expanded-close"))
                                        .tooltip(|window, cx| {
                                            gpui_component::tooltip::Tooltip::new(t("common.close"))
                                                .build(window, cx)
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .bg(rgb(0x000000))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(frame, |media, frame| {
                                media.child(
                                    img(frame)
                                        .w_full()
                                        .h_full()
                                        .object_fit(ObjectFit::Contain),
                                )
                            })
                            .when(frame_none, |media| {
                                media.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(p.muted)
                                        .child(placeholder),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
}
