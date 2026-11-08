use super::*;
use gpui_component::h_virtual_list;
use std::hash::{Hash, Hasher};

#[derive(Clone)]
pub(super) enum MemberRow {
    Header(usize, usize),
    Person(usize, usize, String),
}

#[derive(Clone, Copy)]
enum MemberPresentation {
    Vertical,
    Column,
    Strip,
}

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
        let (key, title_key) = match panel {
            "members" => ("members", "members.title"),
            "pins" => ("pins", "chat.pinnedList"),
            "soundboard" => ("soundboard", "soundboard.title"),
            "memeboard" => ("memeboard", "memeboard.title"),
            _ => ("transcription", "transcript.title"),
        };
        let title = t(title_key);
        let count = match key {
            "soundboard" => self.sounds.iter().filter(|s| s.kind != "voice").count(),
            "memeboard" => self.memes.len(),
            "members" => {
                let scope = self
                    .preferences
                    .active_space
                    .as_ref()
                    .filter(|id| id.as_str() != "@dm")
                    .or(self.preferences.active_room.as_ref());
                scope
                    .and_then(|id| self.details.get(id))
                    .or_else(|| {
                        if self.preview_mode {
                            self.preferences
                                .active_room
                                .as_ref()
                                .and_then(|id| self.details.get(id))
                        } else {
                            None
                        }
                    })
                    .map(|d| d.membres.len())
                    .unwrap_or_default()
            }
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
        let zone = self
            .preferences
            .panel_positions
            .get(key)
            .map(String::as_str)
            .unwrap_or("right");
        let zone_height = self.preferences.layout.size(zone).min(
            f32::from(window.viewport_size().height)
                * if self.has_zone("top") && self.has_zone("bottom") {
                    0.35
                } else {
                    0.45
                },
        );
        let compact_members = key == "members" && horizontal && zone_height <= 160.;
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
                            title: title.to_owned(),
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
                                t_args("soundboard.soundCount", &[("count", count.to_string())])
                            }
                            "memeboard" => {
                                t_args("memeboard.count", &[("count", count.to_string())])
                            }
                            "members" => t_args("members.count", &[("count", count.to_string())]),
                            _ => t_args("chat.pinnedMessageCount", &[("count", count.to_string())]),
                        }),
                )
            })
            .when(key == "members" && horizontal, |d| {
                d.child(
                    div()
                        .flex_1()
                        .min_w(px(100.))
                        .max_w(px(240.))
                        .child(self.render_member_search(true)),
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
            "members" => self.render_members(compact_members, cx),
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
                        .child(t_args(
                            "boards.voiceContext",
                            &[("space", space.name.clone())],
                        )),
                );
            }
        }
        card.child(body).into_any_element()
    }

    fn render_members(&mut self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let active = self.preferences.active_room.clone().unwrap_or_default();
        let scope = self
            .preferences
            .active_space
            .as_ref()
            .filter(|id| id.as_str() != "@dm")
            .cloned()
            .unwrap_or_else(|| active.clone());
        let scope = if self.preview_mode && !self.details.contains_key(&scope) {
            active
        } else {
            scope
        };
        let Some(details) = self.details.get(&scope).cloned() else {
            if !self.preview_mode && self.member_request.as_ref() != Some(&scope) {
                self.member_request = Some(scope.clone());
                self.backend.dispatch(Action::MemberDetails(scope));
            }
            return div()
                .p_3()
                .child(self.caption(t("gpui.ui.loading_members")))
                .into_any_element();
        };
        let query = self.member_search.read(cx).value().trim().to_lowercase();
        let space = self
            .preferences
            .active_space
            .as_ref()
            .and_then(|id| self.rooms.iter().find(|r| &r.id == id));
        let mut vocal: HashMap<String, (usize, Vec<String>)> = HashMap::new();
        for room in self
            .rooms
            .iter()
            .filter(|r| r.has_voice && space.is_none_or(|s| s.space_children.contains(&r.id)))
        {
            for person in self.voice_people(room) {
                let group = if person.deafened { 2 } else { 0 };
                let entry = vocal.entry(person.id).or_insert((group, Vec::new()));
                if group == 0 {
                    entry.0 = 0;
                }
                entry.1.push(room.name.clone());
            }
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (Arc::as_ptr(&details) as usize).hash(&mut hasher);
        scope.hash(&mut hasher);
        query.hash(&mut hasher);
        let mut voices: Vec<_> = vocal.iter().collect();
        voices.sort_by_key(|(id, _)| *id);
        for (id, value) in voices {
            id.hash(&mut hasher);
            value.hash(&mut hasher);
        }
        let fingerprint = hasher.finish();
        if self.members_fingerprint != fingerprint {
            // The geometry trace must not keep rows from a previous filter.
            self.module_bounds
                .borrow_mut()
                .retain(|key, _| !key.starts_with("member-"));
            let mut groups: [Vec<MemberRow>; 4] = std::array::from_fn(|_| Vec::new());
            for (index, member) in details.membres.iter().enumerate() {
                if !query.is_empty()
                    && !member.display_name.to_lowercase().contains(&query)
                    && !member.user_id.to_lowercase().contains(&query)
                {
                    continue;
                }
                let group = vocal.get(&member.user_id).map(|v| v.0).unwrap_or_else(|| {
                    if matches!(member.presence.as_deref(), Some("online" | "unavailable")) {
                        1
                    } else {
                        3
                    }
                });
                let rooms = vocal
                    .get(&member.user_id)
                    .map(|v| v.1.join(", "))
                    .unwrap_or_default();
                groups[group].push(MemberRow::Person(index, group, rooms));
            }
            self.members_rows.clear();
            for (group, entries) in groups.into_iter().enumerate() {
                self.members_rows
                    .push(MemberRow::Header(group, entries.len()));
                self.members_rows.extend(entries);
            }
            self.members_fingerprint = fingerprint;
            self.members_list.reset(self.members_rows.len());
        }
        let p = self.palette;
        let horizontal = crate::layout::horizontal(
            self.preferences
                .panel_positions
                .get("members")
                .map(String::as_str)
                .unwrap_or("right"),
        );
        let list = if horizontal {
            let mut columns = div()
                .id("members-columns")
                .flex()
                .gap(px(10.))
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .overflow_x_scroll();
            for group in 0..4 {
                let rows: Vec<_> = self
                    .members_rows
                    .iter()
                    .filter_map(|row| match row {
                        MemberRow::Person(index, g, rooms) if *g == group => {
                            Some((*index, rooms.clone()))
                        }
                        _ => None,
                    })
                    .collect();
                let count = rows.len();
                let data = details.clone();
                let entity = cx.entity();
                let id = SharedString::from(format!(
                    "member-column-{scope}-{group}-{fingerprint}-{compact}"
                ));
                let list = if compact {
                    h_virtual_list(
                        cx.entity(),
                        id,
                        Rc::new(vec![size(px(128.), px(34.)); count]),
                        move |this, range, _, cx| {
                            range
                                .map(|row| {
                                    let (index, rooms) = &rows[row];
                                    div().w(px(128.)).h(px(34.)).pr(px(4.)).child(
                                        this.render_member(
                                            &data.membres[*index],
                                            data.moi,
                                            group,
                                            rooms.clone(),
                                            MemberPresentation::Strip,
                                            cx,
                                        ),
                                    )
                                })
                                .collect::<Vec<_>>()
                        },
                    )
                    .w_full()
                    .h(px(34.))
                    .into_any_element()
                } else {
                    uniform_list(id, count, move |range, _, cx| {
                        entity.update(cx, |this, cx| {
                            range
                                .map(|row| {
                                    let (index, rooms) = &rows[row];
                                    this.render_member(
                                        &data.membres[*index],
                                        data.moi,
                                        group,
                                        rooms.clone(),
                                        MemberPresentation::Column,
                                        cx,
                                    )
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .into_any_element()
                };
                columns = columns.child(
                    div()
                        .min_w(px(if compact {
                            if count == 0 { 82. } else { 170. }
                        } else {
                            210.
                        }))
                        .flex_1()
                        .when(compact, |mut d| {
                            d.style().flex_grow = Some(count.clamp(1, 4) as f32);
                            d
                        })
                        .h_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .when(group > 0, |d| {
                            d.border_l_1().border_color(p.border).pl(px(if compact {
                                8.
                            } else {
                                10.
                            }))
                        })
                        .child(
                            div()
                                .flex_shrink_0()
                                .py(px(if compact { 2. } else { 6. }))
                                .px(px(4.))
                                .text_size(px(if compact { 9. } else { 10. }))
                                .whitespace_nowrap()
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.outline)
                                .child(format!(
                                    "{} — {count}",
                                    t([
                                        "members.groups.voice",
                                        "members.groups.online",
                                        "members.groups.afk",
                                        "members.groups.offline"
                                    ][group])
                                    .to_uppercase()
                                )),
                        )
                        .child(list),
                );
            }
            columns.into_any_element()
        } else {
            let entity = cx.entity();
            let list = list(self.members_list.clone(), move |index, _, cx| {
                entity.update(cx, |this, cx| match this.members_rows[index].clone() {
                    MemberRow::Header(group, count) => div()
                        .h(px(28.))
                        .flex_shrink_0()
                        .px(px(10.))
                        .pt(px(8.))
                        .text_size(px(10.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.outline)
                        .child(format!(
                            "{} — {count}",
                            t([
                                "members.groups.voice",
                                "members.groups.online",
                                "members.groups.afk",
                                "members.groups.offline"
                            ][group])
                            .to_uppercase()
                        ))
                        .into_any_element(),
                    MemberRow::Person(index, group, rooms) => this.render_member(
                        &details.membres[index],
                        details.moi,
                        group,
                        rooms,
                        MemberPresentation::Vertical,
                        cx,
                    ),
                })
            })
            .flex_1()
            .min_h_0()
            .w_full();
            list.into_any_element()
        };
        div()
            .id("members-body")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .when(!horizontal, |d| {
                d.child(
                    div()
                        .px(px(12.))
                        .py(px(6.))
                        .child(self.render_member_search(false)),
                )
            })
            .child(
                div()
                    .px(px(if horizontal { 10. } else { 6. }))
                    .pb(px(if compact { 4. } else { 12. }))
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(list),
            )
            .into_any_element()
    }

    fn render_member_search(&self, compact: bool) -> AnyElement {
        let p = self.palette;
        div()
            .relative()
            .h(px(if compact { 24. } else { 36. }))
            .flex()
            .items_center()
            .gap(px(if compact { 5. } else { 8. }))
            .px(px(if compact { 8. } else { 12. }))
            .rounded(px(12.))
            .bg(p.high)
            .border_1()
            .border_color(p.border)
            .child(Icon::new(IconName::Search).size(px(if compact { 12. } else { 15. })))
            .child(
                Input::new(&self.member_search)
                    .appearance(false)
                    .bordered(false)
                    .text_size(px(if compact { 11. } else { 12. })),
            )
            .child(self.record_bounds("members-search"))
            .into_any_element()
    }

    fn render_member(
        &mut self,
        member: &sion_matrix::MembreSalon,
        moi: i64,
        group: usize,
        rooms: String,
        presentation: MemberPresentation,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let compact = matches!(presentation, MemberPresentation::Strip);
        let avatar_size = if compact { 24. } else { 36. };
        let row_height = match presentation {
            MemberPresentation::Vertical => 54.,
            MemberPresentation::Column => 48.,
            MemberPresentation::Strip => 34.,
        };
        let mut avatar = div()
            .size(px(avatar_size))
            .relative()
            .flex_shrink_0()
            .child(self.avatar_tile(
                member.avatar_url.as_deref(),
                &member.display_name,
                avatar_size,
                true,
            ));
        if group != 3 || member.presence.as_deref() == Some("offline") {
            avatar = avatar.child(
                div()
                    .absolute()
                    .right_0()
                    .bottom_0()
                    .size(px(if compact { 8. } else { 10. }))
                    .rounded_full()
                    .border_2()
                    .border_color(p.card)
                    .bg(if group != 3 { p.green } else { p.outline }),
            );
        }
        let mut identity = div().flex_1().min_w_0().flex().flex_col().child(
            div()
                .text_size(px(if compact { 12. } else { 14. }))
                .line_height(relative(1.25))
                .text_ellipsis()
                .font_weight(if member.power_level >= 50 {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if member.power_level >= 100 {
                    p.accent
                } else if member.power_level >= 50 {
                    p.on_accent_container
                } else {
                    p.text
                })
                .child(member.display_name.clone()),
        );
        if !rooms.is_empty() {
            identity = identity.child(
                div()
                    .text_size(px(if compact { 9. } else { 11. }))
                    .line_height(relative(1.25))
                    .text_color(p.muted)
                    .text_ellipsis()
                    .child(rooms),
            );
        } else if group == 3 && member.presence.is_none() {
            identity = identity.child(
                div()
                    .text_size(px(if compact { 9. } else { 10. }))
                    .line_height(relative(1.25))
                    .text_color(p.muted)
                    .child(t("members.presenceUnknown")),
            );
        }
        let mut row = div()
            .id(SharedString::from(format!("member-{}", member.user_id)))
            .relative()
            .h(px(row_height))
            .flex_shrink_0()
            .px(px(if compact { 4. } else { 8. }))
            .py(px(if compact { 2. } else { 5. }))
            .rounded(px(if compact { 8. } else { 12. }))
            .flex()
            .items_center()
            .gap(px(if compact { 6. } else { 10. }))
            .hover(|d| d.bg(p.card))
            .child(self.record_bounds(&format!("member-{}", member.user_id)))
            .child(avatar)
            .child(identity);
        if group == 2 {
            row = row.child(Icon::new(IconName::HeadphoneOff).size(px(15.)));
        }
        if group == 0 {
            let speaking = self.voice_speaking(&member.user_id);
            let mut wave = div()
                .relative()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .gap(px(2.))
                .w(px(16.))
                .h(px(16.))
                .text_color(p.green);
            for (i, height) in [6., 12., 15., 9.].into_iter().enumerate() {
                let bar = div()
                    .w(px(2.))
                    .h(px(height))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(p.green);
                wave = if speaking {
                    wave.child(bar.with_animation(
                        SharedString::from(format!("voice-wave-{}-{i}", member.user_id)),
                        Animation::new(Duration::from_millis(850)).repeat(),
                        move |bar, delta| {
                            let phase = (delta + i as f32 * 200. / 850.) % 1.;
                            let progress = if phase < 0.5 {
                                ease_in_out(phase * 2.)
                            } else {
                                1. - ease_in_out((phase - 0.5) * 2.)
                            };
                            bar.h(px(height * (0.4 + 0.6 * progress)))
                        },
                    ))
                } else {
                    wave.child(bar)
                };
            }
            if self.preview_mode {
                wave = wave.child(self.record_bounds(&format!("voice-wave-{}", member.user_id)));
            }
            row = row.child(wave);
        }
        let _ = moi;
        let (user, name, avatar) = (
            member.user_id.clone(),
            member.display_name.clone(),
            member.avatar_url.clone(),
        );
        let room = self.preferences.active_room.clone().unwrap_or_default();
        row.capture_any_mouse_down(
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                if event.button == MouseButton::Right {
                    this.open_member_menu(
                        user.clone(),
                        name.clone(),
                        avatar.clone(),
                        room.clone(),
                        event.position,
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }
            }),
        )
        .into_any_element()
    }

    fn voice_speaking(&self, identity: &str) -> bool {
        #[cfg(feature = "native-voice")]
        {
            if identity == self.user_id() {
                self.voice.local_speaking && !self.voice.muted && !self.voice.deafened
            } else {
                self.voice
                    .speakers
                    .iter()
                    .any(|id| id == identity || id.starts_with(&format!("{identity}:")))
            }
        }
        #[cfg(not(feature = "native-voice"))]
        {
            let _ = identity;
            false
        }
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
            body = body.child(self.caption(t("gpui.ui.no_pinned_messages")));
        }
        for message in messages {
            let mut items = vec![];
            if message.loaded {
                items.push((
                    t("gpui.ui.view_message").into(),
                    UiAction::Jump(message.event_id.clone()),
                ));
            }
            if let Some(url) = message.source_url {
                items.push((
                    t("gpui.ui.open_media").into(),
                    UiAction::Preview(url, t("gpui.ui.pinned_media").into()),
                ));
            }
            if self.can_manage() {
                items.push((
                    t("chat.unpinMessage").into(),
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
            tools = tools.child(self.button("transcription-arm", if self.voice.transcription_armed { t("gpui.ui.stop_participating") } else { t("transcript.join") }, UiAction::Transcribe, cx).primary().disabled(self.voice.room.is_none()))
                .child(self.caption(if self.voice.transcribing { t("gpui.ui.transcribing_your_microphone") } else if self.voice.transcription_armed { t("gpui.ui.waiting_for_a_second_participant") } else { t("gpui.ui.transcription_starts_when_at_least_two_people_participate_each_person") }));
        }
        if self.preferences.transcription_model.is_none() {
            tools = tools.child(self.button(
                "transcription-model",
                t("gpui.ui.choose_the_local_model"),
                UiAction::PickTranscriptionModel,
                cx,
            ));
        }
        let mut meetings = div().flex().flex_wrap().gap_2();
        for (session, ts) in self.transcript_meetings() {
            let label = if session.is_empty() {
                t("gpui.ui.previous_transcripts").into()
            } else {
                chrono::DateTime::from_timestamp_millis(ts)
                    .map(|date| {
                        date.with_timezone(&chrono::Local)
                            .format(t("gpui.dateTimeFormat"))
                            .to_string()
                    })
                    .unwrap_or_else(|| t("gpui.ui.meeting").into())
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
            body = body.child(self.caption(t("gpui.ui.no_transcripts_published_in_this_channel")));
        }
        tools = tools.child(
            self.button(
                "summarize-transcript",
                t("gpui.ui.generate_a_local_summary"),
                UiAction::Summarize,
                cx,
            )
            .disabled(messages.is_empty()),
        );
        tools = tools.child(
            self.button(
                "copy-transcription",
                t("gpui.ui.copy_transcript"),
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
