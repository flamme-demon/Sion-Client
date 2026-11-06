use super::*;

impl SionApp {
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
                            .bg(p.accent)
                            .text_color(p.background)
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
                            .child(self.caption("Tes espaces, tes conversations.")),
                    ),
            )
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if self.register {
                        "Créer un compte"
                    } else {
                        "Content de te retrouver"
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.caption("SERVEUR MATRIX"))
                    .child(Input::new(&self.server)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.caption("IDENTIFIANT"))
                    .child(Input::new(&self.username)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.caption("MOT DE PASSE"))
                    .child(Input::new(&self.password).mask_toggle()),
            );
        if self.register {
            form = form.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.caption("JETON D'INSCRIPTION · SI DEMANDÉ PAR LE SERVEUR"))
                    .child(Input::new(&self.registration_token)),
            );
        }
        let busy = self.login_busy || self.restoring;
        form = form
            .child(
                self.button(
                    "login",
                    if busy {
                        "Connexion en cours…"
                    } else if self.register {
                        "Créer mon compte"
                    } else {
                        "Se connecter"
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
                        "J'ai déjà un compte"
                    } else {
                        "Créer un compte"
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
            .child(
                self.caption(
                    "Tes messages restent chiffrés de bout en bout dans les salons chiffrés.",
                ),
            )
            .into_any_element()
    }

    pub(super) fn render_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui_component::resizable::{h_resizable, resizable_panel};
        let p = self.palette;
        let width = f32::from(window.viewport_size().width);
        let panels_visible = width >= 1100. && !self.preferences.panels.is_empty();
        let sidebar = self.preferences.sidebar_visible && width >= 850.;
        let rail = self.render_rail(cx);
        let mut row = div()
            .size_full()
            .p_3()
            .flex()
            .gap_3()
            .overflow_hidden()
            .child(rail);
        let mut workspace = h_resizable("workspace-columns");
        if sidebar {
            workspace = workspace.child(
                resizable_panel()
                    .size(px(self.preferences.sidebar_width))
                    .size_range(px(200.)..px(420.))
                    .child(self.render_sidebar(window, cx)),
            );
        }
        let mut middle = div().size_full().flex().flex_col().gap_3();
        if panels_visible && self.has_zone("top") {
            middle = middle.child(self.render_zone("top", window, cx));
        }
        let mut conversation = div().flex_1().min_h_0().flex().gap_3();
        if panels_visible && self.has_zone("left") {
            conversation = conversation.child(self.render_zone("left", window, cx));
        }
        conversation = conversation.child(self.render_chat(window, cx));
        if panels_visible && self.has_zone("right") {
            conversation = conversation.child(self.render_zone("right", window, cx));
        }
        middle = middle.child(conversation);
        if panels_visible && self.has_zone("bottom") {
            middle = middle.child(self.render_zone("bottom", window, cx));
        }
        workspace = workspace.child(resizable_panel().child(middle));
        let view = cx.entity().downgrade();
        workspace = workspace.on_resize(move |state, _, cx| {
            if sidebar {
                let width = state.read(cx).sizes().first().copied();
                if let Some(width) = width {
                    let _ = view.update(cx, |view, _| {
                        view.preferences.sidebar_width = f32::from(width).clamp(200., 420.);
                        view.persist();
                    });
                }
            }
        });
        row = row.child(div().h_full().flex_1().min_w_0().child(workspace));
        if !panels_visible && !self.preferences.panels.is_empty() {
            let panel = self.preferences.panels.last().cloned().unwrap_or_default();
            row = row.child(
                div()
                    .absolute()
                    .right_3()
                    .top_3()
                    .bottom_3()
                    .w(px(self.preferences.panel_width.min(width - 100.)))
                    .bg(p.surface)
                    .rounded(px(20.))
                    .border_1()
                    .border_color(p.border)
                    .shadow_lg()
                    .child(self.render_panel(&panel, window, cx)),
            );
        }
        if cx.has_active_drag() {
            for (zone, label) in [
                ("left", "À gauche"),
                ("right", "À droite"),
                ("top", "En haut"),
                ("bottom", "En bas"),
            ] {
                let area = div()
                    .id(SharedString::from(format!("dock-{zone}")))
                    .absolute()
                    .p_3()
                    .rounded_lg()
                    .bg(p.accent.opacity(0.85))
                    .text_color(p.background)
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(zone == "left", |area| {
                        area.left_3().top_3().bottom_3().w(px(90.))
                    })
                    .when(zone == "right", |area| {
                        area.right_3().top_3().bottom_3().w(px(90.))
                    })
                    .when(zone == "top", |area| {
                        area.top_3().left(px(120.)).right(px(120.)).h(px(70.))
                    })
                    .when(zone == "bottom", |area| {
                        area.bottom_3().left(px(120.)).right(px(120.)).h(px(70.))
                    })
                    .on_drop(
                        cx.listener(move |this, panel: &panels::DraggedPanel, window, cx| {
                            this.act(
                                UiAction::MovePanel(panel.key.clone(), zone.into()),
                                window,
                                cx,
                            )
                        }),
                    )
                    .child(label);
                row = row.child(area);
            }
        }
        row.into_any_element()
    }

    fn render_rail(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut rail = div()
            .w(px(62.))
            .flex_shrink_0()
            .h_full()
            .rounded(px(20.))
            .bg(p.surface)
            .p_2()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .child(
                div()
                    .size(px(42.))
                    .rounded(px(14.))
                    .bg(p.accent)
                    .text_color(p.background)
                    .text_xl()
                    .font_weight(FontWeight::BOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child("S"),
            )
            .child(self.icon_button("sidebar-toggle", IconName::PanelLeft, UiAction::Sidebar, cx))
            .child(self.icon_button("all-spaces", IconName::House, UiAction::Space(None), cx))
            .child(self.icon_button(
                "direct-messages",
                IconName::MessageCircle,
                UiAction::Space(Some("@dm".into())),
                cx,
            ))
            .child(div().h_px().w_full().bg(p.border));
        for space in self
            .rooms
            .iter()
            .filter(|r| r.is_space && r.membership == "join")
        {
            let active = self.preferences.active_space.as_ref() == Some(&space.id);
            let label: String = space.name.chars().take(2).collect();
            rail = rail.child(
                self.button(
                    SharedString::from(format!("space-{}", space.id)),
                    label,
                    UiAction::Space(Some(space.id.clone())),
                    cx,
                )
                .selected(active)
                .w(px(42.))
                .h(px(42.)),
            );
        }
        rail = rail
            .child(self.icon_button(
                "add-space",
                IconName::Plus,
                UiAction::Form(FormKind::CreateSpace, String::new()),
                cx,
            ))
            .child(div().flex_1())
            .child(self.icon_button(
                "discover",
                IconName::Search,
                UiAction::Page(Page::Discover),
                cx,
            ))
            .child(self.icon_button(
                "find-people",
                IconName::Users,
                UiAction::Page(Page::People),
                cx,
            ))
            .child(self.icon_button(
                "settings",
                IconName::Settings,
                UiAction::Page(Page::Profile),
                cx,
            ));
        rail.into_any_element()
    }

    fn render_sidebar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let active_space = self.preferences.active_space.clone();
        let space = active_space
            .as_ref()
            .and_then(|id| self.rooms.iter().find(|r| &r.id == id))
            .cloned();
        let title = space
            .as_ref()
            .map(|space| space.name.clone())
            .unwrap_or_else(|| {
                if active_space.as_deref() == Some("@dm") {
                    "Messages privés".into()
                } else {
                    "Tous les salons".into()
                }
            });
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .child(self.heading(title))
                    .child(
                        self.caption(
                            self.preferences
                                .server
                                .trim_start_matches("https://")
                                .trim_end_matches('/')
                                .to_owned(),
                        ),
                    ),
            )
            .child(self.icon_button(
                "manage-space",
                IconName::Ellipsis,
                UiAction::Page(if space.is_some() {
                    Page::Space
                } else {
                    Page::Discover
                }),
                cx,
            ));
        let filter = self.search.read(cx).value().to_lowercase();
        let mut visible: Vec<Salon> = self
            .rooms
            .iter()
            .filter(|room| {
                if room.is_space
                    || room.is_soundboard
                    || !room.name.to_lowercase().contains(&filter)
                {
                    return false;
                }
                match active_space.as_deref() {
                    Some("@dm") => room.is_dm,
                    Some(_) => space
                        .as_ref()
                        .is_some_and(|space| space.space_children.contains(&room.id)),
                    None => true,
                }
            })
            .cloned()
            .collect();
        visible.sort_by(|a, b| {
            b.last_activity
                .cmp(&a.last_activity)
                .then(a.name.cmp(&b.name))
        });
        let mut list = div()
            .id("channel-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        let mut sections = vec![
            ("INVITATIONS", "invite", None),
            ("CONVERSATIONS", "join", Some(false)),
            ("SALONS VOCAUX", "join", Some(true)),
        ];
        if active_space.as_deref() == Some("@dm") {
            sections = vec![
                ("MESSAGES PRIVÉS", "join", None),
                ("INVITATIONS", "invite", None),
            ];
        }
        for (title, membership, voice_filter) in sections {
            let rooms = visible
                .iter()
                .filter(|room| {
                    room.membership == membership
                        && voice_filter.is_none_or(|voice| room.has_voice == voice)
                })
                .collect::<Vec<_>>();
            if rooms.is_empty() {
                continue;
            }
            list = list.child(div().pt_4().pb_2().px_2().child(self.caption(title)));
            for room in rooms {
                let selected = self.preferences.active_room.as_ref() == Some(&room.id);
                let room_id = room.id.clone();
                let mut row = div()
                    .id(SharedString::from(format!("channel-{}", room.id)))
                    .px_3()
                    .py_2()
                    .rounded(px(12.))
                    .cursor_pointer()
                    .hover(|style| style.bg(p.card))
                    .when(selected, |style| style.bg(p.card).text_color(p.accent))
                    .flex()
                    .items_center()
                    .gap_2()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(UiAction::Room(room_id.clone()), window, cx)
                    }))
                    .child(
                        Icon::new(if room.has_voice {
                            IconName::Volume2
                        } else if room.is_dm {
                            IconName::MessageCircle
                        } else {
                            IconName::Hash
                        })
                        .size_4(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(room.name.clone()),
                    );
                if membership == "invite" {
                    row = row.child(
                        self.button(
                            SharedString::from(format!("accept-{}", room.id)),
                            "Rejoindre",
                            UiAction::Mutate(Mutation::Join, room.id.clone(), Value::Null),
                            cx,
                        )
                        .primary(),
                    );
                } else if room.has_voice {
                    row = row.child(self.icon_button(
                        SharedString::from(format!("call-{}", room.id)),
                        IconName::Phone,
                        UiAction::JoinVoice(room.id.clone()),
                        cx,
                    ));
                }
                list = list.child(row);
                if room.has_voice {
                    for user in &room.voice_users {
                        list = list.child(
                            div()
                                .pl_8()
                                .py_1()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().size(px(5.)).rounded_full().bg(rgb(0x84c7a1)))
                                .child(self.caption(user.name.clone())),
                        );
                    }
                }
            }
        }
        if visible.is_empty() {
            list = list.child(div().p_3().child(self.caption("Aucun salon à afficher.")));
        }
        let create = self
            .button(
                "create-room",
                "+ Nouveau salon",
                UiAction::Form(FormKind::CreateRoom, String::new()),
                cx,
            )
            .ghost()
            .w_full();
        let profile = self.render_profile_card(cx);
        div()
            .w_full()
            .h_full()
            .p_4()
            .rounded(px(20.))
            .bg(p.surface)
            .flex()
            .flex_col()
            .gap_3()
            .child(header)
            .child(Input::new(&self.search).cleanable(true))
            .child(list)
            .child(create)
            .child(profile)
            .into_any_element()
    }

    fn render_profile_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let user = self.user_id().to_owned();
        let display = user
            .trim_start_matches('@')
            .split(':')
            .next()
            .unwrap_or("Compte")
            .to_owned();
        let mut card = div()
            .rounded(px(14.))
            .p_3()
            .bg(p.card)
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
                            .size(px(32.))
                            .rounded_full()
                            .bg(p.accent)
                            .text_color(p.background)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                display
                                    .chars()
                                    .next()
                                    .unwrap_or('S')
                                    .to_uppercase()
                                    .to_string(),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_ellipsis()
                                    .child(display),
                            )
                            .child(self.caption("Connecté")),
                    )
                    .child(self.icon_button(
                        "profile-settings",
                        IconName::Settings,
                        UiAction::Page(Page::Profile),
                        cx,
                    )),
            );
        #[cfg(feature = "native-voice")]
        {
            if let Some(room_id) = &self.voice.room {
                let name = self
                    .rooms
                    .iter()
                    .find(|room| &room.id == room_id)
                    .map(|room| room.name.clone())
                    .unwrap_or_else(|| "Appel".into());
                card = card.child(self.caption(format!(
                    "{} · {}",
                    if self.voice.reconnecting {
                        "Reconnexion"
                    } else {
                        "En vocal"
                    },
                    name
                )));
            }
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        self.button(
                            "profile-mute",
                            if self.voice.muted {
                                "Micro coupé"
                            } else {
                                "Micro"
                            },
                            UiAction::Mute,
                            cx,
                        )
                        .selected(self.voice.muted),
                    )
                    .child(
                        self.button(
                            "profile-deafen",
                            if self.voice.deafened {
                                "Sourdine"
                            } else {
                                "Casque"
                            },
                            UiAction::Deafen,
                            cx,
                        )
                        .selected(self.voice.deafened),
                    )
                    .when(self.voice.room.is_some(), |row| {
                        row.child(self.icon_button(
                            "hangup",
                            IconName::PhoneOff,
                            UiAction::LeaveVoice,
                            cx,
                        ))
                    }),
            );
        }
        card.into_any_element()
    }
}
