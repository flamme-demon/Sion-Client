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
        let panels: Vec<_> = self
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
                crate::layout::SidebarMode::Rail => 72.,
                _ if width < 850. => 72.,
                _ => self.preferences.layout.sidebar_width,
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
            "soundboard" => self.sounds.len(),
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
                            .font_family("Outfit")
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
                        .child(count.to_string()),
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
                        .child(format!("Bibliothèque · {}", space.name)),
                );
            }
        }
        card.child(body).into_any_element()
    }

    fn render_members(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let horizontal = crate::layout::horizontal(
            self.preferences
                .panel_positions
                .get("members")
                .map(String::as_str)
                .unwrap_or("right"),
        );
        let details = self
            .preferences
            .active_room
            .as_ref()
            .and_then(|room| self.details.get(room))
            .cloned();
        let mut body = div()
            .id("members-body")
            .px_2()
            .pb_2()
            .flex_1()
            .min_h_0()
            .flex()
            .gap_1()
            .when(!horizontal, |d| d.flex_col().overflow_y_scroll())
            .when(horizontal, |d| d.overflow_x_scroll().items_start());
        if let Some(details) = details {
            let mut members = details.membres;
            members.sort_by(|a, b| {
                b.power_level
                    .cmp(&a.power_level)
                    .then(a.display_name.cmp(&b.display_name))
            });
            for member in members {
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
                        UiAction::Mutate(
                            Mutation::DirectMessage,
                            member.user_id.clone(),
                            Value::Null,
                        ),
                    ));
                    items.push((
                        "Bloquer".into(),
                        UiAction::Mutate(Mutation::Ignore, member.user_id.clone(), Value::Null),
                    ));
                    if details.moi >= 50 && member.power_level < details.moi {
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
    fn render_board(
        &mut self,
        meme: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let index = usize::from(meme);
        let panel = if meme { "memeboard" } else { "soundboard" };
        let horizontal = crate::layout::horizontal(
            self.preferences
                .panel_positions
                .get(panel)
                .map(String::as_str)
                .unwrap_or("right"),
        );
        let favorites = if meme {
            &self.preferences.meme_favorites
        } else {
            &self.preferences.sound_favorites
        };
        let search = self.board_search[index].read(cx).value().to_lowercase();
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
            (self.board_category[index].is_empty()
                || entry.2 == self.board_category[index]
                || entry
                    .2
                    .starts_with(&format!("{}/", self.board_category[index])))
                && (search.is_empty()
                    || format!("{} {}", entry.1, entry.2)
                        .to_lowercase()
                        .contains(&search))
                && (!self.board_favorites[index] || favorites.contains(&entry.0))
                && (!self.board_top[index] || counts.get(&entry.0).copied().unwrap_or_default() > 0)
        });
        entries.sort_by(|a, b| {
            if self.board_top[index] {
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
                UiAction::BoardCategory(meme, String::new()),
                cx,
            )
            .ghost()
            .selected(self.board_category[index].is_empty()),
        );
        for category in categories {
            categories_row = categories_row.child(
                self.button(
                    SharedString::from(format!(
                        "category-{}-{category}",
                        if meme { "meme" } else { "sound" }
                    )),
                    category.clone(),
                    UiAction::BoardCategory(meme, category.clone()),
                    cx,
                )
                .ghost()
                .selected(self.board_category[index] == category),
            );
        }
        let mut grid = div()
            .id(if meme { "meme-grid" } else { "sound-grid" })
            .flex_1()
            .min_h_0()
            .flex()
            .content_start()
            .gap(px(10.))
            .when(!horizontal, |d| d.overflow_y_scroll().flex_wrap())
            .when(horizontal, |d| d.overflow_x_scroll().items_start());
        if entries.is_empty() {
            grid = grid.child(div().p_3().child(self.caption(if self.board_top[index] {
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
                .group("board-card")
                .relative()
                .min_w_0()
                .when(!horizontal, |d| d.w(relative(0.48)).min_h(px(116.)))
                .when(horizontal, |d| d.w(px(210.)).h(px(82.)).flex_shrink_0())
                .p_3()
                .rounded(px(14.))
                .bg(p.high)
                .border_1()
                .border_color(p.border)
                .cursor_pointer()
                .hover(|style| style.border_color(p.accent))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)),
                )
                .flex()
                .when(!horizontal, |d| d.flex_col())
                .when(horizontal, |d| d.items_center())
                .gap_2()
                .child(
                    div()
                        .size(px(38.))
                        .flex_shrink_0()
                        .rounded(px(10.))
                        .bg(p.secondary_container)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(20.))
                        .child(emoji),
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
                                .child(label),
                        )
                        .child(self.caption(category)),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("favorite-wrap-{id}")))
                        .absolute()
                        .top_1()
                        .right_1()
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            self.button(
                                SharedString::from(format!("favorite-{id}")),
                                if favorites.contains(&id) {
                                    "★"
                                } else {
                                    "☆"
                                },
                                UiAction::BoardFavorite(meme, id.clone()),
                                cx,
                            )
                            .ghost()
                            .xsmall()
                            .text_color(p.accent),
                        ),
                );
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
                        .absolute()
                        .bottom_1()
                        .right_1()
                        .invisible()
                        .group_hover("board-card", |s| s.visible())
                        .bg(p.high)
                        .rounded(px(8.))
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
                            .ghost()
                            .xsmall(),
                        )
                        .child(self.icon_button(
                            SharedString::from(format!("delete-entry-{id}")),
                            IconName::Trash,
                            UiAction::Form(FormKind::DeleteBoardEntry, id.clone()),
                            cx,
                        )),
                );
            }
            grid = grid.child(card.child(self.record_bounds(&format!("board-card-{id}"))));
        }
        let mut items = vec![(
            "Importer et découper".into(),
            UiAction::Form(
                if meme {
                    FormKind::ImportMeme
                } else {
                    FormKind::ImportSound
                },
                String::new(),
            ),
        )];
        if self.board.is_none() {
            items.push((
                "Créer ou synchroniser ma bibliothèque".into(),
                UiAction::Mutate(Mutation::BoardInitialize, String::new(), Value::Null),
            ));
        }
        if !meme {
            items.push((
                "Générer une voix".into(),
                UiAction::Form(FormKind::GenerateVoice, String::new()),
            ));
        }
        let tools = self.action_menu(if meme { "meme-tools" } else { "sound-tools" }, items, cx);
        let mut category_items = vec![(
            "Toutes les catégories".into(),
            UiAction::BoardCategory(meme, String::new()),
        )];
        let mut categories: Vec<_> = if meme {
            self.memes.iter().map(|e| e.category.clone()).collect()
        } else {
            self.sounds.iter().map(|e| e.category.clone()).collect()
        };
        categories.sort();
        categories.dedup();
        category_items.extend(
            categories
                .into_iter()
                .map(|category| (category.clone(), UiAction::BoardCategory(meme, category))),
        );
        let category_menu = self.action_menu(
            if meme {
                "meme-categories"
            } else {
                "sound-categories"
            },
            category_items,
            cx,
        );
        let controls = div()
            .id(if meme {
                "meme-controls"
            } else {
                "sound-controls"
            })
            .when(horizontal, |d| {
                d.overflow_x_scroll().items_center().h(px(34.))
            })
            .flex()
            .gap_2()
            .min_w_0()
            .when(!horizontal, |d| d.flex_col());
        let controls = controls
            .min_h_0()
            .gap_2()
            .flex_shrink_0()
            .child(
                div()
                    .when(horizontal, |d| d.w(px(240.)).flex_shrink_0())
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.board_search[index]).cleanable(true)),
                    )
                    .child(tools)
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
                            if self.board_top[index] { "TOP" } else { "Tous" },
                            UiAction::BoardTop(meme),
                            cx,
                        )
                        .selected(self.board_top[index]),
                    )
                    .child(
                        self.button(
                            if meme {
                                "meme-favorites"
                            } else {
                                "sound-favorites"
                            },
                            "★",
                            UiAction::BoardFavorites(meme),
                            cx,
                        )
                        .ghost()
                        .xsmall()
                        .selected(self.board_favorites[index]),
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
            .when(horizontal, |d| d.child(category_menu))
            .when(!horizontal, |d| d.child(categories_row));
        let mut volume = Some(
            div()
                .flex_shrink_0()
                .h(px(30.))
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
        );
        let controls = if horizontal {
            controls.child(volume.take().unwrap())
        } else {
            controls
        };
        let body = div()
            .px(px(12.))
            .pb_2()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(controls)
            .child(grid);
        let body = if horizontal {
            body
        } else {
            body.child(volume.take().unwrap())
        };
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
