use super::*;

pub(super) struct ShareGesture {
    origin: Point<Pixels>,
    rect: [f32; 4],
    resize: bool,
}

impl SionApp {
    #[cfg(feature = "native-voice")]
    pub(super) fn render_shares(&self, floating: bool, cx: &mut Context<Self>) -> AnyElement {
        let mut videos = div()
            .size_full()
            .bg(rgb(0x090a10))
            .flex()
            .flex_col()
            .overflow_hidden();
        videos = videos.child(
            div()
                .id("share-handle")
                .flex_shrink_0()
                .h(px(32.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .cursor(if floating {
                    CursorStyle::ClosedHand
                } else {
                    CursorStyle::Arrow
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        if floating {
                            this.share_gesture = Some(ShareGesture {
                                origin: event.position,
                                rect: this.preferences.layout.share_rect,
                                resize: false,
                            });
                            cx.stop_propagation();
                        }
                    }),
                )
                .child(
                    div()
                        .text_color(rgb(0xffffff))
                        .text_size(px(12.))
                        .child(t("gpui.ui.sharing_and_cameras")),
                )
                .child(div().flex_1())
                .child(
                    self.button(
                        "share-dock",
                        if floating {
                            t("gpui.ui.embed")
                        } else {
                            t("gpui.ui.float")
                        },
                        UiAction::LayoutOption(
                            "share-dock",
                            if floating { "inline" } else { "floating" }.into(),
                        ),
                        cx,
                    )
                    .ghost()
                    .xsmall(),
                ),
        );
        let mut frames = div().flex_1().min_h_0().flex().gap_2().p_2();
        for (key, frame) in self.videos.iter().take(4) {
            frames = frames.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .rounded(px(12.))
                    .overflow_hidden()
                    .child(
                        img(frame.clone())
                            .size_full()
                            .object_fit(ObjectFit::Contain),
                    )
                    .child(
                        div()
                            .absolute()
                            .bottom_2()
                            .left_2()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(rgba(0x000000aa))
                            .text_color(rgb(0xffffff))
                            .text_xs()
                            .child(key.clone()),
                    )
                    .child(
                        div().absolute().top_2().right_2().child(
                            self.button(
                                SharedString::from(format!("popout-{key}")),
                                t("gpui.ui.detach"),
                                UiAction::Popout(key.clone()),
                                cx,
                            )
                            .xsmall(),
                        ),
                    ),
            );
        }
        videos.child(frames).into_any_element()
    }

    #[cfg(feature = "native-voice")]
    pub(super) fn floating_share(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let size = window.viewport_size();
        let rect = crate::layout::share_rect(
            self.preferences.layout.share_rect,
            f32::from(size.width) - 24.,
            f32::from(size.height) - 24.,
        );
        self.preferences.layout.share_rect = rect;
        div()
            .absolute()
            .left(px(rect[0] + 12.))
            .top(px(rect[1] + 12.))
            .w(px(rect[2]))
            .h(px(rect[3]))
            .rounded(px(20.))
            .border_1()
            .border_color(self.palette.border)
            .shadow_lg()
            .overflow_hidden()
            .child(self.record_bounds("share-floating"))
            .child(self.render_shares(true, cx))
            .child(
                div()
                    .id("share-size")
                    .absolute()
                    .bottom_0()
                    .right_0()
                    .size(px(20.))
                    .cursor(CursorStyle::ResizeUpLeftDownRight)
                    .text_color(self.palette.accent)
                    .child("◢")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            this.share_gesture = Some(ShareGesture {
                                origin: event.position,
                                rect: this.preferences.layout.share_rect,
                                resize: true,
                            });
                            cx.stop_propagation();
                        }),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn move_share(
        &mut self,
        event: &MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(gesture) = &self.share_gesture else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.share_gesture = None;
            self.persist();
            return;
        }
        let dx = f32::from(event.position.x - gesture.origin.x);
        let dy = f32::from(event.position.y - gesture.origin.y);
        let mut rect = gesture.rect;
        if gesture.resize {
            rect[2] += dx;
            rect[3] += dy;
        } else {
            rect[0] += dx;
            rect[1] += dy;
        }
        let size = window.viewport_size();
        self.preferences.layout.share_rect = crate::layout::share_rect(
            rect,
            f32::from(size.width) - 24.,
            f32::from(size.height) - 24.,
        );
        cx.notify();
    }
}
