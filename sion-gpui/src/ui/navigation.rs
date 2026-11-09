use super::*;

pub(super) struct VoicePerson {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) avatar: Option<String>,
    pub(super) speaking: bool,
    pub(super) muted: bool,
    pub(super) deafened: bool,
}

impl SionApp {
    pub(super) fn server_admin(&self) -> bool {
        self.server_navigation
            .as_ref()
            .is_some_and(|n| n.administrateur)
    }
    pub(super) fn admin_room(&self) -> Option<&str> {
        self.server_navigation
            .as_ref()
            .filter(|n| n.administrateur)
            .and_then(|n| n.salon.as_deref())
    }
    pub(super) fn admin_control(
        &self,
        id: &'static str,
        size: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selected = self
            .overlay
            .as_ref()
            .is_some_and(|o| matches!(o.kind, OverlayKind::Page(Page::Admin)));
        self.icon_control(id, IconName::Server, UiAction::ToggleAdmin, cx)
            .relative()
            .size(px(size))
            .rounded(px(12.))
            .when(selected, |d| {
                d.bg(self.palette.secondary_container)
                    .text_color(self.palette.text)
            })
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("admin.title")).build(window, cx)
            })
            .child(self.record_bounds(id))
    }
    pub(super) fn sidebar_rooms(&self) -> Vec<Salon> {
        let dm = self.preferences.active_space.as_deref() == Some("@dm");
        let space = self
            .rooms
            .iter()
            .find(|r| Some(&r.id) == self.preferences.active_space.as_ref());
        let mut rooms: Vec<_> = self
            .rooms
            .iter()
            .filter(|r| {
                (self.admin_room() == Some(r.id.as_str()) && !dm && r.membership == "join")
                    || (!r.is_space
                        && !r.is_soundboard
                        && if dm {
                            r.is_dm
                        } else {
                            !r.is_dm && space.is_none_or(|s| s.space_children.contains(&r.id))
                        })
            })
            .cloned()
            .collect();
        rooms.sort_by(|a, b| {
            match self.preferences.channel_sort.as_str() {
                "name" => a.name.cmp(&b.name),
                "activity" => b.last_activity.cmp(&a.last_activity),
                _ => a.created_at.cmp(&b.created_at),
            }
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
        });
        rooms
    }

    pub(super) fn voice_avatar(&mut self, person: &VoicePerson, size: f32) -> AnyElement {
        let p = self.palette;
        let avatar = self.avatar_tile(person.avatar.as_deref(), &person.name, size, true);
        let mut tile = div().relative().size(px(size)).flex_shrink_0().child(
            div()
                .size_full()
                .opacity(if person.deafened { 0.55 } else { 1. })
                .child(avatar),
        );
        if person.speaking && !person.muted && !person.deafened {
            tile = tile.child(
                div()
                    .absolute()
                    .left(px(-2.))
                    .top(px(-2.))
                    .size(px(size + 4.))
                    .rounded_full()
                    .border_2()
                    .border_color(p.green),
            );
        }
        if person.deafened || person.muted {
            tile = tile.child(
                div()
                    .absolute()
                    .right(px(-3.))
                    .bottom(px(-3.))
                    .size(px(12.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.surface)
                    .bg(p.high)
                    .text_color(p.error)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(if person.deafened {
                            IconName::HeadphoneOff
                        } else {
                            IconName::MicOff
                        })
                        .size(px(9.)),
                    ),
            );
        }
        tile.into_any_element()
    }
    pub(super) fn voice_people(&self, room: &Salon) -> Vec<VoicePerson> {
        // Matrix call.member describes every room, including calls we have
        // not joined. A shared SFU's remote participant list cannot do that.
        let mut people: Vec<_> = room
            .voice_users
            .iter()
            .map(|person| VoicePerson {
                id: person.id.clone(),
                name: person.name.clone(),
                avatar: person.avatar_url.clone(),
                speaking: person.speaking,
                muted: person.muted,
                deafened: person.deafened,
            })
            .collect();
        #[cfg(feature = "native-voice")]
        if self.voice.room.as_ref() == Some(&room.id) {
            for person in &mut people {
                person.speaking = self.voice.speakers.iter().any(|identity| {
                    identity == &person.id || identity.starts_with(&format!("{}:", person.id))
                });
                if person.id == self.user_id() {
                    person.speaking =
                        self.voice.local_speaking && !self.voice.muted && !self.voice.deafened;
                    person.muted = self.voice.muted;
                    person.deafened = self.voice.deafened;
                }
            }
            if !people.iter().any(|p| p.id == self.user_id()) {
                people.push(VoicePerson {
                    id: self.user_id().into(),
                    name: self
                        .profile_name
                        .clone()
                        .unwrap_or_else(|| self.user_id().into()),
                    avatar: self.profile_avatar.clone(),
                    speaking: self.voice.local_speaking
                        && !self.voice.muted
                        && !self.voice.deafened,
                    muted: self.voice.muted,
                    deafened: self.voice.deafened,
                });
            }
        }
        people
    }

    fn voice_roster(
        &mut self,
        room: &Salon,
        people: &[VoicePerson],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut roster = div()
            .relative()
            .ml(px(36.))
            .pl(px(12.))
            .mt(px(2.))
            .mb(px(4.))
            .border_l_2()
            .border_color(p.border)
            .flex()
            .flex_col()
            .child(self.record_bounds(&format!("voice-roster-{}", room.id)));
        for person in people {
            let mut tile = div()
                .size(px(24.))
                .relative()
                .flex_shrink_0()
                .rounded_full()
                .child(self.avatar_tile(person.avatar.as_deref(), &person.name, 24., true))
                .when(person.speaking && !person.muted && !person.deafened, |d| {
                    d.child(
                        div()
                            .absolute()
                            .left(px(-2.))
                            .top(px(-2.))
                            .size(px(28.))
                            .rounded_full()
                            .border_2()
                            .border_color(p.green),
                    )
                });
            if person.deafened {
                tile = tile.opacity(0.55);
            }
            let mut row = self
                .control(
                    SharedString::from(format!("voice-person-{}-{}", room.id, person.id)),
                    if person.id == self.user_id() {
                        UiAction::Page(Page::Profile)
                    } else {
                        UiAction::Mutate(Mutation::DirectMessage, person.id.clone(), Value::Null)
                    },
                    cx,
                )
                .justify_start()
                .gap(px(8.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(8.))
                .text_size(px(11.))
                .child(tile)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .opacity(if person.deafened { 0.55 } else { 0.8 })
                        .child(person.name.clone()),
                );
            if person.muted && !person.deafened {
                row = row.child(
                    Icon::new(IconName::MicOff)
                        .size(px(12.))
                        .text_color(p.error),
                );
            }
            if person.deafened {
                row = row
                    .child(
                        div()
                            .px(px(4.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(p.error.opacity(0.12))
                            .text_color(p.error)
                            .text_size(px(9.))
                            .child("AFK"),
                    )
                    .child(
                        Icon::new(IconName::HeadphoneOff)
                            .size(px(12.))
                            .text_color(p.error),
                    );
            }
            let (user, name, avatar, room_id) = (
                person.id.clone(),
                person.name.clone(),
                person.avatar.clone(),
                room.id.clone(),
            );
            row = row.capture_any_mouse_down(cx.listener(
                move |this, event: &MouseDownEvent, window, cx| {
                    if event.button == MouseButton::Right {
                        this.open_member_menu(
                            user.clone(),
                            name.clone(),
                            avatar.clone(),
                            room_id.clone(),
                            event.position,
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }
                },
            ));
            roster = roster.child(row);
        }
        roster.into_any_element()
    }

    pub(super) fn render_login(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut form = div()
            .w(px(430.))
            .p_8()
            .rounded(px(24.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .flex()
            .flex_col()
            .gap_5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(px(54.))
                            .rounded(px(18.))
                            .bg(p.high)
                            .text_color(p.text)
                            .text_3xl()
                            .flex()
                            .items_center()
                            .justify_center()
                            .font_weight(FontWeight::BOLD)
                            .child("S"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(self.heading("Sion"))
                            .child(self.caption(t("gpui.ui.your_spaces_your_conversations"))),
                    ),
            )
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if self.register {
                        t("gpui.ui.create_an_account")
                    } else {
                        t("gpui.ui.welcome_back")
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.caption(t("gpui.ui.matrix_server")))
                    .child(Input::new(&self.server)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.caption(t("gpui.ui.username")))
                    .child(Input::new(&self.username)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.caption(t("gpui.ui.password")))
                    .child(Input::new(&self.password).mask_toggle()),
            );
        if self.register {
            form = form.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.caption(t("gpui.ui.registration_token_if_required_by_the_server")))
                    .child(Input::new(&self.registration_token)),
            );
        }
        let busy = self.login_busy || self.restoring;
        form = form
            .child(
                self.button(
                    "login",
                    if busy {
                        t("gpui.ui.signing_in")
                    } else if self.register {
                        t("gpui.ui.create_my_account")
                    } else {
                        t("auth.login")
                    },
                    UiAction::Login,
                    cx,
                )
                .primary()
                .disabled(busy)
                .w_full(),
            )
            .child(
                self.button(
                    "registration",
                    if self.register {
                        t("gpui.ui.i_already_have_an_account")
                    } else {
                        t("gpui.ui.create_an_account")
                    },
                    UiAction::Register,
                    cx,
                )
                .ghost()
                .disabled(busy)
                .w_full(),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_6()
            .child(form)
            .child(self.caption(t(
                "gpui.ui.your_messages_remain_end_to_end_encrypted_in_encrypted_channels",
            )))
            .into_any_element()
    }

    pub(super) fn render_sidebar(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let dm = self.preferences.active_space.as_deref() == Some("@dm");
        let space = self
            .preferences
            .active_space
            .as_ref()
            .and_then(|id| self.rooms.iter().find(|r| &r.id == id))
            .cloned();
        let title = if dm {
            t("channels.directMessages").into()
        } else {
            space.as_ref().map(|r| r.name.clone()).unwrap_or_else(|| {
                self.preferences
                    .server
                    .trim_start_matches("https://")
                    .trim_end_matches('/')
                    .into()
            })
        };
        let subtitle = if dm {
            self.last_space
                .as_ref()
                .and_then(|id| self.rooms.iter().find(|r| &r.id == id))
                .map(|r| r.name.clone())
                .unwrap_or_else(|| "Sion".into())
        } else if space.is_some() {
            t("spaces.manage").into()
        } else {
            t("server.online").into()
        };
        let logo = space
            .as_ref()
            .and_then(|s| s.icon.as_deref())
            .map(|url| self.avatar_tile(Some(url), &title, 40., false));
        let branding = self
            .control(
                "channels-header",
                UiAction::Page(if space.is_some() {
                    Page::Space
                } else {
                    Page::Discover
                }),
                cx,
            )
            .flex_1()
            .min_w_0()
            .p_0()
            .justify_start()
            .gap(px(12.))
            .rounded_none()
            .child(
                div()
                    .size(px(40.))
                    .flex_shrink_0()
                    .rounded(px(14.))
                    .bg(p.secondary_container)
                    .text_color(p.on_accent_container)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(logo.unwrap_or_else(|| {
                        div()
                            .child(
                                space
                                    .as_ref()
                                    .map(|s| {
                                        s.name.chars().take(2).collect::<String>().to_uppercase()
                                    })
                                    .unwrap_or("S".into()),
                            )
                            .into_any_element()
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_family("Sion Heading")
                            .text_size(px(14.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.text)
                            .text_ellipsis()
                            .text_ellipsis()
                            .child(title),
                    )
                    .child(
                        div()
                            .mt(px(3.))
                            .text_size(px(11.))
                            .text_color(p.green)
                            .text_ellipsis()
                            .child(subtitle),
                    ),
            );
        let header = div()
            .relative()
            .h(px(82.))
            .flex_shrink_0()
            .px(px(16.))
            .py(px(12.))
            .flex()
            .items_center()
            .gap(px(4.))
            .border_b_1()
            .border_color(p.border)
            .child(branding)
            .when(self.server_admin(), |d| {
                d.child(self.admin_control("header-admin", 32., cx))
            })
            .child(self.record_bounds("channels-header"));
        let mut list = div()
            .id("channel-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(12.))
            .py(px(4.))
            .flex()
            .flex_col();
        let sort = self.action_menu(
            "sort-channels",
            vec![
                (
                    t("gpui.ui.creation_date").into(),
                    UiAction::LayoutOption("channel-sort", "created".into()),
                ),
                (
                    t("channels.editName").into(),
                    UiAction::LayoutOption("channel-sort", "name".into()),
                ),
                (
                    t("gpui.ui.recent_activity").into(),
                    UiAction::LayoutOption("channel-sort", "activity".into()),
                ),
            ],
            cx,
        );
        list = list.child(
            div()
                .px(px(12.))
                .py(px(8.))
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .flex_1()
                        .font_family("Sion Heading")
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.muted)
                        .child(if dm {
                            t("channels.tabDM")
                        } else {
                            t("layout.channels")
                        }),
                )
                .child(sort),
        );
        if !dm && space.is_some() {
            list = list.child(
                self.control("browse-channels", UiAction::Page(Page::Space), cx)
                    .w_full()
                    .mt(px(4.))
                    .mb(px(8.))
                    .p(px(9.))
                    .gap_2()
                    .rounded(px(12.))
                    .border_1()
                    .border_dashed()
                    .border_color(p.border)
                    .text_size(px(12.))
                    .child(Icon::new(IconName::Plus).size(px(14.)))
                    .child(t("spaces.browseRooms")),
            );
        }
        let rooms = self.sidebar_rooms();
        for room in rooms {
            let people = self.voice_people(&room);
            let connected = {
                #[cfg(feature = "native-voice")]
                {
                    self.voice.room.as_ref() == Some(&room.id)
                }
                #[cfg(not(feature = "native-voice"))]
                {
                    false
                }
            };
            let expanded = connected || self.expanded_voice_rooms.contains(&room.id);
            let icon = self.channel_icon(&room, false);
            let selected = self.preferences.active_room.as_ref() == Some(&room.id);
            let mut row = self
                .control(
                    SharedString::from(format!("channel-{}", room.id)),
                    UiAction::ChannelRoom(room.id.clone()),
                    cx,
                )
                .w_full()
                .justify_start()
                .px(px(16.))
                .py(px(10.))
                .mb(px(2.))
                .gap(px(10.))
                .rounded(px(12.))
                .text_size(px(13.))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .when(selected, |d| d.bg(p.high).text_color(p.text))
                .child(icon)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .child(room.name.clone()),
                );
            if room.has_voice {
                let id = room.id.clone();
                row = row.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        if event.click_count == 2 {
                            this.act(UiAction::JoinVoice(id.clone()), window, cx);
                        }
                    }),
                );
            }
            if room.membership == "invite" {
                row = row.child(
                    self.control(
                        SharedString::from(format!("accept-{}", room.id)),
                        UiAction::Mutate(Mutation::Join, room.id.clone(), Value::Null),
                        cx,
                    )
                    .text_size(px(10.))
                    .text_color(p.accent)
                    .child(t("transcript.joinShort")),
                );
            } else if room.has_voice {
                if !people.is_empty() {
                    let mut avatars = div().flex().items_center();
                    for (index, person) in people.iter().take(3).enumerate() {
                        let avatar = self.voice_avatar(person, 20.);
                        avatars = avatars.child(
                            div()
                                .size(px(20.))
                                .when(index > 0, |d| d.ml(px(-7.)))
                                .child(avatar),
                        );
                    }
                    row = row.child(avatars).child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.outline)
                            .child(people.len().to_string()),
                    );
                }
                row = row.child(
                    self.control(
                        SharedString::from(format!("call-{}", room.id)),
                        UiAction::JoinVoice(room.id.clone()),
                        cx,
                    )
                    .p_0()
                    .child(Icon::new(IconName::Volume2).size(px(12.))),
                );
            }
            row = row.relative().when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("channel-row-{}", room.id)))
            });
            list = list.child(row);
            if room.has_voice && expanded && !people.is_empty() {
                list = list.child(self.voice_roster(&room, &people, cx));
            }
        }
        div()
            .size_full()
            .relative()
            .rounded(px(20.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(self.background_layer("channels", cx))
            .child(header)
            .child(list)
            .child(self.render_profile_card(cx))
            .into_any_element()
    }
    pub(super) fn render_profile_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.render_account_card(false, cx)
    }
    pub(super) fn render_account_card(
        &mut self,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let name = self
            .profile_name
            .clone()
            .unwrap_or_else(|| self.user_id().to_owned());
        let avatar = self.profile_avatar.clone();
        let avatar = self.avatar_tile(avatar.as_deref(), &name, 36., true);
        let subtitle: String = {
            #[cfg(feature = "native-voice")]
            {
                self.voice
                    .room
                    .as_ref()
                    .and_then(|id| self.rooms.iter().find(|r| &r.id == id))
                    .map(|r| r.name.clone())
                    .unwrap_or_else(|| t("server.online").into())
            }
            #[cfg(not(feature = "native-voice"))]
            {
                t("server.online").into()
            }
        };
        let account = self
            .control("account-card", UiAction::Page(Page::Profile), cx)
            .w_full()
            .justify_start()
            .p_0()
            .gap(px(10.))
            .rounded_none()
            .when(compact, |d| d.justify_center())
            .child(
                div().relative().child(avatar).child(
                    div()
                        .absolute()
                        .right_0()
                        .bottom_0()
                        .size(px(10.))
                        .rounded_full()
                        .border_2()
                        .border_color(p.card)
                        .bg(p.green),
                ),
            )
            .when(!compact, |d| {
                d.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.text)
                                .text_ellipsis()
                                .child(name),
                        )
                        .child(
                            div()
                                .mt(px(3.))
                                .text_size(px(10.))
                                .text_ellipsis()
                                .child(subtitle),
                        ),
                )
            });
        let mut controls = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(4.))
            .when(compact, |d| d.flex_col());
        #[cfg(feature = "native-voice")]
        {
            controls = controls
                .child(
                    self.icon_control(
                        "profile-mute",
                        if self.voice.muted {
                            IconName::MicOff
                        } else {
                            IconName::Mic
                        },
                        UiAction::Mute,
                        cx,
                    )
                    .when(self.voice.muted, |d| {
                        d.bg(p.error.opacity(0.15)).text_color(p.error)
                    }),
                )
                .child(
                    self.icon_control(
                        "profile-deafen",
                        if self.voice.deafened {
                            IconName::HeadphoneOff
                        } else {
                            IconName::Headphone
                        },
                        UiAction::Deafen,
                        cx,
                    )
                    .when(self.voice.deafened, |d| {
                        d.bg(p.error.opacity(0.15)).text_color(p.error)
                    }),
                );
        }
        controls = controls.child(
            self.icon_control(
                "profile-settings",
                IconName::Settings,
                UiAction::Page(Page::Appearance),
                cx,
            )
            .relative()
            .child(self.record_bounds("profile-settings")),
        );
        #[cfg(feature = "native-voice")]
        if self.voice.room.is_some() {
            controls = controls.child(div().flex_1()).child(
                self.icon_control("hangup", IconName::PhoneOff, UiAction::LeaveVoice, cx)
                    .bg(p.error.opacity(0.22))
                    .text_color(p.error),
            );
        }
        div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(p.border)
            .bg(p.card)
            .px(px(if compact { 8. } else { 14. }))
            .pt(px(14.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.record_bounds("profile"))
            .child(account)
            .child(controls)
            .into_any_element()
    }
}
