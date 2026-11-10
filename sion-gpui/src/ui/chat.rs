use super::*;
use gpui_component::menu::{ContextMenuExt, PopupMenuItem};

/// Reserve the Tauri thumbnail box before requesting any pixels. The decoded
/// image must never change a cached virtual row's height (including bad or
/// missing Matrix metadata). Small originals are not enlarged.
fn thumbnail_size(attachment: &sion_matrix::PieceJointe, available: f32) -> (f32, f32) {
    let max_width = available.clamp(1., 300.);
    match (attachment.width, attachment.height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => {
            let (w, h) = (w as f32, h as f32);
            let scale = (max_width / w).min(200. / h).min(1.);
            ((w * scale).round().max(1.), (h * scale).round().max(1.))
        }
        _ => (max_width, (max_width * 2. / 3.).round().max(1.)),
    }
}

/// Include the first unchanged following message: its author/date grouping
/// depends on the preceding message. Keep every other cached row measurement.
pub(super) fn changed_rows<T: PartialEq>(
    old: &[T],
    new: &[T],
) -> Option<(std::ops::Range<usize>, usize)> {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    if prefix == old.len() && prefix == new.len() {
        return None;
    }
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let boundary = usize::from(suffix > 0);
    Some((
        prefix..old.len() - suffix + boundary,
        new.len() - suffix - prefix + boundary,
    ))
}

#[cfg(test)]
mod change_tests {
    use super::changed_rows;
    #[test]
    fn insertions_edits_removals_and_empty_history_reconstruct_exactly_the_new_rows() {
        let old: Vec<_> = (0..80).collect();
        let mut edited = old.clone();
        edited[40] = 500;
        let mut removed = old.clone();
        removed.drain(20..25);
        for (old, new) in [
            (old.clone(), [vec![-3, -2, -1], old.clone()].concat()),
            (old.clone(), [old.clone(), vec![80, 81]].concat()),
            (old.clone(), edited),
            (old.clone(), removed),
            (Vec::new(), vec![1, 2, 3]),
            (old, Vec::new()),
        ] {
            let (range, count) = changed_rows(&old, &new).unwrap();
            let start = range.start;
            let mut applied = old;
            applied.splice(range, new[start..start + count].iter().copied());
            assert_eq!(applied, new);
        }
        assert!(changed_rows(&[1, 2, 3], &[1, 2, 3]).is_none());
        assert_eq!(changed_rows(&[1, 2, 3, 4], &[1, 9, 3, 4]), Some((1..3, 2)));
    }
}

impl SionApp {
    pub(super) fn render_chat(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let Some(room) = self.active_room().cloned() else {
            return div()
                .flex_1()
                .h_full()
                .rounded(px(20.))
                .bg(p.surface)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_4()
                .child(self.heading(t("gpui.ui.welcome_to_sion")))
                .child(self.caption(t(
                    "gpui.ui.choose_a_channel_join_a_space_or_start_a_conversation",
                )))
                .child(
                    self.button(
                        "welcome-discover",
                        t("gpui.ui.discover_channels"),
                        UiAction::Page(Page::Discover),
                        cx,
                    )
                    .primary(),
                )
                .child(self.button(
                    "welcome-join",
                    t("gpui.ui.join_by_id"),
                    UiAction::Form(FormKind::JoinRoom, String::new()),
                    cx,
                ))
                .into_any_element();
        };
        let channel_icon = self.channel_icon(&room, false);
        let mut header = div()
            .relative()
            .px(px(18.))
            .py(px(14.))
            .min_h(px(58.))
            .flex_shrink_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(12.))
            .gap_y(px(8.))
            .border_b_1()
            .border_color(p.border)
            .child(self.record_bounds("header"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .font_family("Sion Heading")
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(13.))
                    .child(channel_icon)
                    .child(
                        div()
                            .max_w(px(180.))
                            .text_ellipsis()
                            .child(room.name.clone()),
                    ),
            );
        let connected = {
            #[cfg(feature = "native-voice")]
            {
                self.voice.room.is_some()
            }
            #[cfg(not(feature = "native-voice"))]
            {
                false
            }
        };
        let mut tabs = div().flex().flex_wrap().items_center().gap(px(4.));
        if room.has_voice || connected {
            tabs = tabs.child(self.panel_tab("transcription", "Transcription", IconName::Mic, cx));
        }
        if connected {
            tabs = tabs
                .child(self.panel_tab("soundboard", "Soundboard", IconName::Soundboard, cx))
                .child(self.panel_tab("memeboard", "Memeboard", IconName::Memeboard, cx));
        }
        header = header.child(tabs).child(div().flex_1());
        let mut actions = div().flex().items_center().gap(px(2.)).child(
            self.icon_control("pins", IconName::Pin, UiAction::Panel("pins"), cx)
                .when(self.preferences.panels.iter().any(|s| s == "pins"), |d| {
                    d.bg(p.accent_container).text_color(p.accent)
                }),
        );
        if !room.is_dm {
            actions = actions.child(
                self.icon_control("members", IconName::Users, UiAction::Panel("members"), cx)
                    .when(
                        self.preferences.panels.iter().any(|s| s == "members"),
                        |d| d.bg(p.accent_container).text_color(p.accent),
                    ),
            );
        }
        #[cfg(feature = "native-voice")]
        if connected {
            actions = actions
                .child(
                    self.icon_control(
                        "share-camera",
                        if self.voice.camera {
                            IconName::CameraOn
                        } else {
                            IconName::CameraOff
                        },
                        UiAction::Camera,
                        cx,
                    )
                    .when(self.voice.camera, |d| {
                        d.bg(p.error.opacity(0.2)).text_color(p.error)
                    }),
                )
                .child(
                    self.icon_control("share-screen", IconName::Screen, UiAction::Share, cx)
                        .when(self.voice.sharing, |d| {
                            d.bg(p.error.opacity(0.2)).text_color(p.error)
                        }),
                );
        }
        if self.can_manage() {
            actions = actions.child(self.action_menu(
                "room-settings",
                vec![
                    (
                        t("gpui.ui.channel_settings").into(),
                        UiAction::Page(Page::Room),
                    ),
                    (
                        t("channels.invite").into(),
                        UiAction::Form(FormKind::Invite, String::new()),
                    ),
                ],
                cx,
            ));
        }
        header = header.child(actions);
        let mut conversation = div()
            .id("chat-conversation")
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded(px(20.))
            .bg(p.surface)
            .relative()
            .border_1()
            .border_color(p.border)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(self.record_bounds("chat"))
            .child(self.background_layer("chat", cx))
            .child(header);
        if self.can_write() && self.edit.is_none() {
            conversation = conversation
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(p.accent))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                    if this.overlay.is_none() && this.can_write() && this.edit.is_none() {
                        if let Some(room) = this.preferences.active_room.clone() {
                            this.add_attachment_paths(room, paths.paths().to_vec());
                            this.composer
                                .update(cx, |input, cx| input.focus(window, cx));
                            cx.notify();
                        }
                    }
                }));
        }
        #[cfg(feature = "native-voice")]
        if !self.videos.is_empty() && !self.preferences.layout.share_floating {
            let height = (f32::from(window.viewport_size().height)
                * self.preferences.layout.share_height_vh
                / 100.)
                .min((f32::from(window.viewport_size().height) - 280.).max(80.));
            conversation = conversation.child(
                div()
                    .relative()
                    .h(px(height))
                    .flex_shrink_0()
                    .mb_3()
                    .child(self.render_shares(false, cx))
                    .child(self.resize_handle("share", "bottom", cx)),
            );
        }
        if self.history_loading.as_ref() == Some(&room.id) {
            conversation = conversation.child(
                div()
                    .relative()
                    .px_4()
                    .py_1()
                    .when(self.preview_mode, |d| {
                        d.child(self.record_bounds("history-loading"))
                    })
                    .child(self.caption(t("gpui.ui.loading_messages"))),
            );
        }
        let view = cx.entity().downgrade();
        self.list.set_scroll_handler(move |event, _, cx| {
            if event.is_scrolled && event.visible_range.start < 2 {
                let _ = view.update(cx, |this, cx| {
                    if !this.preview_mode && this.history_loading.is_none() {
                        if let Some(room) = this
                            .preferences
                            .active_room
                            .clone()
                            .filter(|room| this.timelines.get(room).is_some_and(|t| t.a_plus))
                        {
                            this.history_loading = Some(room.clone());
                            this.backend.dispatch(Action::More(room));
                            cx.notify();
                        }
                    }
                });
            }
        });
        let entity = cx.entity();
        if self.preview_mode {
            self.module_bounds.borrow_mut().retain(|key, _| {
                ![
                    "message-",
                    "markdown-",
                    "album-",
                    "attachment-",
                    "bubble-",
                    "file-",
                ]
                .iter()
                .any(|prefix| key.starts_with(prefix))
            });
        }
        let message_list = list(self.list.clone(), move |index, window, cx| {
            entity.update(cx, |view, cx| view.render_message_at(index, window, cx))
        })
        .with_sizing_behavior(ListSizingBehavior::Auto)
        .flex_1()
        .min_h_0()
        .py(px(20.));
        let owner = cx.entity().downgrade();
        let previous_width = self.chat_width;
        conversation = conversation.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .child(self.record_bounds("chat-message-list"))
                .child(
                    canvas(
                        move |bounds, _, cx| {
                            let width = f32::from(bounds.size.width);
                            if (width - previous_width).abs() > 0.5 {
                                cx.defer(move |cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        if (this.chat_width - width).abs() > 0.5 {
                                            let scroll = this.list.logical_scroll_top();
                                            this.chat_width = width;
                                            this.refresh_list();
                                            this.list.scroll_to(scroll);
                                            cx.notify();
                                        }
                                    });
                                });
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(message_list),
        );
        if self.active_messages().is_empty() && !self.timelines.contains_key(&room.id) {
            conversation = conversation.child(
                div()
                    .p_4()
                    .child(self.caption(t("gpui.ui.loading_messages"))),
            );
        }
        if let Some(people) = self
            .typing
            .get(&room.id)
            .filter(|people| !people.is_empty())
        {
            let typing = match people.as_slice() {
                [name] => t_args("chat.typingOne", &[("nom", name.clone())]),
                [a, b] => t_args("chat.typingTwo", &[("a", a.clone()), ("b", b.clone())]),
                [a, b, c] => t_args(
                    "chat.typingThree",
                    &[("a", a.clone()), ("b", b.clone()), ("c", c.clone())],
                ),
                _ => t("chat.typingMany").to_owned(),
            };
            conversation = conversation.child(div().px_5().py_1().child(self.caption(typing)));
        }
        conversation = conversation.child(self.render_composer(window, cx));
        conversation.into_any_element()
    }

    fn render_message_at(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(range) = self
            .chat_rows
            .get(index)
            .filter(|range| range.len() > 1)
            .cloned()
        {
            return self.render_chat_album(range, window, cx);
        }
        let index = self
            .chat_rows
            .get(index)
            .map(|r| r.start)
            .unwrap_or_else(|| {
                self.active_messages().len() + index.saturating_sub(self.chat_rows.len())
            });
        let p = self.palette;
        let Some(message) = self.active_messages().get(index).cloned() else {
            let offset = index.saturating_sub(self.active_messages().len());
            if let Some(pending) = self
                .pending
                .iter()
                .filter(|pending| self.preferences.active_room.as_ref() == Some(&pending.room))
                .nth(offset)
            {
                return div()
                    .px_4()
                    .py_3()
                    .mb_3()
                    .rounded(px(14.))
                    .bg(p.card)
                    .child(div().child(pending.text.clone()))
                    .child(
                        self.caption(
                            pending
                                .error
                                .as_ref()
                                .map(|error| {
                                    t_args("gpui.pendingFailed", &[("error", error.clone())])
                                })
                                .unwrap_or_else(|| t("memeboard.sending").into()),
                        ),
                    )
                    .when(pending.error.is_some(), |row| {
                        row.child(
                            self.button(
                                SharedString::from(format!("copy-pending-{}", pending.transaction)),
                                t("gpui.ui.copy_to_try_again"),
                                UiAction::Copy(pending.text.clone()),
                                cx,
                            )
                            .ghost(),
                        )
                    })
                    .into_any_element();
            }
            return div().into_any_element();
        };
        let previous = index
            .checked_sub(1)
            .and_then(|i| self.active_messages().get(i))
            .map(|m| (m.sender_id.clone(), m.ts));
        self.render_chat_message(message, previous, index == 0, None, window, cx)
    }

    pub(super) fn render_chat_message(
        &mut self,
        message: Message,
        previous: Option<(String, i64)>,
        first: bool,
        available_width: Option<f32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let preview = available_width.is_some();
        let available_width = available_width.unwrap_or_else(|| {
            if self.chat_width > 0. {
                self.chat_width
            } else {
                f32::from(window.viewport_size().width) - 300.
            }
        });
        let mine = message.sender_id == self.user_id();
        // One popup owns the whole message. The image only supplies its media
        // target, so right-clicking it cannot also open a second menu behind it.
        let image_menu = Rc::new(RefCell::new(None::<sion_matrix::PieceJointe>));
        let time = chrono::DateTime::from_timestamp_millis(message.ts)
            .map(|date| {
                date.with_timezone(&chrono::Local)
                    .format("%H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let date = chrono::DateTime::from_timestamp_millis(message.ts).map(|date| {
            date.with_timezone(&chrono::Local)
                .format(t("gpui.dateFormat"))
                .to_string()
        });
        let previous_date = previous
            .as_ref()
            .and_then(|(_, ts)| chrono::DateTime::from_timestamp_millis(*ts))
            .map(|date| {
                date.with_timezone(&chrono::Local)
                    .format(t("gpui.dateFormat"))
                    .to_string()
            });
        let avatar = self.avatar_tile(message.avatar_url.as_deref(), &message.user, 36., true);
        let grouped = previous.as_ref().is_some_and(|(sender, ts)| {
            *sender == message.sender_id
                && message.ts.saturating_sub(*ts) < 300_000
                && previous_date == date
        });
        let author = div()
            .px_1()
            .mb_1()
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text)
            .child(message.user.clone());
        let mut body = div()
            .min_w_0()
            .flex_shrink_0()
            .max_w(relative(0.7))
            .when(preview, |d| d.max_w(px(available_width * 0.7)))
            .when(preview, |d| d.w(px(available_width * 0.7)))
            .flex()
            .flex_col()
            .when(mine, |d| d.items_end())
            .when(!mine, |d| d.items_start())
            .when(!grouped, |d| d.child(author));
        let mut bubble = div()
            .relative()
            .when(preview, |d| d.w_full())
            .flex_shrink_0()
            .overflow_hidden()
            .line_height(relative(1.55))
            .min_w_0()
            .rounded(px(20.))
            .px(px(16.))
            .pt(px(10.))
            .pb(px(20.))
            .when(mine, |d| {
                d.rounded_br(px(4.)).when(grouped, |d| d.rounded_tr(px(4.)))
            })
            .when(!mine, |d| {
                d.rounded_bl(px(4.)).when(grouped, |d| d.rounded_tl(px(4.)))
            })
            .bg(if mine { p.accent_container } else { p.high })
            .text_color(if mine { p.on_accent_container } else { p.text })
            .flex()
            .flex_col()
            .gap_2();
        if let Some(reply) = &message.reply_to {
            let action = UiAction::Jump(reply.event_id.clone());
            bubble =
                bubble.child(
                    div()
                        .id(SharedString::from(format!("reply-{}", message.id)))
                        .pl_3()
                        .py_2()
                        .border_l_2()
                        .border_color(p.accent)
                        .bg(p.card)
                        .rounded_r_md()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(action.clone(), window, cx)
                        }))
                        .child(self.caption(format!(
                                "{} : {}",
                                reply.user.as_deref().unwrap_or("Message"),
                                reply
                                    .text
                                    .as_deref()
                                    .or(reply.attachment_name.as_deref())
                                    .unwrap_or(t("gpui.ui.attachment"))
                            ))),
                );
        }
        let has_attachments = message.attachments.as_ref().is_some_and(|a| !a.is_empty());
        if !has_attachments && !message.text.is_empty() {
            bubble = bubble.child(self.message_markdown(
                &format!("message-content-{}", message.id),
                &message.text,
                window,
                cx,
            ));
            if let Some(preview) = self.render_link_preview(&message.text, cx) {
                bubble = bubble.child(preview);
            }
        }
        if let Some(attachments) = &message.attachments {
            for attachment in attachments {
                let available = available_width;
                let width = ((available - 54.) * 0.7 - 58.).max(1.).min(480.);
                if attachment.mime_type.starts_with("image/") {
                    let (width, height) = thumbnail_size(attachment, width);
                    bubble = bubble.child(self.render_chat_image(
                        &message,
                        attachment,
                        width,
                        height,
                        [16.; 4],
                        image_menu.clone(),
                        cx,
                    ));
                    continue;
                }
                let mut file = div()
                    .relative()
                    .flex_shrink_0()
                    .rounded(px(12.))
                    .p_3()
                    .bg(p.card)
                    .border_1()
                    .border_color(p.border)
                    .flex()
                    .flex_col()
                    .gap_2();
                let is_video = attachment.mime_type.starts_with("video/");
                let video_height = inline_player::video_height(width, attachment);
                let video_active = is_video
                    && self.inline_matches(
                        self.preferences.active_room.as_deref().unwrap_or_default(),
                        &message.event_id,
                        &attachment.id,
                    );
                let inline_action = UiAction::InlinePlay {
                    room: self.preferences.active_room.clone().unwrap_or_default(),
                    event: message.event_id.clone(),
                    attachment: attachment.id.clone(),
                    url: attachment.url.clone(),
                    name: attachment.name.clone(),
                };
                file =
                    file.w(px(width + 26.))
                        .h(px(if is_video { video_height + 74. } else { 66. }));
                if is_video {
                    if self.inline_matches(
                        self.preferences.active_room.as_deref().unwrap_or_default(),
                        &message.event_id,
                        &attachment.id,
                    ) {
                        file =
                            file.child(self.render_inline_surface(width, video_height, "row", cx));
                    } else {
                        let action = inline_action.clone();
                        let mut preview = div()
                            .id(SharedString::from(format!("video-{}", attachment.id)))
                            .relative()
                            .w(px(width))
                            .h(px(video_height))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .rounded(px(8.))
                            .bg(rgb(0x000000))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.act(action.clone(), window, cx)
                            }));
                        if let Some(source) = &attachment.thumbnail_url {
                            preview = preview.child(self.watch_image(source, 1024));
                            if let Some(image) = self.images.get(source).cloned() {
                                preview = preview
                                    .child(img(image).size_full().object_fit(ObjectFit::Contain));
                            }
                        }
                        preview = preview.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .size(px(48.))
                                        .rounded_full()
                                        .bg(rgba(0x000000aa))
                                        .text_color(rgb(0xffffff))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(Icon::new(IconName::Play).size(px(24.))),
                                ),
                        );
                        if self.preview_mode {
                            preview = preview
                                .child(self.record_bounds(&format!("video-{}", attachment.id)));
                        }
                        file = file.child(preview);
                    }
                }
                file = file.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().text_ellipsis().child(attachment.name.clone()))
                                .child(
                                    self.caption(format!(
                                        "{} · {}",
                                        attachment.mime_type,
                                        format_bytes(attachment.size.max(0) as u64)
                                    ))
                                    .text_ellipsis(),
                                ),
                        )
                        .children((!is_video || !video_active).then(|| {
                            self.button(
                                SharedString::from(format!("open-{}", attachment.id)),
                                if attachment.mime_type.starts_with("video/")
                                    || attachment.mime_type.starts_with("audio/")
                                {
                                    t("chat.play")
                                } else {
                                    t("download.open")
                                },
                                if is_video {
                                    inline_action
                                } else {
                                    UiAction::Preview(
                                        attachment.url.clone(),
                                        attachment.name.clone(),
                                    )
                                },
                                cx,
                            )
                        }))
                        .child(self.icon_button(
                            SharedString::from(format!("save-{}", attachment.id)),
                            IconName::Download,
                            UiAction::Save(attachment.url.clone(), attachment.name.clone()),
                            cx,
                        )),
                );
                if self.preview_mode {
                    file = file.child(self.record_bounds(&format!("file-{}", message.id)));
                }
                bubble = bubble.child(file);
            }
        }
        if has_attachments && !message.text.trim().is_empty() {
            bubble = bubble.child(self.message_markdown(
                &format!("message-content-{}", message.id),
                &message.text,
                window,
                cx,
            ));
            if let Some(preview) = self.render_link_preview(&message.text, cx) {
                bubble = bubble.child(preview);
            }
        }
        if let Some(poll) = &message.poll {
            let mut card = div()
                .rounded(px(14.))
                .p_4()
                .bg(p.card)
                .flex()
                .flex_col()
                .gap_2()
                .child(self.heading(poll.question.clone()));
            for answer in &poll.answers {
                let votes = poll.votes.get(&answer.id).map(Vec::len).unwrap_or_default();
                card = card.child(
                    self.button(
                        SharedString::from(format!("vote-{}-{}", message.id, answer.id)),
                        format!("{}  ·  {}", answer.text, votes),
                        UiAction::Mutate(
                            Mutation::Vote,
                            message.event_id.clone(),
                            json!({ "answer": answer.id }),
                        ),
                        cx,
                    )
                    .disabled(poll.ended),
                );
            }
            if poll.ended {
                card = card.child(self.caption(t("gpui.ui.poll_closed")));
            } else if mine {
                card = card.child(
                    self.button(
                        SharedString::from(format!("poll-end-{}", message.id)),
                        t("gpui.ui.close_poll"),
                        UiAction::Mutate(Mutation::EndPoll, message.event_id.clone(), Value::Null),
                        cx,
                    )
                    .ghost(),
                );
            }
            bubble = bubble.child(card);
        }
        bubble = bubble.child(
            div()
                .absolute()
                .bottom(px(4.))
                .right(px(10.))
                .text_size(px(10.))
                .text_color(if mine {
                    p.on_accent_container
                } else {
                    p.outline
                })
                .opacity(0.65)
                .child(format!(
                    "{}{}",
                    if message.edited == Some(true) {
                        t("gpui.editedPrefix")
                    } else {
                        ""
                    },
                    time
                )),
        );
        if self.preview_mode {
            bubble = bubble.child(self.record_bounds(&format!("bubble-{}", message.id)));
        }
        body = body.child(bubble);
        if let Some(reactions) = self.chat_reactions(&message, window, cx) {
            body = body.child(reactions);
        }
        let actions = self.chat_message_actions(&message, cx);
        body = body.child(actions);
        if let Some(readers) = self
            .preferences
            .active_room
            .as_ref()
            .and_then(|room| self.receipts.get(room))
            .and_then(|receipts| receipts.lectures.get(&message.event_id))
        {
            if !readers.is_empty() {
                let names = readers
                    .iter()
                    .take(3)
                    .map(|person| person.nom.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                let suffix = if readers.len() > 3 {
                    t_args(
                        "gpui.moreReaders",
                        &[("count", (readers.len() - 3).to_string())],
                    )
                } else {
                    String::new()
                };
                body = body.child(
                    self.caption(t_args(
                        "gpui.readBy",
                        &[("names", names), ("suffix", suffix)],
                    ))
                    .relative()
                    .line_clamp(2)
                    .when(self.preview_mode, |d| {
                        d.child(self.record_bounds(&format!("readers-{}", message.id)))
                    }),
                );
            }
        }
        let row = div()
            .id(SharedString::from(format!("message-{}", message.id)))
            .relative()
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("message-{}", message.id)))
            })
            .group("chat-message")
            .when(self.is_highlighted_message(&message.event_id), |d| {
                d.bg(p.accent.opacity(0.1)).rounded(px(8.))
            })
            .pl(px(25.))
            .pr(px(29.))
            .when(preview, |d| d.px_0())
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .pt(px(if grouped {
                4.
            } else if first {
                0.
            } else {
                20.
            }))
            .when(!preview && date != previous_date, |view| {
                view.child(
                    div()
                        .py_3()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().flex_1().h_px().bg(p.border))
                        .child(self.caption(date.unwrap_or_default()))
                        .child(div().flex_1().h_px().bg(p.border)),
                )
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap_2()
                    .when(mine, |d| d.justify_end())
                    .when(!mine, |d| {
                        d.child(if grouped {
                            div().w(px(36.)).into_any_element()
                        } else {
                            avatar
                        })
                    })
                    .child(body)
                    .when(mine, |d| {
                        d.child(self.avatar_tile(
                            message.avatar_url.as_deref(),
                            &message.user,
                            36.,
                            true,
                        ))
                    }),
            );
        self.message_context_menu(row, message, image_menu, cx)
    }

    pub(super) fn chat_reactions(
        &mut self,
        message: &Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette;
        if let Some(reactions) = &message.reactions {
            let mut row = div().flex().flex_wrap().gap_2();
            for reaction in reactions {
                let selected = reaction.user_ids.iter().any(|id| id == self.user_id());
                let emoji = self.reaction_emoji(&reaction.emoji, window);
                row = row.child(
                    self.control(
                        SharedString::from(format!("reaction-{}-{}", message.id, reaction.emoji)),
                        UiAction::React(message.event_id.clone(), reaction.emoji.clone()),
                        cx,
                    )
                    .relative()
                    .gap(px(4.))
                    .px(px(8.))
                    .py(px(2.))
                    .rounded(px(12.))
                    .border(px(1.5))
                    .border_color(if selected { p.accent } else { p.border })
                    .bg(if selected { p.accent_container } else { p.high })
                    .child(emoji)
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(if selected {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if selected { p.accent } else { p.muted })
                            .child(reaction.count.to_string()),
                    )
                    .when(self.preview_mode, |d| {
                        d.child(self.record_bounds(&format!("reaction-{}", message.id)))
                    }),
                );
            }
            return Some(
                row.id(SharedString::from(format!("reaction-strip-{}", message.id)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .into_any_element(),
            );
        }
        None
    }

    pub(super) fn chat_message_actions(
        &self,
        message: &Message,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        div()
            .id(SharedString::from(format!("message-actions-{}",message.id)))
            .flex()
            .gap(px(2.))
            .p(px(1.))
            .mt(px(2.))
            .flex_shrink_0()
            .on_mouse_down(MouseButton::Left,|_,_,cx|cx.stop_propagation())
            .on_mouse_up(MouseButton::Left,|_,_,cx|cx.stop_propagation())
            .child(
                self.control(
                    SharedString::from(format!("all-reactions-{}", message.id)),
                    UiAction::EmojiPicker(message.event_id.clone()),
                    cx,
                )
                .relative().p(px(3.)).rounded(px(8.))
                .when(self.emoji_picker.as_ref().is_some_and(|p| matches!(&p.target, EmojiTarget::Reaction {event,..} if event == &message.event_id)), |d| d.bg(p.secondary_container))
                .child(self.record_bounds(&format!("emoji-reaction-{}",message.event_id)))
                .child(Icon::new(IconName::Emoji).size(px(14.))),
            )
            .child(
                self.control(
                    SharedString::from(format!("answer-{}", message.id)),
                    UiAction::Reply(message.event_id.clone()),
                    cx,
                )
                .p(px(3.))
                .rounded(px(8.))
                .child(Icon::new(IconName::Reply).size(px(14.))),
            )
    }

    pub(super) fn message_context_menu(
        &self,
        row: Stateful<Div>,
        message: Message,
        image_menu: Rc<RefCell<Option<sion_matrix::PieceJointe>>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // gpui-component's context menu checks geometric bounds, without
        // checking whether a modal occludes the row. Only the preview's own
        // message may create a menu while an overlay is open.
        if self.overlay.is_some() && self.preview_message(&message.event_id).is_none() {
            return row.into_any_element();
        }
        let p = self.palette;
        let mine = message.sender_id == self.user_id();
        let mut items: Vec<(String, UiAction)> = vec![
            (
                t("chat.reply").into(),
                UiAction::Reply(message.event_id.clone()),
            ),
            (
                t("chat.react").into(),
                UiAction::EmojiPicker(message.event_id.clone()),
            ),
            (
                t("gpui.ui.copy").into(),
                UiAction::Copy(message.text.clone()),
            ),
        ];
        if self.can_manage() {
            items.push((
                t("chat.pinMessage").into(),
                UiAction::Pin(message.event_id.clone()),
            ));
        }
        if mine {
            items.push((
                t("chat.editMessage").into(),
                UiAction::Edit(message.event_id.clone()),
            ));
        }
        if mine
            || self
                .preferences
                .active_room
                .as_ref()
                .and_then(|id| self.details.get(id))
                .is_some_and(|d| d.moi >= d.niveau_suppression)
        {
            items.push((
                t("chat.deleteMessage").into(),
                UiAction::Delete(message.event_id.clone()),
            ));
        }
        let view = cx.entity().downgrade();
        row
            .context_menu(move |mut menu, _, cx| {
                menu = menu.min_w(px(230.)).max_w(px(340.));
                let image = image_menu.borrow_mut().take();
                #[cfg(debug_assertions)]
                let _ = view.update(cx, |this, _| {
                    if this.preview_mode {
                        let _ = std::fs::write(
                            this.backend.directory.join("preview-chat-menu-opened"),
                            "message",
                        );
                        let _ = std::fs::write(
                            this.backend.directory.join("preview-message-menu.json"),
                            json!({"event":message.event_id,"image":image.as_ref().map(|i| &i.id),"labels":items.iter().map(|(label,_)| label).collect::<Vec<_>>(),"delete_color":p.error}).to_string(),
                        );
                    }
                });
                if let Some(image) = image {
                    for (label, icon, action) in [
                        (t("download.open"), IconName::Image, UiAction::OpenChatImage(message.event_id.clone(), image.id.clone())),
                        (t("chat.saveImage"), IconName::Download, UiAction::Save(image.url, image.name)),
                    ] {
                        let owner = view.clone();
                        menu = menu.item(PopupMenuItem::new(label).icon(icon).on_click(move |_,window,cx| {
                            let _ = owner.update(cx,|this,cx|this.act(action.clone(),window,cx));
                        }));
                    }
                    menu = menu.separator();
                }
                for (label, action) in &items {
                    let view = view.clone();
                    let action = action.clone();
                    let icon = match &action {
                        UiAction::Reply(_) => IconName::Reply,
                        UiAction::EmojiPicker(_) => IconName::Emoji,
                        UiAction::Copy(_) => IconName::Copy,
                        UiAction::Pin(_) => IconName::Pin,
                        UiAction::Edit(_) => IconName::Pencil,
                        _ => IconName::Trash,
                    };
                    if matches!(action,UiAction::Pin(_) | UiAction::Delete(_)) {
                        menu = menu.separator();
                    }
                    let item = if matches!(action,UiAction::Delete(_)) {
                        let label = label.clone();
                        PopupMenuItem::element(move |_,_|div().text_color(p.error).child(label.clone()))
                            .icon(Icon::new(icon).text_color(p.error))
                    } else {
                        PopupMenuItem::new(label.clone()).icon(icon)
                    };
                    menu = menu.item(item.on_click(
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

    pub(super) fn render_chat_image(
        &self,
        message: &Message,
        attachment: &sion_matrix::PieceJointe,
        width: f32,
        height: f32,
        radius: [f32; 4],
        menu_target: Rc<RefCell<Option<sion_matrix::PieceJointe>>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let source = attachment.thumbnail_url.as_ref().unwrap_or(&attachment.url);
        let action = UiAction::OpenChatImage(message.event_id.clone(), attachment.id.clone());
        let target = attachment.clone();
        div()
            .id(SharedString::from(format!("image-{}", attachment.id)))
            .relative()
            .w(px(width))
            .h(px(height))
            .flex_shrink_0()
            .overflow_hidden()
            .rounded_tl(px(radius[0]))
            .rounded_tr(px(radius[1]))
            .rounded_br(px(radius[2]))
            .rounded_bl(px(radius[3]))
            .bg(self.palette.high)
            .cursor_pointer()
            .child(self.watch_image(source, 600))
            .children(self.images.get(source).cloned().map(|image| {
                img(image)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .rounded_tl(px(radius[0]))
                    .rounded_tr(px(radius[1]))
                    .rounded_br(px(radius[2]))
                    .rounded_bl(px(radius[3]))
            }))
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("attachment-{}", message.id)))
            })
            .on_mouse_down(MouseButton::Right, move |_, _, _| {
                *menu_target.borrow_mut() = Some(target.clone());
            })
            .on_click(cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)))
            .into_any_element()
    }

    fn render_composer(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let can_write = self.can_write();
        let available = |a| if can_write { a } else { UiAction::Noop };
        let mut wrapper = div()
            .relative()
            .px(px(20.))
            .pt(px(8.))
            .pb(px(20.))
            .flex_shrink_0()
            .child(self.record_bounds("composer"));
        let mut field = div()
            .rounded(px(14.))
            .border_2()
            .border_color(Hsla::transparent_black())
            .bg(p.high)
            .overflow_hidden()
            .flex()
            .flex_col();
        field = field.child(self.render_pending_files(cx));
        if let Some(id) = self.reply.as_ref().or(self.edit.as_ref()) {
            let preview = self
                .active_messages()
                .iter()
                .find(|m| &m.event_id == id)
                .map(|m| format!("{} : {}", m.user, pins::plain_preview(&m.text)))
                .or_else(|| {
                    self.pin_ui
                        .composer_target
                        .as_ref()
                        .filter(|(room, event, _)| {
                            self.preferences.active_room.as_ref() == Some(room) && event == id
                        })
                        .map(|(_, _, text)| text.clone())
                })
                .unwrap_or_default();
            field = field.child(
                div()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .line_clamp(2)
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(preview),
                    )
                    .child(
                        self.icon_control("cancel-reply", IconName::X, UiAction::CancelReply, cx)
                            .relative()
                            .child(self.record_bounds("cancel-reply")),
                    ),
            );
        }
        field = field.child(
            div()
                .flex()
                .items_end()
                .gap(px(4.))
                .pl(px(4.))
                .pr(px(8.))
                .py(px(6.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .relative()
                        .child(self.record_bounds("composer-input"))
                        .child(
                            Input::new(&self.composer)
                                .appearance(false)
                                .bordered(false)
                                .disabled(!can_write)
                                .px(px(4.))
                                .py(px(8.))
                                .text_size(px(14.))
                                .line_height(relative(1.5)),
                        ),
                )
                .child(
                    self.icon_control(
                        "emoji-picker",
                        IconName::Emoji,
                        available(UiAction::EmojiPicker(String::new())),
                        cx,
                    )
                    .relative()
                    .size(px(38.))
                    .p(px(10.))
                    .rounded(px(12.))
                    .when(
                        self.emoji_picker
                            .as_ref()
                            .is_some_and(|p| p.target == EmojiTarget::Composer),
                        |d| {
                            d.bg(p.secondary_container)
                                .text_color(p.on_accent_container)
                        },
                    )
                    .child(self.record_bounds("emoji-picker")),
                ),
        );
        let enabled = can_write
            && !self.attachment_busy()
            && (!self.composer.read(cx).value().trim().is_empty()
                || (!self.active_draft_files().is_empty() && self.edit.is_none()));
        let toolbar = div()
            .border_t_1()
            .border_color(p.border)
            .px(px(10.))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(4.))
            .child(
                self.control("mention", available(UiAction::Emoji("@".into())), cx)
                    .p(px(7.))
                    .rounded(px(8.))
                    .text_size(px(16.))
                    .child("@"),
            )
            .child(
                self.icon_control(
                    "attach-video",
                    IconName::Video,
                    available(UiAction::ChatVideo),
                    cx,
                )
                .p(px(7.))
                .rounded(px(8.))
                .relative()
                .child(self.record_bounds("attach-video")),
            )
            .child(
                self.icon_control(
                    "attach-file",
                    IconName::Paperclip,
                    available(UiAction::Upload),
                    cx,
                )
                .p(px(7.))
                .rounded(px(8.))
                .relative()
                .child(self.record_bounds("attach-file")),
            )
            .child(
                self.icon_control(
                    "create-poll",
                    IconName::Poll,
                    available(UiAction::Form(FormKind::Poll, String::new())),
                    cx,
                )
                .p(px(7.))
                .rounded(px(8.)),
            )
            .child(div().flex_1())
            .child(
                self.control(
                    "send-message",
                    if enabled {
                        UiAction::Send
                    } else {
                        UiAction::Noop
                    },
                    cx,
                )
                .px(px(12.))
                .py(px(8.))
                .rounded(px(8.))
                .bg(p.accent)
                .text_color(p.on_accent)
                .when(!enabled, |d| d.opacity(0.4))
                .relative()
                .child(self.record_bounds("send-message"))
                .child(Icon::new(IconName::Send).size(px(18.))),
            );
        field = field.child(toolbar);
        wrapper = wrapper.child(field);
        wrapper.into_any_element()
    }
}

pub(super) fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        t_args(
            "gpui.mibCount",
            &[("size", format!("{:.1}", bytes as f64 / (1024. * 1024.)))],
        )
    } else if bytes >= 1024 {
        t_args(
            "gpui.kibCount",
            &[("size", format!("{:.0}", bytes as f64 / 1024.))],
        )
    } else {
        t_args("gpui.byteCount", &[("size", bytes.to_string())])
    }
}
