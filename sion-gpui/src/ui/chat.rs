use super::*;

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
        let mut header = div()
            .px(px(18.))
            .py(px(14.))
            .min_h(px(58.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(p.border)
            .child(
                Icon::new(if room.has_voice {
                    IconName::Volume2
                } else {
                    IconName::Hash
                })
                .size_5()
                .text_color(p.accent),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(120.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(self.heading(room.name.clone()))
                    .when(room.topic.is_some(), |view| {
                        view.child(self.caption(room.topic.clone().unwrap_or_default()))
                    }),
            );
        for (key, label) in [
            ("soundboard", "♫ Sons"),
            ("memeboard", "▣ Mèmes"),
            ("members", "Membres"),
            ("pins", "Épinglés"),
        ] {
            header = header.child(
                self.button(key, label, UiAction::Panel(key), cx)
                    .ghost()
                    .xsmall()
                    .rounded(px(10.))
                    .selected(self.preferences.panels.iter().any(|panel| panel == key)),
            );
        }
        if room.has_voice {
            #[cfg(feature = "native-voice")]
            {
                let connected = self.voice.room.as_ref() == Some(&room.id);
                header = header
                    .child(
                        self.button(
                            "voice-toggle",
                            if connected {
                                "Raccrocher"
                            } else {
                                "Rejoindre le vocal"
                            },
                            if connected {
                                UiAction::LeaveVoice
                            } else {
                                UiAction::JoinVoice(room.id.clone())
                            },
                            cx,
                        )
                        .primary()
                        .disabled(self.voice.connecting),
                    )
                    .when(connected, |header| {
                        header
                            .child(
                                self.button(
                                    "share-screen",
                                    if self.voice.sharing {
                                        "Arrêter le partage"
                                    } else {
                                        "Partager l'écran"
                                    },
                                    UiAction::Share,
                                    cx,
                                )
                                .selected(self.voice.sharing),
                            )
                            .child(
                                self.button(
                                    "share-camera",
                                    if self.voice.camera {
                                        "Arrêter la caméra"
                                    } else {
                                        "Caméra"
                                    },
                                    UiAction::Camera,
                                    cx,
                                )
                                .selected(self.voice.camera),
                            )
                            .child(
                                self.button(
                                    "transcription-toggle",
                                    "Transcription",
                                    UiAction::Panel("transcription"),
                                    cx,
                                )
                                .ghost(),
                            )
                    });
            }
        }
        header = header.child(self.icon_button(
            "room-settings",
            IconName::Ellipsis,
            UiAction::Page(Page::Room),
            cx,
        ));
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
        let has_more = self
            .timelines
            .get(&room.id)
            .is_some_and(|timeline| timeline.a_plus);
        if has_more {
            conversation = conversation.child(
                div().px_4().py_1().flex().justify_center().child(
                    self.button(
                        "history-more",
                        "Charger les messages précédents",
                        UiAction::More,
                        cx,
                    )
                    .ghost(),
                ),
            );
        }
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
        let avatar = if let Some(url) = &message.avatar_url {
            self.image(url, 36.)
        } else {
            div()
                .size(px(36.))
                .rounded_full()
                .bg(p.high)
                .text_color(p.muted)
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    message
                        .user
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string(),
                )
                .into_any_element()
        };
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
            .pb_1()
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(if mine { p.accent } else { p.text })
            .child(message.user.clone());
        let mut body = div()
            .min_w_0()
            .max_w(relative(0.7))
            .flex()
            .flex_col()
            .gap_1()
            .when(mine, |d| d.items_end())
            .when(!mine, |d| d.items_start())
            .when(!grouped, |d| d.child(author));
        let mut bubble = div()
            .min_w_0()
            .rounded(px(20.))
            .px(px(16.))
            .pt(px(10.))
            .pb(px(4.))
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
            bubble = bubble.child(
                TextView::markdown(
                    SharedString::from(format!("message-content-{}", message.id)),
                    message.text.clone(),
                    window,
                    cx,
                )
                .selectable(true),
            );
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
                .flex()
                .justify_end()
                .gap_1()
                .text_size(px(10.))
                .text_color(p.muted)
                .when(message.edited == Some(true), |d| d.child("modifié ·"))
                .child(time),
        );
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
        let mut actions = div()
            .invisible()
            .group_hover("chat-message", |style| style.visible())
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .child(
                self.button(
                    SharedString::from(format!("all-reactions-{}", message.id)),
                    "☺",
                    UiAction::EmojiPicker(message.event_id.clone()),
                    cx,
                )
                .ghost()
                .xsmall()
                .disabled(!self.can_write()),
            )
            .child(
                self.button(
                    SharedString::from(format!("answer-{}", message.id)),
                    "↶",
                    UiAction::Reply(message.event_id.clone()),
                    cx,
                )
                .ghost()
                .xsmall()
                .disabled(!self.can_write()),
            );
        if self.can_manage() {
            actions = actions.child(
                self.button(
                    SharedString::from(format!("pin-{}", message.id)),
                    "♧",
                    UiAction::Pin(message.event_id.clone()),
                    cx,
                )
                .ghost()
                .xsmall(),
            );
        }
        let mut items = vec![("Copier".into(), UiAction::Copy(message.text.clone()))];
        if mine {
            items.push(("Modifier".into(), UiAction::Edit(message.event_id.clone())));
        }
        let can_delete = mine
            || self
                .preferences
                .active_room
                .as_ref()
                .and_then(|id| self.details.get(id))
                .is_some_and(|details| details.moi >= details.niveau_suppression);
        if can_delete {
            items.push((
                "Supprimer".into(),
                UiAction::Delete(message.event_id.clone()),
            ));
        }
        actions =
            actions.child(self.action_menu(&format!("message-actions-{}", message.id), items, cx));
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
            .px(px(24.))
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .pb(px(if grouped { 4. } else { 12. }))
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
                    .child(body),
            )
            .into_any_element()
    }

    fn render_composer(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut composer = div()
            .mx(px(16.))
            .mb(px(16.))
            .mt(px(8.))
            .rounded(px(16.))
            .bg(p.card)
            .border_1()
            .border_color(p.border)
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_2()
            .p_2();
        if let Some(id) = self.reply.as_ref().or(self.edit.as_ref()) {
            let preview = self
                .active_messages()
                .iter()
                .find(|message| &message.event_id == id)
                .map(|message| format!("{} : {}", message.user, message.text))
                .unwrap_or_default();
            composer = composer.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(self.caption(format!(
                        "{} · {preview}",
                        if self.edit.is_some() {
                            "Modification"
                        } else {
                            "Réponse"
                        }
                    )))
                    .child(self.icon_button(
                        "cancel-reply",
                        IconName::X,
                        UiAction::CancelReply,
                        cx,
                    )),
            );
        }
        let can_write = self.can_write();
        composer = composer.child(Input::new(&self.composer).disabled(!can_write));
        let mut toolbar = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                self.icon_button("attach-file", IconName::Paperclip, UiAction::Upload, cx)
                    .disabled(!can_write),
            )
            .child(
                self.button("emoji-smile", "☺", UiAction::EmojiPicker(String::new()), cx)
                    .ghost()
                    .disabled(!can_write),
            )
            .child(
                self.button("emoji-heart", "♡", UiAction::Emoji("❤️".into()), cx)
                    .ghost()
                    .disabled(!can_write),
            )
            .child(
                self.button("mention", "@", UiAction::Emoji("@".into()), cx)
                    .ghost()
                    .disabled(!can_write),
            )
            .child(
                self.button(
                    "create-poll",
                    "Sondage",
                    UiAction::Form(FormKind::Poll, String::new()),
                    cx,
                )
                .ghost()
                .disabled(!can_write),
            )
            .child(div().flex_1());
        if !can_write {
            toolbar = toolbar.child(self.caption("Tu ne peux pas écrire dans ce salon."));
        }
        toolbar = toolbar.child(
            self.button(
                "send-message",
                if self.edit.is_some() {
                    "Enregistrer"
                } else {
                    "Envoyer"
                },
                UiAction::Send,
                cx,
            )
            .primary()
            .disabled(!can_write || self.composer.read(cx).value().trim().is_empty()),
        );
        composer.child(toolbar).into_any_element()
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
