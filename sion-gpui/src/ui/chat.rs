use super::*;
use gpui_component::{
    ActiveTheme,
    menu::{ContextMenuExt, PopupMenuItem},
    text::TextViewStyle,
};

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
                .child(self.heading("Bienvenue dans Sion"))
                .child(
                    self.caption(
                        "Choisis un salon, rejoins un espace ou démarre une conversation.",
                    ),
                )
                .child(
                    self.button(
                        "welcome-discover",
                        "Découvrir les salons",
                        UiAction::Page(Page::Discover),
                        cx,
                    )
                    .primary(),
                )
                .child(self.button(
                    "welcome-join",
                    "Rejoindre par identifiant",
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
                    ("Paramètres du salon".into(), UiAction::Page(Page::Room)),
                    (
                        "Inviter".into(),
                        UiAction::Form(FormKind::Invite, String::new()),
                    ),
                ],
                cx,
            ));
        }
        header = header.child(actions);
        let mut conversation = div()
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
                    .px_4()
                    .py_1()
                    .child(self.caption("Chargement des messages…")),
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
        let message_list = list(self.list.clone(), move |index, window, cx| {
            entity.update(cx, |view, cx| view.render_message_at(index, window, cx))
        })
        .flex_1()
        .min_h_0()
        .py(px(20.));
        conversation = conversation.child(message_list);
        if self.active_messages().is_empty() && !self.timelines.contains_key(&room.id) {
            conversation =
                conversation.child(div().p_4().child(self.caption("Chargement des messages…")));
        }
        if let Some(people) = self
            .typing
            .get(&room.id)
            .filter(|people| !people.is_empty())
        {
            conversation = conversation.child(
                div()
                    .px_5()
                    .py_1()
                    .child(self.caption(format!("{} écrit…", people.join(", ")))),
            );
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
                                    format!(
                                        "Échec : {error} · le brouillon peut être copié ci-dessous"
                                    )
                                })
                                .unwrap_or_else(|| "Envoi…".into()),
                        ),
                    )
                    .when(pending.error.is_some(), |row| {
                        row.child(
                            self.button(
                                SharedString::from(format!("copy-pending-{}", pending.transaction)),
                                "Copier pour réessayer",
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
        let mine = message.sender_id == self.user_id();
        let time = chrono::DateTime::from_timestamp_millis(message.ts)
            .map(|date| {
                date.with_timezone(&chrono::Local)
                    .format("%H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let date = chrono::DateTime::from_timestamp_millis(message.ts).map(|date| {
            date.with_timezone(&chrono::Local)
                .format("%d/%m/%Y")
                .to_string()
        });
        let previous_date = index
            .checked_sub(1)
            .and_then(|i| self.active_messages().get(i))
            .and_then(|previous| chrono::DateTime::from_timestamp_millis(previous.ts))
            .map(|date| {
                date.with_timezone(&chrono::Local)
                    .format("%d/%m/%Y")
                    .to_string()
            });
        let avatar = self.avatar_tile(message.avatar_url.as_deref(), &message.user, 36., true);
        let grouped = index
            .checked_sub(1)
            .and_then(|i| self.active_messages().get(i))
            .is_some_and(|previous| {
                previous.sender_id == message.sender_id
                    && message.ts.saturating_sub(previous.ts) < 300_000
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
            .max_w(relative(0.7))
            .flex()
            .flex_col()
            .when(mine, |d| d.items_end())
            .when(!mine, |d| d.items_start())
            .when(!grouped, |d| d.child(author));
        let mut bubble = div()
            .relative()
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
                                    .unwrap_or("Pièce jointe")
                            ))),
                );
        }
        if !message.text.is_empty() {
            // Simple prose paragraphs need the same collapsed 2px margins as
            // MarkdownRenderer. Keep lists, tables and fenced blocks together.
            let prose = message.text.contains("\n\n")
                && !message.text.lines().any(|line| {
                    let line = line.trim_start();
                    line.starts_with(['#', '>', '|', '`', '~', '-', '*', '+'])
                        || line.chars().next().is_some_and(|c| c.is_ascii_digit())
                });
            let paragraphs: Vec<_> = if prose {
                message.text.split("\n\n").collect()
            } else {
                vec![message.text.as_str()]
            };
            let mut content = div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .when(prose, |d| d.py(px(2.)));
            for (paragraph_index, paragraph) in paragraphs.into_iter().enumerate() {
                content = content.child(
                    TextView::markdown(
                        SharedString::from(format!(
                            "message-content-{}-{paragraph_index}",
                            message.id
                        )),
                        paragraph.to_owned(),
                        window,
                        cx,
                    )
                    .style(
                        TextViewStyle {
                            is_dark: self.preferences.dark,
                            highlight_theme: cx.theme().highlight_theme.clone(),
                            ..Default::default()
                        }
                        .paragraph_gap(rems(0.5))
                        .code_block(
                            div()
                                .bg(p.lowest)
                                .rounded(px(16.))
                                .border_1()
                                .border_color(p.border)
                                .p(px(16.))
                                .my(px(8.))
                                .font_family("Sion Mono")
                                .text_size(px(12.))
                                .line_height(relative(1.55))
                                .style()
                                .clone(),
                        ),
                    )
                    .text_size(px(14.))
                    .line_height(px(21.7))
                    .py(px(if prose || paragraph.trim_start().starts_with("```") {
                        0.
                    } else {
                        2.
                    }))
                    .code_block_actions(move |block, _, _| {
                        let code = block.code();
                        div()
                            .id("copy-code")
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(8.))
                            .bg(p.high)
                            .text_color(p.muted)
                            .text_size(px(11.))
                            .cursor_pointer()
                            .child("⎘")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()))
                            })
                    })
                    .selectable(true),
                );
            }
            bubble = bubble.child(content);
        }
        if let Some(attachments) = &message.attachments {
            for attachment in attachments {
                let mut file = div()
                    .rounded(px(12.))
                    .p_3()
                    .bg(p.card)
                    .border_1()
                    .border_color(p.border)
                    .flex()
                    .flex_col()
                    .gap_2();
                let is_image = attachment.mime_type.starts_with("image/");
                if is_image {
                    let source = attachment.thumbnail_url.as_ref().unwrap_or(&attachment.url);
                    if let Some(image) = self.images.get(source).cloned() {
                        let action = UiAction::OpenImage(source.clone(), attachment.name.clone());
                        file = file.child(
                            div()
                                .id(SharedString::from(format!("image-{}", attachment.id)))
                                .max_w(px(480.))
                                .h(px(240.))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.act(action.clone(), window, cx)
                                }))
                                .child(
                                    img(image)
                                        .size_full()
                                        .object_fit(ObjectFit::Contain)
                                        .rounded(px(8.)),
                                ),
                        );
                    } else if self.image_requests.insert(source.clone()) {
                        self.backend.request_image(source.clone());
                    }
                }
                file = file.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(attachment.name.clone())
                                .child(self.caption(format!(
                                    "{} · {}",
                                    attachment.mime_type,
                                    format_bytes(attachment.size.max(0) as u64)
                                ))),
                        )
                        .child(self.button(
                            SharedString::from(format!("open-{}", attachment.id)),
                            if is_image {
                                "Ouvrir"
                            } else if attachment.mime_type.starts_with("video/")
                                || attachment.mime_type.starts_with("audio/")
                            {
                                "Lire"
                            } else {
                                "Ouvrir"
                            },
                            UiAction::Preview(attachment.url.clone(), attachment.name.clone()),
                            cx,
                        ))
                        .child(self.icon_button(
                            SharedString::from(format!("save-{}", attachment.id)),
                            IconName::Download,
                            UiAction::Save(attachment.url.clone(), attachment.name.clone()),
                            cx,
                        )),
                );
                bubble = bubble.child(file);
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
                card = card.child(self.caption("Sondage clôturé"));
            } else if mine {
                card = card.child(
                    self.button(
                        SharedString::from(format!("poll-end-{}", message.id)),
                        "Clôturer",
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
                        "modifié · "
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
        if let Some(reactions) = &message.reactions {
            let mut row = div().flex().flex_wrap().gap_2();
            for reaction in reactions {
                row = row.child(
                    self.button(
                        SharedString::from(format!("reaction-{}-{}", message.id, reaction.emoji)),
                        format!("{} {}", reaction.emoji, reaction.count),
                        UiAction::React(message.event_id.clone(), reaction.emoji.clone()),
                        cx,
                    )
                    .selected(reaction.user_ids.iter().any(|id| id == self.user_id())),
                );
            }
            body = body.child(row);
        }
        let mut items: Vec<(String, UiAction)> = vec![
            ("Répondre".into(), UiAction::Reply(message.event_id.clone())),
            (
                "Réagir".into(),
                UiAction::EmojiPicker(message.event_id.clone()),
            ),
            ("Copier".into(), UiAction::Copy(message.text.clone())),
        ];
        if self.can_manage() {
            items.push(("Épingler".into(), UiAction::Pin(message.event_id.clone())));
        }
        if mine {
            items.push(("Modifier".into(), UiAction::Edit(message.event_id.clone())));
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
                "Supprimer".into(),
                UiAction::Delete(message.event_id.clone()),
            ));
        }
        let view = cx.entity().downgrade();
        let actions = div()
            .flex()
            .gap(px(2.))
            .p(px(1.))
            .mt(px(2.))
            .flex_shrink_0()
            .child(
                self.control(
                    SharedString::from(format!("all-reactions-{}", message.id)),
                    UiAction::EmojiPicker(message.event_id.clone()),
                    cx,
                )
                .p(px(3.))
                .rounded(px(8.))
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
            );
        body = body.child(actions);
        if let Some(readers) = self
            .preferences
            .active_room
            .as_ref()
            .and_then(|room| self.receipts.get(room))
            .and_then(|receipts| receipts.lectures.get(&message.event_id))
        {
            if !readers.is_empty() {
                body = body.child(self.caption(format!(
                        "Lu par {}",
                        readers
                            .iter()
                            .map(|person| person.nom.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )));
            }
        }
        div()
            .id(SharedString::from(format!("message-{}", message.id)))
            .group("chat-message")
            .pl(px(25.))
            .pr(px(29.))
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .pt(px(if grouped {
                4.
            } else if index == 0 {
                0.
            } else {
                20.
            }))
            .when(date != previous_date, |view| {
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
            )
            .context_menu(move |mut menu, _, _| {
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
        if let Some(id) = self.reply.as_ref().or(self.edit.as_ref()) {
            let preview = self
                .active_messages()
                .iter()
                .find(|m| &m.event_id == id)
                .map(|m| format!("{} : {}", m.user, m.text))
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
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(preview),
                    )
                    .child(self.icon_control(
                        "cancel-reply",
                        IconName::X,
                        UiAction::CancelReply,
                        cx,
                    )),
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
                    div().flex_1().min_w_0().child(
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
                .child(self.icon_control(
                    "emoji-picker",
                    IconName::Emoji,
                    available(UiAction::EmojiPicker(String::new())),
                    cx,
                )),
        );
        let enabled = can_write && !self.composer.read(cx).value().trim().is_empty();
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
                    available(UiAction::Upload),
                    cx,
                )
                .p(px(7.))
                .rounded(px(8.)),
            )
            .child(
                self.icon_control(
                    "attach-file",
                    IconName::Paperclip,
                    available(UiAction::Upload),
                    cx,
                )
                .p(px(7.))
                .rounded(px(8.)),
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
                .child(Icon::new(IconName::Send).size(px(18.))),
            );
        field = field.child(toolbar);
        wrapper = wrapper.child(field);
        wrapper.into_any_element()
    }
}

pub(super) fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} Mio", bytes as f64 / (1024. * 1024.))
    } else if bytes >= 1024 {
        format!("{:.0} Kio", bytes as f64 / 1024.)
    } else {
        format!("{bytes} octets")
    }
}
