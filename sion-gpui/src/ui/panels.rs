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
    pub(super) fn has_zone(&self, zone: &str) -> bool {
        self.preferences.panels.iter().any(|panel| {
            self.preferences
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
        let panels: Vec<String> = self
            .preferences
            .panels
            .iter()
            .filter(|panel| {
                self.preferences
                    .panel_positions
                    .get(*panel)
                    .map(String::as_str)
                    .unwrap_or("right")
                    == zone
            })
            .cloned()
            .collect();
        let horizontal = zone == "top" || zone == "bottom";
        let mut area = div()
            .flex()
            .gap_3()
            .flex_shrink_0()
            .when(horizontal, |area| area.h(px(230.)).w_full())
            .when(!horizontal, |area| {
                area.w(px(self.preferences.panel_width)).h_full().flex_col()
            });
        for panel in panels {
            area = area.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .rounded(px(20.))
                    .bg(self.palette.surface)
                    .overflow_hidden()
                    .child(self.render_panel(&panel, window, cx)),
            );
        }
        area.into_any_element()
    }
    pub(super) fn render_panel(
        &mut self,
        panel: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (key, title) = match panel {
            "members" => ("members", "Membres"),
            "pins" => ("pins", "Messages épinglés"),
            "soundboard" => ("soundboard", "Soundboard"),
            "memeboard" => ("memeboard", "Memeboard"),
            _ => ("transcription", "Transcription"),
        };
        let target = key.to_owned();
        let header = div()
            .id(SharedString::from(format!("panel-header-{key}")))
            .px_3()
            .py_2()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_1()
            .border_b_1()
            .border_color(self.palette.border)
            .cursor_move()
            .on_drag(
                DraggedPanel {
                    key: key.into(),
                    title: title.into(),
                },
                |panel, _, _, cx| cx.new(|_| panel.clone()),
            )
            .on_drop(cx.listener(move |this, panel: &DraggedPanel, _, cx| {
                if panel.key != target {
                    this.preferences.panels.retain(|key| key != &panel.key);
                    let position = this
                        .preferences
                        .panels
                        .iter()
                        .position(|key| key == &target)
                        .unwrap_or_default();
                    this.preferences.panels.insert(position, panel.key.clone());
                    let zone = this
                        .preferences
                        .panel_positions
                        .get(&target)
                        .cloned()
                        .unwrap_or_else(|| "right".into());
                    this.preferences
                        .panel_positions
                        .insert(panel.key.clone(), zone);
                    this.persist();
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex_1()
                    .min_w(px(80.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                self.button(
                    SharedString::from(format!("{key}-left")),
                    "←",
                    UiAction::MovePanel(key.into(), "left".into()),
                    cx,
                )
                .ghost(),
            )
            .child(
                self.button(
                    SharedString::from(format!("{key}-right")),
                    "→",
                    UiAction::MovePanel(key.into(), "right".into()),
                    cx,
                )
                .ghost(),
            )
            .child(
                self.button(
                    SharedString::from(format!("{key}-top")),
                    "↑",
                    UiAction::MovePanel(key.into(), "top".into()),
                    cx,
                )
                .ghost(),
            )
            .child(
                self.button(
                    SharedString::from(format!("{key}-bottom")),
                    "↓",
                    UiAction::MovePanel(key.into(), "bottom".into()),
                    cx,
                )
                .ghost(),
            )
            .child(self.icon_button(
                SharedString::from(format!("close-{key}")),
                IconName::X,
                UiAction::Panel(key),
                cx,
            ));
        let body = match key {
            "members" => self.render_members(cx),
            "pins" => self.render_pins(cx),
            "soundboard" => self.render_board(false, window, cx),
            "memeboard" => self.render_board(true, window, cx),
            _ => self.render_transcription(cx),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_members(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let details = self
            .preferences
            .active_room
            .as_ref()
            .and_then(|room| self.details.get(room))
            .cloned();
        let mut body = div()
            .id("members-body")
            .p_3()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2();
        if let Some(details) = details {
            body = body.child(self.caption(format!("{} membres", details.membres.len())));
            for member in details.membres {
                let avatar = member.avatar_url.as_ref().map(|url| self.image(url, 30.));
                let mut card = div()
                    .p_2()
                    .rounded(px(12.))
                    .hover(|style| style.bg(p.card))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .children(avatar)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(div().text_ellipsis().child(member.display_name.clone()))
                                    .child(self.caption(if member.power_level >= 100 {
                                        "Administrateur".to_owned()
                                    } else if member.power_level >= 50 {
                                        "Modérateur".to_owned()
                                    } else {
                                        member
                                            .presence
                                            .clone()
                                            .unwrap_or_else(|| member.user_id.clone())
                                    })),
                            )
                            .when(member.user_id != self.user_id(), |row| {
                                row.child(self.icon_button(
                                    SharedString::from(format!("dm-{}", member.user_id)),
                                    IconName::MessageCircle,
                                    UiAction::Mutate(
                                        Mutation::DirectMessage,
                                        member.user_id.clone(),
                                        Value::Null,
                                    ),
                                    cx,
                                ))
                            }),
                    );
                if details.moi >= 50
                    && member.power_level < details.moi
                    && member.user_id != self.user_id()
                {
                    card = card.child(
                        div()
                            .flex()
                            .gap_1()
                            .child(
                                self.button(
                                    SharedString::from(format!("kick-{}", member.user_id)),
                                    "Expulser",
                                    UiAction::Form(FormKind::Kick, member.user_id.clone()),
                                    cx,
                                )
                                .ghost(),
                            )
                            .child(
                                self.button(
                                    SharedString::from(format!("ban-{}", member.user_id)),
                                    "Bannir",
                                    UiAction::Form(FormKind::Ban, member.user_id.clone()),
                                    cx,
                                )
                                .ghost(),
                            ),
                    );
                    card = card.child(
                        self.button(
                            SharedString::from(format!("power-{}", member.user_id)),
                            "Modifier les droits",
                            UiAction::Form(FormKind::Power, member.user_id.clone()),
                            cx,
                        )
                        .ghost(),
                    );
                }
                if member.user_id != self.user_id() {
                    card = card.child(
                        self.button(
                            SharedString::from(format!("ignore-{}", member.user_id)),
                            "Bloquer",
                            UiAction::Mutate(Mutation::Ignore, member.user_id.clone(), Value::Null),
                            cx,
                        )
                        .ghost(),
                    );
                }
                body = body.child(card);
            }
        } else {
            body = body.child(self.caption("Chargement des membres…"));
        }
        body.into_any_element()
    }

    fn render_pins(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let messages = self
            .preferences
            .active_room
            .as_ref()
            .and_then(|room| self.pins.get(room))
            .cloned()
            .unwrap_or_default();
        let mut body = div()
            .id("pins-body")
            .p_3()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3();
        if messages.is_empty() {
            body = body.child(self.caption("Aucun message épinglé."));
        }
        for message in messages {
            body = body.child(
                div()
                    .p_3()
                    .rounded(px(12.))
                    .bg(self.palette.card)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(message.sender),
                    )
                    .child(div().child(message.text))
                    .when(message.loaded, |card| {
                        card.child(
                            self.button(
                                SharedString::from(format!("jump-pin-{}", message.event_id)),
                                "Voir le message",
                                UiAction::Jump(message.event_id.clone()),
                                cx,
                            )
                            .ghost(),
                        )
                    })
                    .when_some(message.source_url.clone(), |card, url| {
                        card.child(self.button(
                            SharedString::from(format!("open-pin-{}", message.event_id)),
                            "Ouvrir le média",
                            UiAction::Preview(url, "media".into()),
                            cx,
                        ))
                    })
                    .when(self.can_manage(), |card| {
                        card.child(
                            self.button(
                                SharedString::from(format!("remove-pin-{}", message.event_id)),
                                "Désépingler",
                                UiAction::Pin(message.event_id),
                                cx,
                            )
                            .ghost(),
                        )
                    }),
            );
        }
        body.into_any_element()
    }

    fn render_board(
        &mut self,
        meme: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let search = self.board_search.read(cx).value().to_lowercase();
        let counts = if meme {
            &self.preferences.meme_counts
        } else {
            &self.preferences.sound_counts
        };
        let mut entries: Vec<(String, String, String, String)> = if meme {
            self.memes
                .iter()
                .map(|entry| {
                    (
                        entry.event_id.clone(),
                        entry.label.clone(),
                        entry.category.clone(),
                        entry.emoji.clone().unwrap_or_else(|| "🎬".into()),
                    )
                })
                .collect()
        } else {
            self.sounds
                .iter()
                .map(|entry| {
                    (
                        entry.event_id.clone(),
                        entry.label.clone(),
                        entry.category.clone(),
                        entry.emoji.clone().unwrap_or_else(|| "♫".into()),
                    )
                })
                .collect()
        };
        let mut categories: Vec<String> = entries.iter().map(|entry| entry.2.clone()).collect();
        categories.sort();
        categories.dedup();
        entries.retain(|entry| {
            (self.board_category.is_empty()
                || entry.2 == self.board_category
                || entry.2.starts_with(&format!("{}/", self.board_category)))
                && (search.is_empty()
                    || format!("{} {}", entry.1, entry.2)
                        .to_lowercase()
                        .contains(&search))
                && (!self.board_top || counts.get(&entry.0).copied().unwrap_or_default() > 0)
        });
        entries.sort_by(|a, b| {
            if self.board_top {
                counts.get(&b.0).cmp(&counts.get(&a.0)).then(a.1.cmp(&b.1))
            } else {
                a.1.cmp(&b.1)
            }
        });
        let mut categories_row = div().flex().flex_wrap().gap_1().child(
            self.button(
                if meme {
                    "meme-all-categories"
                } else {
                    "sound-all-categories"
                },
                "Toutes",
                UiAction::BoardCategory(String::new()),
                cx,
            )
            .ghost()
            .selected(self.board_category.is_empty()),
        );
        for category in categories {
            categories_row = categories_row.child(
                self.button(
                    SharedString::from(format!(
                        "category-{}-{category}",
                        if meme { "meme" } else { "sound" }
                    )),
                    category.clone(),
                    UiAction::BoardCategory(category.clone()),
                    cx,
                )
                .ghost()
                .selected(self.board_category == category),
            );
        }
        let mut grid = div()
            .id(if meme { "meme-grid" } else { "sound-grid" })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_wrap()
            .content_start()
            .gap_2();
        if entries.is_empty() {
            grid = grid.child(div().p_3().child(self.caption(if self.board_top {
                "Ton TOP se remplira avec les prochains lancements."
            } else {
                "Aucun média dans cette sélection."
            })));
        }
        for (id, label, category, emoji) in entries {
            let action = if meme {
                UiAction::Meme(id.clone())
            } else {
                UiAction::Sound(id.clone())
            };
            let mut card = div()
                .id(SharedString::from(format!(
                    "board-{}-{id}",
                    if meme { "meme" } else { "sound" }
                )))
                .w(relative(0.47))
                .min_h(px(104.))
                .p_3()
                .rounded(px(14.))
                .bg(p.card)
                .border_1()
                .border_color(p.border)
                .cursor_pointer()
                .hover(|style| style.border_color(p.accent))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)),
                )
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_2xl().child(emoji))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label),
                )
                .child(self.caption(category));
            let can_edit = if meme {
                self.memes
                    .iter()
                    .find(|entry| entry.event_id == id)
                    .is_some_and(|entry| entry.sender_id == self.user_id())
            } else {
                self.sounds
                    .iter()
                    .find(|entry| entry.event_id == id)
                    .is_some_and(|entry| entry.sender_id == self.user_id())
            } || self.can_manage();
            if can_edit {
                // Stop card bubbling so editing never also starts playback.
                card = card.child(
                    div()
                        .id(SharedString::from(format!("edit-board-{id}")))
                        .flex()
                        .gap_1()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            self.button(
                                SharedString::from(format!("edit-entry-{id}")),
                                "Modifier",
                                UiAction::Form(
                                    if meme {
                                        FormKind::EditMeme
                                    } else {
                                        FormKind::EditSound
                                    },
                                    id.clone(),
                                ),
                                cx,
                            )
                            .ghost(),
                        )
                        .child(self.icon_button(
                            SharedString::from(format!("delete-entry-{id}")),
                            IconName::Trash,
                            UiAction::Form(FormKind::DeleteBoardEntry, id),
                            cx,
                        )),
                );
            }
            grid = grid.child(card);
        }
        div()
            .p_3()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.board_search).cleanable(true)),
                    )
                    .child(self.icon_button(
                        if meme { "add-meme" } else { "add-sound" },
                        IconName::Plus,
                        UiAction::Form(
                            if meme {
                                FormKind::UploadMeme
                            } else {
                                FormKind::UploadSound
                            },
                            String::new(),
                        ),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        self.button(
                            if meme { "meme-top" } else { "sound-top" },
                            if self.board_top { "TOP" } else { "Tous" },
                            UiAction::BoardTop,
                            cx,
                        )
                        .selected(self.board_top),
                    )
                    .child(self.icon_button(
                        if meme {
                            "meme-refresh"
                        } else {
                            "sound-refresh"
                        },
                        IconName::RefreshCw,
                        UiAction::RefreshBoards,
                        cx,
                    )),
            )
            .child(categories_row)
            .child(grid)
            .child(
                self.button(
                    if meme { "import-meme" } else { "import-sound" },
                    "Importer et découper",
                    UiAction::Form(
                        if meme {
                            FormKind::ImportMeme
                        } else {
                            FormKind::ImportSound
                        },
                        String::new(),
                    ),
                    cx,
                )
                .ghost(),
            )
            .when(self.board.is_none(), |body| {
                body.child(
                    self.button(
                        "initialize-board",
                        "Créer ou synchroniser ma bibliothèque",
                        UiAction::Mutate(Mutation::BoardInitialize, String::new(), Value::Null),
                        cx,
                    )
                    .ghost(),
                )
            })
            .when(!meme, |body| {
                body.child(
                    self.button(
                        "generate-voice",
                        "Générer une voix",
                        UiAction::Form(FormKind::GenerateVoice, String::new()),
                        cx,
                    )
                    .ghost(),
                )
            })
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(p.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(self.caption(format!(
                        "Volume {} %",
                        (self.preferences.sound_volume * 100.).round()
                    )))
                    .child(self.button(
                        if meme {
                            "meme-volume-minus"
                        } else {
                            "sound-volume-minus"
                        },
                        "−",
                        UiAction::Volume(-0.1),
                        cx,
                    ))
                    .child(self.button(
                        if meme {
                            "meme-volume-plus"
                        } else {
                            "sound-volume-plus"
                        },
                        "+",
                        UiAction::Volume(0.1),
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn render_transcription(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let messages = self.selected_transcript();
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
            body = body.child(self.button("transcription-arm", if self.voice.transcription_armed { "Arrêter ma participation" } else { "Participer à la transcription" }, UiAction::Transcribe, cx).primary().disabled(self.voice.room.is_none()))
                .child(self.caption(if self.voice.transcribing { "Transcription de ton micro en cours." } else if self.voice.transcription_armed { "En attente d'un deuxième participant." } else { "La transcription démarre quand au moins deux personnes participent. Chaque personne transcrit son propre micro." }));
        }
        if self.preferences.transcription_model.is_none() {
            body = body.child(self.button(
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
        body = body.child(
            self.button(
                "summarize-transcript",
                "Générer un compte-rendu local",
                UiAction::Summarize,
                cx,
            )
            .disabled(messages.is_empty()),
        );
        body.child(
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
        )
        .into_any_element()
    }
}
