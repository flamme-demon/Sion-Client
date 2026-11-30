use super::*;

impl SionApp {
    pub(super) fn queue_voice_hover(
        &mut self,
        target: Option<(String, Bounds<Pixels>)>,
        cx: &mut Context<Self>,
    ) {
        if target.is_none() && self.hover_closing {
            return;
        }
        self.hover_epoch += 1;
        self.hover_closing = target.is_none();
        let epoch = self.hover_epoch;
        if target.as_ref().is_some_and(|(id, _)| {
            self.hovered_voice
                .as_ref()
                .is_some_and(|(old, _)| old == id)
        }) {
            return;
        }
        let delay = if target.is_some() { 140 } else { 240 };
        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.hover_epoch == epoch {
                    this.hover_closing = false;
                    if target.is_none() && this.member_menu.is_some() {
                        return;
                    }
                    if target.is_none()
                        && this
                            .module_bounds
                            .borrow()
                            .get("voice-hover-card")
                            .is_some_and(|bounds| bounds.contains(&this.hover_pointer))
                    {
                        return;
                    }
                    this.hovered_voice = target;
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn update_hover_pointer(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.hover_pointer = position;
        if self.hovered_voice.is_none() {
            return;
        }
        let inside = self
            .module_bounds
            .borrow()
            .get("voice-hover-card")
            .is_some_and(|bounds| bounds.contains(&position));
        if inside {
            if self.hover_closing {
                self.hover_epoch += 1;
                self.hover_closing = false;
            }
        } else if !self
            .module_bounds
            .borrow()
            .get("channels")
            .is_some_and(|bounds| bounds.contains(&position))
        {
            self.queue_voice_hover(None, cx);
        }
    }
    pub(super) fn render_voice_hover(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((id, anchor)) = self.hovered_voice.clone() else {
            return div().into_any_element();
        };
        if self.preferences.layout.sidebar_mode != crate::layout::SidebarMode::Rail
            && f32::from(window.viewport_size().width) >= 850.
        {
            return div().into_any_element();
        }
        let Some(room) = self
            .rooms
            .iter()
            .find(|r| r.id == id && r.has_voice)
            .cloned()
        else {
            return div().into_any_element();
        };
        let people = self.voice_people(&room);
        if people.is_empty() {
            return div().into_any_element();
        }
        let p = self.palette;
        let width = 250.;
        let left = if self.preferences.layout.sidebar_side == "right" {
            f32::from(anchor.left()) - width - 10.
        } else {
            f32::from(anchor.right()) + 10.
        };
        let left = left.clamp(
            8.,
            (f32::from(window.viewport_size().width) - width - 8.).max(8.),
        );
        let max_height = (f32::from(window.viewport_size().height) - 16.).max(100.);
        let top = f32::from(anchor.top()).clamp(
            8.,
            (f32::from(window.viewport_size().height)
                - (56. + people.len() as f32 * 46.).min(max_height)
                - 8.)
                .max(8.),
        );
        let mut content = div()
            .id("voice-hover-people")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll();
        for person in &people {
            let avatar = self.voice_avatar_scoped(person, 36., "hover");
            let mut row = div()
                .id(SharedString::from(format!("hover-person-{}", person.id)))
                .relative()
                .h(px(46.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(6.))
                .rounded(px(10.))
                .hover(|d| d.bg(p.highest))
                .child(self.record_bounds(&format!("hover-person-{}", person.id)))
                .child(div().size(px(36.)).relative().rounded_full().child(avatar))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.))
                        .text_ellipsis()
                        .opacity(if person.deafened { 0.6 } else { 1. })
                        .child(person.name.clone()),
                );
            // Téléphone de CET appareil, comme la liste large
            // (`ChannelItem.tsx`, carte de survol) : une même compte peut être
            // sur ordinateur et sur téléphone, seule la ligne du téléphone le
            // porte.
            if person.mobile {
                row = row.child(
                    div()
                        .relative()
                        .child(
                            Icon::new(IconName::Smartphone)
                                .size(px(11.))
                                .text_color(p.outline),
                        )
                        .child(self.record_bounds(&format!("hover-mobile-{}", person.id))),
                );
            }
            if person.muted && !person.deafened {
                row = row.child(
                    div()
                        .relative()
                        .child(
                            Icon::new(IconName::MicOff)
                                .size(px(12.))
                                .text_color(p.error),
                        )
                        .child(self.record_bounds(&format!("hover-muted-{}", person.id))),
                );
            }
            if person.deafened {
                row = row
                    .child(
                        div()
                            .relative()
                            .child(
                                div()
                                    .rounded(px(4.))
                                    .px(px(4.))
                                    .py(px(2.))
                                    .bg(p.error.opacity(0.12))
                                    .text_color(p.error)
                                    .text_size(px(9.))
                                    .child("AFK"),
                            )
                            .child(self.record_bounds(&format!("hover-afk-{}", person.id))),
                    )
                    .child(
                        Icon::new(IconName::HeadphoneOff)
                            .size(px(12.))
                            .text_color(p.error),
                    );
            }
            content = content.child(row);
        }
        div()
            .id("voice-hover-card")
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .max_h(px(max_height))
            .rounded(px(16.))
            .bg(p.high)
            .shadow_lg()
            .p(px(10.))
            .flex()
            .flex_col()
            .occlude()
            .capture_any_mouse_down(cx.listener({
                let room_id = room.id.clone();
                move |this, event: &MouseDownEvent, window, cx| {
                    if event.button != MouseButton::Right {
                        return;
                    }
                    let person = this
                        .rooms
                        .iter()
                        .find(|r| r.id == room_id)
                        .and_then(|room| {
                            this.voice_people(room).into_iter().find(|p| {
                                this.module_bounds
                                    .borrow()
                                    .get(&format!("hover-person-{}", p.id))
                                    .is_some_and(|bounds| bounds.contains(&event.position))
                            })
                        });
                    if let Some(person) = person {
                        this.open_member_menu(
                            // Le menu agit sur le compte : jamais l'identité
                            // suffixée d'un appareil.
                            person.matrix_id,
                            person.name,
                            person.avatar,
                            room_id.clone(),
                            event.position,
                            window,
                            cx,
                        );
                    }
                    // ContextMenuExt checks raw bounds instead of occlusion.
                    // Stop capture before the hidden message's menu sees it.
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                // The card occludes the workspace, so its moves do not reach
                // the root hitbox. Keep the delayed-close position current here.
                this.update_hover_pointer(event.position, cx);
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if *hovered {
                    this.hover_epoch += 1;
                    this.hover_closing = false;
                } else {
                    this.queue_voice_hover(None, cx);
                }
            }))
            .child(self.record_bounds("voice-hover-card"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(6.))
                    .pb(px(8.))
                    .child(Icon::new(IconName::Volume2).size(px(16.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(room.name),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.muted)
                            .child(people.len().to_string()),
                    ),
            )
            .child(self.with_scrollbar("voice-hover-people", ScrollbarAxis::Vertical, content))
            .into_any_element()
    }
}
