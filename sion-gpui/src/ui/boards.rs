//! Native counterparts of SoundboardPanel, MemeboardPanel and BoardPanel.css.
use super::*;
use gpui_component::menu::{ContextMenuExt, PopupMenuItem};
use std::hash::{Hash, Hasher};

#[derive(Hash)]
struct BoardCard {
    id: String,
    label: String,
    category: String,
    emoji: String,
    preview: Option<String>,
    editable: bool,
}

impl SionApp {
    fn board_pill(
        &self,
        id: String,
        label: String,
        selected: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.control(SharedString::from(id), action, cx)
            .px(px(12.))
            .py(px(5.))
            .rounded_full()
            .border_1()
            .border_color(if selected { p.accent } else { p.border })
            .when(selected, |d| d.bg(p.accent).text_color(p.on_accent))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(label)
    }

    pub(super) fn render_board(
        &mut self,
        meme: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let index = usize::from(meme);
        let panel = if meme { "memeboard" } else { "soundboard" };
        let zone = self
            .preferences
            .panel_positions
            .get(panel)
            .map(String::as_str)
            .unwrap_or("right");
        let horizontal = crate::layout::horizontal(zone);
        let query = self.board_search[index]
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let favorites = if meme {
            &self.preferences.meme_favorites
        } else {
            &self.preferences.sound_favorites
        };
        let counts = if meme {
            &self.preferences.meme_counts
        } else {
            &self.preferences.sound_counts
        };
        let mut entries: Vec<BoardCard> = if meme {
            self.memes
                .iter()
                .map(|e| BoardCard {
                    id: e.event_id.clone(),
                    label: e.label.clone(),
                    category: e.category.clone(),
                    emoji: e.emoji.clone().unwrap_or_else(|| "🎬".into()),
                    preview: e.apercu_mxc.clone(),
                    editable: self.board_can_upload
                        && (e.sender_id == self.user_id() || self.can_manage()),
                })
                .collect()
        } else {
            self.sounds
                .iter()
                .filter(|e| e.kind != "voice")
                .map(|e| BoardCard {
                    id: e.event_id.clone(),
                    label: e.label.clone(),
                    category: e.category.clone(),
                    emoji: e.emoji.clone().unwrap_or_else(|| "🔊".into()),
                    preview: None,
                    editable: self.board_can_upload
                        && (e.sender_id == self.user_id() || self.can_manage()),
                })
                .collect()
        };
        let mut paths: Vec<String> = entries
            .iter()
            .flat_map(|e| {
                let parts: Vec<_> = e.category.split('/').collect();
                (1..=parts.len())
                    .map(|i| parts[..i].join("/"))
                    .collect::<Vec<_>>()
            })
            .collect();
        paths.sort();
        paths.dedup();
        let selected = self.board_category[index].clone();
        entries.retain(|e| {
            (selected.is_empty()
                || e.category == selected
                || e.category.starts_with(&format!("{selected}/")))
                && (query.is_empty()
                    || format!("{} {}", e.label, e.category)
                        .to_lowercase()
                        .contains(&query))
                && (!self.board_favorites[index] || favorites.contains(&e.id))
                && (!self.board_top[index] || counts.get(&e.id).copied().unwrap_or_default() > 0)
        });
        if self.board_top[index] {
            entries.sort_by(|a, b| {
                counts
                    .get(&b.id)
                    .cmp(&counts.get(&a.id))
                    .then(a.label.cmp(&b.label))
            });
        }
        let mut filters = div()
            .id(SharedString::from(format!("{panel}-filters")))
            .flex()
            .gap(px(8.))
            .px(px(16.))
            .pt(px(4.))
            .pb(px(8.))
            .flex_shrink_0()
            .overflow_x_scroll()
            .child(self.board_pill(
                format!("{panel}-top"),
                "🔥 Top".into(),
                self.board_top[index],
                UiAction::BoardTop(meme),
                cx,
            ))
            .child(
                self.board_pill(
                    format!("{panel}-all"),
                    if meme {
                        t("memeboard.all")
                    } else {
                        t("soundboard.allCategories")
                    }
                    .into(),
                    !self.board_top[index] && selected.is_empty(),
                    UiAction::BoardCategory(meme, String::new()),
                    cx,
                ),
            );
        for path in paths.iter().filter(|path| !path.contains('/')) {
            filters = filters.child(self.board_pill(
                format!("{panel}-cat-{path}"),
                path.clone(),
                !self.board_top[index]
                    && (selected == *path || selected.starts_with(&format!("{path}/"))),
                UiAction::BoardCategory(meme, path.clone()),
                cx,
            ));
        }
        let anchor = if paths
            .iter()
            .any(|path| path.starts_with(&format!("{selected}/")))
        {
            selected.clone()
        } else {
            selected
                .rsplit_once('/')
                .map(|(parent, _)| parent.to_owned())
                .unwrap_or_default()
        };
        let children: Vec<_> = paths
            .iter()
            .filter(|path| {
                path.strip_prefix(&format!("{anchor}/"))
                    .is_some_and(|rest| !rest.contains('/'))
            })
            .cloned()
            .collect();
        let mut subfilters = div()
            .id(SharedString::from(format!("{panel}-subfilters")))
            .flex()
            .gap(px(8.))
            .px(px(16.))
            .pb(px(8.))
            .overflow_x_scroll()
            .flex_shrink_0();
        if !anchor.is_empty() && !children.is_empty() && !self.board_top[index] {
            let parent = anchor
                .rsplit_once('/')
                .map(|(parent, _)| parent.to_owned())
                .unwrap_or_default();
            subfilters = subfilters
                .child(self.board_pill(
                    format!("{panel}-back"),
                    "‹".into(),
                    false,
                    UiAction::BoardCategory(meme, parent),
                    cx,
                ))
                .child(self.board_pill(
                    format!("{panel}-category-all"),
                    t_args(
                        "soundboard.allOf",
                        &[("name", anchor.rsplit('/').next().unwrap_or(&anchor).into())],
                    ),
                    selected == anchor,
                    UiAction::BoardCategory(meme, anchor.clone()),
                    cx,
                ));
            for path in &children {
                subfilters = subfilters.child(self.board_pill(
                    format!("{panel}-sub-{path}"),
                    path.rsplit('/').next().unwrap_or(path).into(),
                    selected == *path,
                    UiAction::BoardCategory(meme, path.clone()),
                    cx,
                ));
            }
        }
        let upload = UiAction::Form(
            if meme {
                FormKind::ImportMeme
            } else {
                FormKind::ImportSound
            },
            String::new(),
        );
        let search = div()
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .flex_1()
            .min_h(px(if horizontal { 30. } else { 38. }))
            .pl(px(if horizontal { 8. } else { 12. }))
            .pr(px(6.))
            .py(px(if horizontal { 1. } else { 3. }))
            .rounded(px(if horizontal { 8. } else { 12. }))
            .bg(p.high)
            .border_1()
            .border_color(p.border)
            .text_color(p.muted)
            .child(Icon::new(IconName::Search).size(px(15.)))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.board_search[index])
                        .appearance(false)
                        .bordered(false)
                        .p_0()
                        .text_size(px(if horizontal { 11. } else { 12. })),
                ),
            )
            .when(self.board_can_upload, |d| {
                d.child(
                    self.control(SharedString::from(format!("add-{panel}")), upload, cx)
                        .relative()
                        .size(px(if horizontal { 24. } else { 26. }))
                        .rounded(px(8.))
                        .bg(p.green.opacity(0.12))
                        .text_color(p.green)
                        .text_size(px(20.))
                        .child("+")
                        .child(self.record_bounds(&format!("add-{panel}"))),
                )
            });
        let volume = self.render_board_volume(meme, horizontal, cx);
        let mut tools = div()
            .flex_shrink_0()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.));
        if horizontal {
            if !meme && self.board_can_upload {
                tools = tools.child(self.board_tabs(true, cx));
            }
            let mut category_items = vec![
                ("🔥 Top".into(), UiAction::BoardTop(meme)),
                (
                    if meme {
                        t("memeboard.all")
                    } else {
                        t("soundboard.allCategories")
                    }
                    .into(),
                    UiAction::BoardCategory(meme, String::new()),
                ),
            ];
            category_items.extend(paths.iter().map(|path| {
                (
                    path.replace('/', " · "),
                    UiAction::BoardCategory(meme, path.clone()),
                )
            }));
            tools = tools
                .child(div().w(px(240.)).min_w(px(128.)).child(search))
                .child(self.labeled_menu(
                    format!("{panel}-category"),
                    if self.board_top[index] {
                        "🔥 Top".into()
                    } else if selected.is_empty() {
                        if meme {
                            t("memeboard.all")
                        } else {
                            t("soundboard.allCategories")
                        }
                        .into()
                    } else {
                        selected.replace('/', " · ")
                    },
                    category_items,
                    cx,
                ));
        } else {
            tools = tools
                .px(px(16.))
                .pt(px(if meme { 0. } else { 12. }))
                .pb(px(if meme { 12. } else { 8. }))
                .child(search);
        }
        let width = self
            .module_bounds
            .borrow()
            .get(panel)
            .map(|bounds| f32::from(bounds.size.width))
            .unwrap_or(self.preferences.layout.size(zone) - 2.);
        let available = (width - 32.).max(100.);
        let columns = if meme {
            ((available + 10.) / 122.).floor().max(1.)
        } else {
            2.
        };
        let card_width = if horizontal {
            210.
        } else {
            (available - 10. * (columns - 1.)) / columns
        };
        let grid =
            if entries.is_empty() {
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .p(px(24.))
                    .text_center()
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .child(if self.board_top[index] {
                        t("gpui.ui.your_top_will_fill_up_as_you_play_items")
                    } else {
                        t("gpui.ui.no_media_in_this_selection")
                    })
                    .into_any_element()
            } else if horizontal {
                div()
                    .id(SharedString::from(format!("{panel}-grid")))
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .gap(px(8.))
                    .overflow_x_scroll()
                    .items_start()
                    .pt(px(4.))
                    .children(
                        entries
                            .iter()
                            .map(|entry| self.render_board_card(entry, meme, true, card_width, cx)),
                    )
                    .into_any_element()
            } else {
                // Keep variable-height labels and CSS-grid row alignment, while
                // building only rows near the viewport, even for large libraries.
                let columns = columns as usize;
                let rows = entries.len().div_ceil(columns);
                let mut signature = std::collections::hash_map::DefaultHasher::new();
                entries.hash(&mut signature);
                card_width.to_bits().hash(&mut signature);
                self.preferences.font_size.to_bits().hash(&mut signature);
                let signature = signature.finish();
                if self.board_layout_keys[index] != signature {
                    self.board_lists[index].reset(rows);
                    self.board_layout_keys[index] = signature;
                }
                let entity = cx.entity();
                list(self.board_lists[index].clone(), move |row, _, cx| {
                    entity.update(cx, |this, cx| {
                        div()
                            .w_full()
                            .px(px(16.))
                            .flex()
                            .gap(px(10.))
                            .pb(px(if row + 1 < rows { 10. } else { 0. }))
                            .children(entries.iter().skip(row * columns).take(columns).map(
                                |entry| this.render_board_card(entry, meme, false, card_width, cx),
                            ))
                            .into_any_element()
                    })
                })
                .with_sizing_behavior(ListSizingBehavior::Auto)
                .flex_1()
                .min_h_0()
                .min_w_0()
                .pt(px(4.))
                .pb(px(if meme { 16. } else { 12. }))
                .into_any_element()
            };
        let mut body = div().flex_1().min_h_0().min_w_0().flex().flex_col();
        if !meme && !horizontal && self.board_can_upload {
            body = body.child(self.board_tabs(false, cx));
        }
        if !meme && self.board_voice_tab && self.board_can_upload {
            return body.child(self.render_voice_library(cx)).into_any_element();
        }
        if horizontal {
            body = body
                .px(px(10.))
                .pb(px(8.))
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(tools.flex_1())
                        .child(div().w(px(140.)).child(volume)),
                )
                .child(grid);
        } else {
            body = body.child(tools).child(filters);
            if !anchor.is_empty() && !children.is_empty() && !self.board_top[index] {
                body = body.child(subfilters);
            }
            body = body.child(grid).child(
                div()
                    .px(px(16.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .child(volume),
            );
        }
        body.into_any_element()
    }

    fn render_board_card(
        &self,
        entry: &BoardCard,
        meme: bool,
        horizontal: bool,
        card_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let panel = if meme { "memeboard" } else { "soundboard" };
        let enabled = if meme {
            self.preferences.memeboard_enabled
        } else {
            self.preferences.soundboard_enabled
        };
        let favorites = if meme {
            &self.preferences.meme_favorites
        } else {
            &self.preferences.sound_favorites
        };
        let id = entry.id.clone();
        let play = if enabled {
            if meme {
                UiAction::Meme(id.clone())
            } else {
                UiAction::Sound(id.clone())
            }
        } else {
            UiAction::Noop
        };
        let mut visual = div()
            .relative()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .when(!meme, |d| d.size(px(38.)).text_size(px(20.)))
            .when(meme, |d| {
                d.when(horizontal, |d| d.size(px(64.)))
                    .when(!horizontal, |d| {
                        d.w_full().h(px((card_width - 12.).max(40.)))
                    })
                    .rounded(px(8.))
                    .overflow_hidden()
                    .text_size(px(28.))
            });
        if let Some(url) = entry.preview.as_ref() {
            visual = visual.child(self.watch_image(url, 256));
            if let Some(image) = self.images.get(url) {
                visual = visual.child(img(image.clone()).size_full().object_fit(ObjectFit::Cover));
            } else {
                visual = visual.child(entry.emoji.clone());
            }
        } else {
            visual = visual.child(entry.emoji.clone());
        }
        let description = div()
            .min_w_0()
            .when(horizontal, |d| d.flex_1())
            .child(
                div()
                    .font_family("Sion Heading")
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12.))
                    .line_height(relative(1.3))
                    .line_clamp(2)
                    .child(if meme {
                        format!("🎬 {}", entry.label)
                    } else {
                        entry.label.clone()
                    }),
            )
            .child(
                div()
                    .text_size(px(10.))
                    .line_height(relative(1.3))
                    .text_color(p.outline)
                    .text_ellipsis()
                    .child(entry.category.replace('/', " · ").to_uppercase()),
            );
        let mut bg = p.card.to_rgb();
        let foreground = p.text.to_rgb();
        bg.r = bg.r * 0.98 + foreground.r * 0.02;
        bg.g = bg.g * 0.98 + foreground.g * 0.02;
        bg.b = bg.b * 0.98 + foreground.b * 0.02;
        let mut card = div()
            .id(SharedString::from(format!("board-{panel}-{id}")))
            .group("board-card")
            .relative()
            .w(px(card_width))
            .flex_shrink_0()
            .min_w_0()
            .p(px(if horizontal {
                8.
            } else if meme {
                6.
            } else {
                12.
            }))
            .rounded(px(if meme { 12. } else { 14. }))
            .bg(bg)
            .when(!enabled, |d| d.opacity(0.4))
            .cursor_pointer()
            .hover(|d| d.bg(p.high))
            .flex()
            .gap(px(if meme { 6. } else { 8. }))
            .when(horizontal, |d| d.h(px(82.)).items_center())
            .when(!horizontal, |d| {
                d.flex_col()
                    .max_h(px(if meme { card_width + 52. } else { 120. }))
            })
            .on_click(cx.listener(move |this, _, window, cx| this.act(play.clone(), window, cx)))
            .child(visual)
            .child(description);
        if entry.editable {
            card = card.child(
                div()
                    .id(SharedString::from(format!("board-actions-{id}")))
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .flex()
                    .gap(px(4.))
                    .invisible()
                    .group_hover("board-card", |d| d.visible())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        self.icon_control(
                            SharedString::from(format!("edit-{id}")),
                            IconName::Pencil,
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
                        .p_0()
                        .size(px(24.))
                        .rounded_full()
                        .bg(p.secondary_container)
                        .child(Empty),
                    )
                    .child(
                        self.icon_control(
                            SharedString::from(format!("delete-{id}")),
                            IconName::Trash,
                            UiAction::Form(FormKind::DeleteBoardEntry, id.clone()),
                            cx,
                        )
                        .p_0()
                        .size(px(24.))
                        .rounded_full()
                        .bg(p.error.opacity(0.25))
                        .text_color(p.error),
                    ),
            );
        }
        let mut items = vec![(
            if favorites.contains(&id) {
                t("gpui.ui.remove_from_favorites")
            } else {
                t("gpui.ui.add_to_favorites")
            }
            .to_owned(),
            UiAction::BoardFavorite(meme, id.clone()),
        )];
        if entry.editable {
            items.push((
                t("memeboard.edit").into(),
                UiAction::Form(
                    if meme {
                        FormKind::EditMeme
                    } else {
                        FormKind::EditSound
                    },
                    id.clone(),
                ),
            ));
        }
        let view = cx.entity().downgrade();
        card.child(self.record_bounds(&format!("board-card-{id}")))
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

    fn render_board_volume(
        &self,
        meme: bool,
        horizontal: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let enabled = if meme {
            self.preferences.memeboard_enabled
        } else {
            self.preferences.soundboard_enabled
        };
        let volume = if meme {
            self.preferences.meme_volume
        } else {
            self.preferences.sound_volume
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .child(
                self.icon_control(
                    if meme { "meme-enable" } else { "sound-enable" },
                    if meme {
                        IconName::Memeboard
                    } else {
                        IconName::Soundboard
                    },
                    UiAction::BoardEnabled(meme),
                    cx,
                )
                .p(px(4.))
                .text_color(if enabled { p.text } else { p.error }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(!enabled, |d| d.opacity(0.4))
                    .child(Slider::new(&self.board_sliders[usize::from(meme)]).disabled(!enabled)),
            )
            .child(
                div()
                    .w(px(30.))
                    .text_right()
                    .text_size(px(if horizontal { 10. } else { 11. }))
                    .text_color(p.muted)
                    .when(!enabled, |d| d.opacity(0.4))
                    .child(format!("{}%", (volume * 100.).round())),
            )
            .into_any_element()
    }

    fn board_tabs(&self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut tabs = div()
            .flex()
            .gap(px(18.))
            .flex_shrink_0()
            .when(!compact, |d| {
                d.px(px(16.)).border_b_1().border_color(p.border)
            });
        for (voices, label) in [
            (false, t("soundboard.tabSounds")),
            (true, t("layout.presetVoice")),
        ] {
            tabs = tabs.child(
                self.control(
                    if voices {
                        "board-voices-tab"
                    } else {
                        "board-sounds-tab"
                    },
                    UiAction::BoardTab(voices),
                    cx,
                )
                .rounded_none()
                .px_0()
                .py(px(8.))
                .text_size(px(if compact { 11. } else { 13. }))
                .font_weight(FontWeight::SEMIBOLD)
                .border_b_2()
                .border_color(if self.board_voice_tab == voices {
                    p.accent
                } else {
                    Hsla::transparent_black()
                })
                .when(self.board_voice_tab == voices, |d| d.text_color(p.text))
                .child(label),
            );
        }
        tabs.into_any_element()
    }

    fn render_voice_library(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let voices: Vec<_> = self
            .sounds
            .iter()
            .filter(|s| s.kind == "voice")
            .cloned()
            .collect();
        let mut body = div()
            .id("voice-library")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(16.));
        body = body.child(
            div()
                .text_size(px(12.))
                .line_height(relative(1.5))
                .text_color(p.muted)
                .mb(px(12.))
                .child(t("gpui.ui.choose_a_voice_to_speak_your_text")),
        );
        if voices.is_empty() {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .mb(px(12.))
                    .child(t("gpui.ui.no_saved_voices_yet")),
            );
        }
        let mut grid = div().flex().flex_wrap().gap(px(10.));
        for voice in voices {
            let portrait = self.avatar_tile(
                voice.avatar_url.as_deref(),
                voice.emoji.as_deref().unwrap_or("🗣️"),
                44.,
                true,
            );
            grid = grid.child(
                self.control(
                    SharedString::from(format!("voice-{}", voice.event_id)),
                    UiAction::Form(FormKind::GenerateVoice, voice.event_id.clone()),
                    cx,
                )
                .w(px(150.))
                .p(px(12.))
                .rounded(px(14.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .flex_col()
                .items_start()
                .gap(px(8.))
                .child(portrait)
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(voice.label),
                ),
            );
        }
        body.child(grid)
            .child(
                self.control(
                    "new-voice",
                    UiAction::Form(FormKind::GenerateVoice, String::new()),
                    cx,
                )
                .mt(px(12.))
                .px(px(14.))
                .py(px(8.))
                .border_1()
                .border_color(p.border)
                .text_size(px(12.))
                .child(t("gpui.ui.new_voice")),
            )
            .into_any_element()
    }
}
