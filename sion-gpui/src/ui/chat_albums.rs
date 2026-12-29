use super::*;

impl SionApp {
    #[cfg(debug_assertions)]
    pub(super) fn trace_chat_rows(&self) {
        if !self.preview_mode
            || !self
                .active_messages()
                .iter()
                .any(|m| m.id.starts_with("album-"))
        {
            return;
        }
        let rows: Vec<_> = self
            .chat_rows
            .iter()
            .map(|r| {
                self.active_messages()[r.clone()]
                    .iter()
                    .map(|m| m.event_id.clone())
                    .collect::<Vec<_>>()
            })
            .collect();
        let _ = crate::config::private_write(
            &self.backend.directory.join("preview-albums.json"),
            json!({"messages":self.active_messages().len(),"rows":rows})
                .to_string()
                .as_bytes(),
        );
    }

    pub(super) fn render_chat_album(
        &mut self,
        range: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Only the visible album is cloned; the full timeline remains shared.
        let messages = self.active_messages()[range.clone()].to_vec();
        let previous = range
            .start
            .checked_sub(1)
            .and_then(|i| self.active_messages().get(i))
            .map(|m| (m.sender_id.clone(), m.ts));
        self.render_album(messages, previous, range.start == 0, window, cx)
    }

    /// A mosaic of pictures: `previous` is the message displayed right before
    /// (author, time), for the run of the same author and the date. The open
    /// thread also uses it: its replies do not follow each other in the room.
    pub(super) fn render_album(
        &mut self,
        mut messages: Vec<Message>,
        previous: Option<(String, i64)>,
        first_row: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.set_upright(&mut messages);
        let first = &messages[0];
        let last = messages.last().unwrap();
        let mine = first.sender_id == self.user_id();
        let p = self.palette;
        let date = |ts| {
            chrono::DateTime::from_timestamp_millis(ts).map(|date| {
                date.with_timezone(&chrono::Local)
                    .format(t("gpui.dateFormat"))
                    .to_string()
            })
        };
        let day = date(first.ts);
        let previous_day = previous.as_ref().and_then(|(_, ts)| date(*ts));
        // Same rule as the messages (`chat.rs`): same author, same day.
        let grouped = previous
            .as_ref()
            .is_some_and(|(sender, _)| *sender == first.sender_id && previous_day == day);
        let available = if self.chat_width > 0. {
            self.chat_width
        } else {
            f32::from(window.viewport_size().width) - 300.
        };
        let width = (available - 54. - 44.).clamp(1., 480.);
        let caption = !first.text.trim().is_empty();
        let lines = albums::lines(&messages);
        let mut mosaic = div()
            .relative()
            .w(px(width))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(2.));
        for (line_index, line) in lines.iter().enumerate() {
            let ratio_sum: f32 = messages[line.clone()].iter().map(albums::ratio).sum();
            let height = ((width - 2. * (line.len() - 1) as f32).max(1.) / ratio_sum).max(1.);
            let mut row = div()
                .w(px(width))
                .h(px(height))
                .flex_shrink_0()
                .flex()
                .gap(px(2.));
            for index in line.clone() {
                let message = &messages[index];
                let image = &message.attachments.as_ref().unwrap()[0];
                let tile_width = (height * albums::ratio(message)).max(1.);
                let corners = [
                    if line_index == 0 && index == line.start {
                        16.
                    } else {
                        0.
                    },
                    if line_index == 0 && index + 1 == line.end {
                        16.
                    } else {
                        0.
                    },
                    if !caption && line_index + 1 == lines.len() && index + 1 == line.end {
                        16.
                    } else {
                        0.
                    },
                    if !caption && line_index + 1 == lines.len() && index == line.start {
                        16.
                    } else {
                        0.
                    },
                ];
                let menu_target = Rc::new(RefCell::new(None));
                let mut tile = div()
                    .id(SharedString::from(format!("album-tile-{}", message.id)))
                    .relative()
                    .w(px(tile_width))
                    .h(px(height))
                    .flex_shrink_0()
                    .group("album-tile")
                    .child(self.render_chat_image(
                        message,
                        image,
                        tile_width,
                        height,
                        corners,
                        menu_target.clone(),
                        cx,
                    ))
                    .child(
                        self.chat_message_actions(message, cx)
                            .absolute()
                            .top(px(6.))
                            .right(px(6.))
                            .rounded(px(10.))
                            .bg(p.high)
                            .opacity(0.)
                            .group_hover("album-tile", |s| s.opacity(1.)),
                    );
                if let Some(reactions) = self.chat_reactions(message, window, cx) {
                    tile = tile.child(
                        div()
                            .absolute()
                            .bottom(px(6.))
                            .left(px(6.))
                            .max_w(relative(0.9))
                            .child(reactions),
                    );
                }
                let readers: Vec<_> = self
                    .preferences
                    .active_room
                    .as_ref()
                    .and_then(|room| self.receipts.get(room))
                    .and_then(|r| r.lectures.get(&message.event_id))
                    .into_iter()
                    .flatten()
                    .take(3)
                    .cloned()
                    .collect();
                if !readers.is_empty() {
                    let mut avatars = div()
                        .absolute()
                        .bottom(px(if index + 1 == messages.len() && !caption {
                            30.
                        } else {
                            6.
                        }))
                        .right(px(6.))
                        .flex()
                        .gap(px(2.));
                    for reader in readers {
                        avatars = avatars.child(self.avatar_tile(
                            reader.avatar.as_deref(),
                            &reader.nom,
                            14.,
                            true,
                        ));
                    }
                    if self.preview_mode {
                        avatars = avatars
                            .child(self.record_bounds(&format!("album-readers-{}", message.id)));
                    }
                    tile = tile.child(avatars);
                }
                if self.is_highlighted_message(&message.event_id) {
                    tile = tile.child(div().absolute().inset_0().border_2().border_color(p.accent));
                }
                if self.preview_mode {
                    tile = tile.child(self.record_bounds(&format!("album-cell-{}", message.id)));
                }
                row = row.child(self.message_context_menu(tile, message.clone(), menu_target, cx));
            }
            mosaic = mosaic.child(row);
        }
        let time = chrono::DateTime::from_timestamp_millis(last.ts)
            .map(|date| {
                date.with_timezone(&chrono::Local)
                    .format("%H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        // Same tick as under the user's own bubbles: a displayed album comes
        // from the server.
        let timestamp = div()
            .absolute()
            .bottom(px(4.))
            .right(px(8.))
            .flex()
            .items_center()
            .gap(px(3.))
            .text_size(px(10.))
            .child(time)
            .when(mine, |d| {
                d.child(
                    gpui_component::Icon::empty()
                        .path("icons/check.svg")
                        .with_size(gpui_component::Size::XSmall),
                )
            });
        if caption {
            let menu_target = Rc::new(RefCell::new(None));
            let legend = div()
                .id(SharedString::from(format!("album-caption-{}", first.id)))
                .relative()
                .w(px(width))
                .px(px(16.))
                .pt(px(10.))
                .pb(px(24.))
                .rounded_bl(px(16.))
                .rounded_br(px(16.))
                .bg(if mine { p.accent_container } else { p.high })
                .text_color(if mine { p.on_accent_container } else { p.text })
                .child(self.message_body(
                    &format!("album-caption-{}", first.id),
                    &first.text,
                    first.formatted_body.as_deref(),
                    cx,
                ))
                .child(timestamp.text_color(p.outline).opacity(0.65));
            mosaic =
                mosaic.child(self.message_context_menu(legend, first.clone(), menu_target, cx));
        } else {
            // Neutral ink on image pixels, just like the Tauri album timestamp.
            mosaic = mosaic.child(
                timestamp
                    .px(px(7.))
                    .py(px(2.))
                    .rounded(px(12.))
                    .bg(rgba(0x00000088))
                    .text_color(rgb(0xffffff)),
            );
        }
        if self.preview_mode {
            mosaic = mosaic.child(self.record_bounds(&format!("album-{}", first.id)));
        }
        let mut body = div()
            .w(px(width))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(mine, |d| d.items_end())
            .when(!mine, |d| d.items_start());
        if !grouped {
            let mut author = div()
                .px_1()
                .mb_1()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(first.user.clone());
            if self.preview_mode {
                author = author
                    .relative()
                    .child(self.record_bounds(&format!("author-{}", first.id)));
            }
            body = body.child(self.opens_profile(
                format!("author-{}", first.id),
                author,
                &first.sender_id,
                &first.user,
                first.avatar_url.as_deref(),
                cx,
            ));
        }
        // Conversation: the name of the thread above, as for a bubble.
        if let Some(thread) = first
            .thread
            .as_ref()
            .filter(|_| !self.threads_separate() && self.open_thread_root().is_none())
        {
            body = body.child(self.thread_tag(&first.id, thread, cx));
        }
        body = body
            .child(mosaic)
            .child(self.chat_message_actions(first, cx));
        let row = div()
            .w_full()
            .flex()
            .items_start()
            .gap_2()
            .when(mine, |d| d.justify_end())
            .when(!mine, |d| {
                d.child(self.chat_avatar_slot(first, grouped, cx))
            })
            .child(body)
            .when(mine, |d| {
                d.child(self.chat_avatar_slot(first, grouped, cx))
            });
        div()
            .id(SharedString::from(format!("message-{}", first.id)))
            .relative()
            .w_full()
            .pl(px(25.))
            .pr(px(29.))
            .flex()
            .flex_col()
            .gap_3()
            .pt(px(if grouped {
                4.
            } else if first_row {
                0.
            } else {
                20.
            }))
            .when(day != previous_day, |d| {
                d.child(
                    div()
                        .py_3()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().h_px().bg(p.border))
                        .child(self.caption(day.unwrap_or_default()))
                        .child(div().flex_1().h_px().bg(p.border)),
                )
            })
            .child(row)
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("message-{}", first.id)))
            })
            .into_any_element()
    }
}
