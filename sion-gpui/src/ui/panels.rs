use super::*;

#[derive(Clone)]
pub(super) struct DraggedPanel {
    pub key: String,
    pub title: String,
}
impl Render for DraggedPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_4()
            .py_3()
            .rounded_lg()
            .bg(rgb(0x343046))
            .text_color(rgb(0xffffff))
            .shadow_lg()
            .child(self.title.clone())
    }
}

impl SionApp {
    fn panel_visible(&self, key: &str) -> bool {
        if !matches!(key, "soundboard" | "memeboard") {
            return true;
        }
        #[cfg(feature = "native-voice")]
        {
            self.voice.room.is_some()
        }
        #[cfg(not(feature = "native-voice"))]
        {
            false
        }
    }

    pub(super) fn has_zone(&self, zone: &str) -> bool {
        self.preferences.panels.iter().any(|panel| {
            self.panel_visible(panel)
                && self
                    .preferences
                    .panel_positions
                    .get(panel)
                    .map(String::as_str)
                    .unwrap_or("right")
                    == zone
        })
    }

    pub(super) fn render_zone(
        &mut self,
        zone: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panels: Vec<_> = self
            .preferences
            .panels
            .iter()
            .filter(|panel| {
                self.panel_visible(panel)
                    && self
                        .preferences
                        .panel_positions
                        .get(*panel)
                        .map(String::as_str)
                        .unwrap_or("right")
                        == zone
            })
            .cloned()
            .collect();
        let horizontal = crate::layout::horizontal(zone);
        let height = f32::from(window.viewport_size().height);
        let width = f32::from(window.viewport_size().width);
        let both = self.has_zone("top") && self.has_zone("bottom");
        let size = if horizontal {
            self.preferences
                .layout
                .size(zone)
                .min(height * if both { 0.35 } else { 0.45 })
        } else {
            let sidebar = match self.preferences.layout.sidebar_mode {
                crate::layout::SidebarMode::Hidden => 8.,
                crate::layout::SidebarMode::Rail => 78.,
                _ if width < 850. => 78.,
                _ => self.preferences.layout.sidebar_width + 6.,
            };
            let remaining = width
                - 24.
                - sidebar
                - 12.
                - if crate::layout::horizontal(&self.preferences.layout.navigation_position) {
                    0.
                } else {
                    76.
                };
            let both = self.has_zone("left") && self.has_zone("right");
            let maximum = if width < 1100. {
                if both {
                    (remaining - 12.) / 2.
                } else {
                    remaining - 16.
                }
            } else if both {
                (remaining - 304.) / 2.
            } else {
                remaining - 280.
            };
            self.preferences.layout.size(zone).min(maximum).max(150.)
        };
        let mut cards = div()
            .id(SharedString::from(format!("zone-cards-{zone}")))
            .size_full()
            .flex()
            .gap(px(12.))
            .when(horizontal, |d| d.overflow_x_scroll())
            .when(!horizontal, |d| d.flex_col().overflow_y_scroll());
        for panel in panels {
            cards = cards.child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .when(horizontal, |d| d.min_w(px(300.)).h_full())
                    .when(!horizontal, |d| d.min_h(px(180.)).w_full())
                    .rounded(px(20.))
                    .border_1()
                    .border_color(self.palette.border)
                    .bg(self.palette.surface)
                    .overflow_hidden()
                    .child(self.record_bounds(&panel))
                    .child(self.background_layer(&panel, cx))
                    .child(self.render_panel(&panel, window, cx)),
            );
        }
        div()
            .relative()
            .flex_shrink_0()
            .min_w_0()
            .min_h_0()
            .when(horizontal, |d| d.w_full().h(px(size)))
            .when(!horizontal, |d| d.h_full().w(px(size)))
            .child(self.record_bounds(&format!("zone-{zone}")))
            .child(cards)
            .child(self.resize_handle(
                zone,
                match zone {
                    "left" => "right",
                    "right" => "left",
                    "top" => "bottom",
                    _ => "top",
                },
                cx,
            ))
            .into_any_element()
    }
    pub(super) fn render_panel(
        &mut self,
        panel: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (key, title) = match panel {
            "members" => ("members", "Membres"),
            "pins" => ("pins", "Épinglés"),
            "soundboard" => ("soundboard", "Soundboard"),
            "memeboard" => ("memeboard", "Memeboard"),
            _ => ("transcription", "Transcription"),
        };
        let count = match key {
            "soundboard" => self.sounds.iter().filter(|s| s.kind != "voice").count(),
            "memeboard" => self.memes.len(),
            "members" => self
                .preferences
                .active_room
                .as_ref()
                .and_then(|room| self.details.get(room))
                .map(|details| details.membres.len())
                .unwrap_or_default(),
            "pins" => self
                .preferences
                .active_room
                .as_ref()
                .and_then(|room| self.pins.get(room))
                .map(Vec::len)
                .unwrap_or_default(),
            _ => 0,
        };
        let horizontal = crate::layout::horizontal(
            self.preferences
                .panel_positions
                .get(key)
                .map(String::as_str)
                .unwrap_or("right"),
        );
        let header = div()
            .id(SharedString::from(format!("panel-header-{key}")))
            .px(px(12.))
            .pt(px(10.))
            .pb(px(8.))
            .flex_shrink_0()
            .when(horizontal, |d| d.py(px(4.)))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .id(SharedString::from(format!("drag-{key}")))
                    .cursor_move()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .min_w_0()
                    .on_drag(
                        DraggedPanel {
                            key: key.into(),
                            title: title.into(),
                        },
                        |panel, _, _, cx| cx.new(|_| panel.clone()),
                    )
                    .child(div().text_color(self.palette.outline).child("⠿"))
                    .child(
                        div()
                            .font_family("Sion Heading")
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(13.))
                            .text_ellipsis()
                            .child(title),
                    ),
            )
            .when(key != "transcription", |d| {
                d.child(
                    div()
                        .px_2()
                        .py(px(2.))
                        .rounded_full()
                        .bg(self.palette.high)
                        .text_size(px(10.))
                        .text_color(self.palette.muted)
                        .child(match key {
                            "soundboard" => {
                                format!("{count} son{}", if count == 1 { "" } else { "s" })
                            }
                            "memeboard" => {
                                format!("{count} mème{}", if count == 1 { "" } else { "s" })
                            }
                            "members" => {
                                format!("{count} membre{}", if count == 1 { "" } else { "s" })
                            }
                            _ => count.to_string(),
                        }),
                )
            })
            .child(div().flex_1())
            .child(self.layout_menu(key, cx))
            .child(
                self.icon_button(
                    SharedString::from(format!("close-{key}")),
                    IconName::X,
                    UiAction::Panel(key),
                    cx,
                )
                .w(px(26.))
                .h(px(26.))
                .text_color(self.palette.accent),
            );
        let body = match key {
            "members" => self.render_members(cx),
            "pins" => self.render_pins(cx),
            "soundboard" => self.render_board(false, window, cx),
            "memeboard" => self.render_board(true, window, cx),
            _ => self.render_transcription(cx),
        };
        let mut card = div().size_full().flex().flex_col().child(header);
        if !horizontal && matches!(key, "soundboard" | "memeboard") {
            if let Some(space) = self
                .preferences
                .active_space
                .as_ref()
                .and_then(|id| self.rooms.iter().find(|room| &room.id == id))
            {
                card = card.child(
                    div()
                        .px_3()
                        .pb_2()
                        .text_size(px(10.))
                        .text_color(self.palette.muted)
                        .child(format!("Vocal · {}", space.name)),
                );
            }
        }
        card.child(body).into_any_element()
    }

    fn render_members(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let horizontal = crate::layout::horizontal(
            self.preferences
                .panel_positions
                .get("members")
                .map(String::as_str)
                .unwrap_or("right"),
        );
        let room = self.preferences.active_room.clone().unwrap_or_default();
        let Some(details) = self.details.get(&room).cloned() else {
            return div()
                .px_2()
                .pb_2()
                .child(self.caption("Chargement des membres…"))
                .into_any_element();
        };
        let mut body = div()
            .id("members-body")
            .px_2()
            .pb_2()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .overflow_hidden();
        if horizontal {
            body = body.overflow_x_scroll().items_start().gap_1().children(
                details
                    .membres
                    .iter()
                    .map(|member| self.render_member(member, details.moi, true, cx)),
            );
        } else {
            let entity = cx.entity();
            body = body.child(
                uniform_list(
                    SharedString::from(format!("members-{room}")),
                    details.membres.len(),
                    move |range, _, cx| {
                        entity.update(cx, |this, cx| {
                            range
                                .map(|i| {
                                    this.render_member(&details.membres[i], details.moi, false, cx)
                                })
                                .collect::<Vec<_>>()
                        })
                    },
                )
                .flex_1()
                .min_h_0()
                .w_full(),
            );
        }
        body.into_any_element()
    }

    fn render_member(
        &self,
        member: &sion_matrix::MembreSalon,
        moi: i64,
        horizontal: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let avatar = if let Some(url) = &member.avatar_url {
            self.image(url, 32.)
        } else {
            div()
                .size(px(32.))
                .flex_shrink_0()
                .rounded_full()
                .bg(p.high)
                .text_color(p.muted)
                .flex()
                .items_center()
                .justify_center()
                .child(
                    member
                        .display_name
                        .chars()
                        .next()
                        .unwrap_or('?')
                        .to_uppercase()
                        .to_string(),
                )
                .into_any_element()
        };
        let mut items = vec![];
        if member.user_id != self.user_id() {
            items.push((
                "Message privé".into(),
                UiAction::Mutate(Mutation::DirectMessage, member.user_id.clone(), Value::Null),
            ));
            items.push((
                "Bloquer".into(),
                UiAction::Mutate(Mutation::Ignore, member.user_id.clone(), Value::Null),
            ));
            if moi >= 50 && member.power_level < moi {
                items.extend([
                    (
                        "Expulser".into(),
                        UiAction::Form(FormKind::Kick, member.user_id.clone()),
                    ),
                    (
                        "Bannir".into(),
                        UiAction::Form(FormKind::Ban, member.user_id.clone()),
                    ),
                    (
                        "Modifier les droits".into(),
                        UiAction::Form(FormKind::Power, member.user_id.clone()),
                    ),
                ]);
            }
        }
        let presence = match member.presence.as_deref() {
            Some("online") => "En ligne",
            Some("unavailable") => "Absent",
            _ => "Hors ligne",
        };
        let mut card = div()
            .relative()
            .h(px(56.))
            .flex_shrink_0()
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("member-{}", member.user_id)))
            })
            .px_2()
            .py_2()
            .rounded(px(10.))
            .flex()
            .items_center()
            .gap_2()
            .hover(|s| s.bg(p.high))
            .when(horizontal, |d| d.w(px(230.)).flex_shrink_0())
            .child(avatar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_ellipsis()
                            .child(member.display_name.clone()),
                    )
                    .child(self.caption(if member.power_level >= 100 {
                        "Administrateur"
                    } else if member.power_level >= 50 {
                        "Modérateur"
                    } else {
                        presence
                    })),
            )
            .child(
                div()
                    .size(px(6.))
                    .rounded_full()
                    .bg(if presence == "En ligne" {
                        p.green
                    } else {
                        p.outline
                    }),
            );
        if !items.is_empty() {
            card = card.child(self.action_menu(
                &format!("member-actions-{}", member.user_id),
                items,
                cx,
            ));
        }
        card.into_any_element()
    }

    fn render_pins(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let messages = self
            .preferences
            .active_room
            .as_ref()
            .and_then(|room| self.pins.get(room))
            .cloned()
            .unwrap_or_default();
        let horizontal = crate::layout::horizontal(
            self.preferences
                .panel_positions
                .get("pins")
                .map(String::as_str)
                .unwrap_or("right"),
        );
        let mut body = div()
            .id("pins-body")
            .px_2()
            .pb_2()
            .flex_1()
            .min_h_0()
            .flex()
            .gap_2()
            .when(!horizontal, |d| d.flex_col().overflow_y_scroll())
            .when(horizontal, |d| d.overflow_x_scroll().items_start());
        if messages.is_empty() {
            body = body.child(self.caption("Aucun message épinglé."));
        }
        for message in messages {
            let mut items = vec![];
            if message.loaded {
                items.push((
                    "Voir le message".into(),
                    UiAction::Jump(message.event_id.clone()),
                ));
            }
            if let Some(url) = message.source_url {
                items.push((
                    "Ouvrir le média".into(),
                    UiAction::Preview(url, "Média épinglé".into()),
                ));
            }
            if self.can_manage() {
                items.push((
                    "Désépingler".into(),
                    UiAction::Pin(message.event_id.clone()),
                ));
            }
            let action = UiAction::Jump(message.event_id.clone());
            let card = div()
                .id(SharedString::from(format!("pinned-{}", message.event_id)))
                .p_2()
                .rounded(px(8.))
                .flex()
                .items_start()
                .gap_2()
                .hover(|s| s.bg(self.palette.high))
                .when(horizontal, |d| {
                    d.w(px(250.))
                        .h(px(78.))
                        .flex_shrink_0()
                        .bg(self.palette.high)
                })
                .cursor_pointer()
                .on_click(
                    cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_ellipsis()
                                .child(message.sender),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(self.palette.muted)
                                .text_ellipsis()
                                .child(message.text),
                        ),
                )
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "pinned-actions-{}",
                            message.event_id
                        )))
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(self.action_menu(
                            &format!("pin-menu-{}", message.event_id),
                            items,
                            cx,
                        )),
                );
            body = body.child(card);
        }
        body.into_any_element()
    }
    fn render_transcription(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let messages = self.selected_transcript();
        let horizontal = crate::layout::horizontal(
            self.preferences
                .panel_positions
                .get("transcription")
                .map(String::as_str)
                .unwrap_or("right"),
        );
        let mut tools = div()
            .id("transcription-tools")
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .flex_shrink_0()
            .when(horizontal, |d| d.w(px(200.)).overflow_y_scroll());
        let mut body = div()
            .id("transcription-body")
            .p_3()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3();
        #[cfg(feature = "native-voice")]
        {
            tools = tools.child(self.button("transcription-arm", if self.voice.transcription_armed { "Arrêter ma participation" } else { "Participer à la transcription" }, UiAction::Transcribe, cx).primary().disabled(self.voice.room.is_none()))
                .child(self.caption(if self.voice.transcribing { "Transcription de ton micro en cours." } else if self.voice.transcription_armed { "En attente d'un deuxième participant." } else { "La transcription démarre quand au moins deux personnes participent. Chaque personne transcrit son propre micro." }));
        }
        if self.preferences.transcription_model.is_none() {
            tools = tools.child(self.button(
                "transcription-model",
                "Choisir le modèle local",
                UiAction::PickTranscriptionModel,
                cx,
            ));
        }
        let mut meetings = div().flex().flex_wrap().gap_2();
        for (session, ts) in self.transcript_meetings() {
            let label = if session.is_empty() {
                "Anciennes transcriptions".into()
            } else {
                chrono::DateTime::from_timestamp_millis(ts)
                    .map(|date| {
                        date.with_timezone(&chrono::Local)
                            .format("%d/%m à %H:%M")
                            .to_string()
                    })
                    .unwrap_or_else(|| "Réunion".into())
            };
            let selected = messages
                .first()
                .is_some_and(|event| event.content["session"].as_str().unwrap_or("") == session);
            meetings = meetings.child(
                self.button(
                    SharedString::from(format!("meeting-{session}")),
                    label,
                    UiAction::TranscriptSession(session),
                    cx,
                )
                .ghost()
                .selected(selected),
            );
        }
        body = body.child(meetings);
        for message in &messages {
            if message.type_ != "com.sion.transcript" {
                continue;
            }
            body = body.child(
                div()
                    .p_3()
                    .rounded(px(12.))
                    .bg(self.palette.card)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.caption(message.sender.clone()))
                    .child(
                        message.content["text"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned(),
                    ),
            );
        }
        if messages.is_empty() {
            body = body.child(self.caption("Aucune transcription publiée dans ce salon."));
        }
        tools = tools.child(
            self.button(
                "summarize-transcript",
                "Générer un compte-rendu local",
                UiAction::Summarize,
                cx,
            )
            .disabled(messages.is_empty()),
        );
        tools = tools.child(
            self.button(
                "copy-transcription",
                "Copier la transcription",
                UiAction::Copy(
                    messages
                        .iter()
                        .filter(|message| message.type_ == "com.sion.transcript")
                        .map(|message| {
                            format!(
                                "{} : {}",
                                message.sender,
                                message.content["text"].as_str().unwrap_or_default()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                cx,
            )
            .ghost(),
        );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .gap_2()
            .px_2()
            .pb_2()
            .when(!horizontal, |d| d.flex_col())
            .child(tools)
            .child(body)
            .into_any_element()
    }
}
