use super::*;

/// Reserve the Tauri thumbnail box before requesting any pixels. The decoded
/// image must never change a cached virtual row's height (including bad or
/// missing Matrix metadata). Small originals are not enlarged.
pub(super) fn thumbnail_size(attachment: &sion_matrix::PieceJointe, available: f32) -> (f32, f32) {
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

/// Auteurs d'une réaction, dans l'ordre fourni par Matrix : nom connu des
/// détails du salon actif, profil courant prioritaire s'il est renseigné,
/// sinon l'identifiant Matrix complet (comportement de `Message.tsx`, qui
/// affiche `userIds`). Aucun nom inventé et aucune déduplication par nom :
/// deux identifiants peuvent porter le même libellé.
pub(super) fn reaction_author_names(
    user_ids: &[String],
    own_id: &str,
    own_name: Option<&str>,
    members: &[sion_matrix::MembreSalon],
) -> Vec<String> {
    user_ids
        .iter()
        .map(|id| {
            if id == own_id {
                if let Some(name) = own_name.map(str::trim).filter(|name| !name.is_empty()) {
                    return name.to_owned();
                }
            }
            members
                .iter()
                .find(|member| member.user_id == *id)
                .map(|member| member.display_name.trim())
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| id.clone())
        })
        .collect()
}

#[cfg(test)]
mod change_tests {
    use super::{changed_rows, reaction_author_names};
    use sion_matrix::MembreSalon;

    fn member(id: &str, name: &str) -> MembreSalon {
        MembreSalon {
            user_id: id.into(),
            display_name: name.into(),
            avatar_url: None,
            power_level: 0,
            presence: None,
        }
    }

    #[test]
    fn reaction_authors_use_room_names_profile_then_full_ids_without_dedup() {
        let members = vec![
            member("@camille:sion.test", " Camille "),
            member("@moi:sion.test", "Nom du salon"),
            member("@vide:sion.test", "   "),
            member("@meme-1:sion.test", "Alex"),
            member("@meme-2:sion.test", "Alex"),
        ];
        let ids: Vec<String> = [
            "@camille:sion.test",
            "@inconnu:sion.test",
            "@vide:sion.test",
            "@meme-1:sion.test",
            "@meme-2:sion.test",
            "@moi:sion.test",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(
            reaction_author_names(&ids, "@moi:sion.test", Some("Mon profil"), &members),
            [
                "Camille",
                "@inconnu:sion.test",
                "@vide:sion.test",
                "Alex",
                "Alex",
                "Mon profil",
            ]
        );
        assert_eq!(
            reaction_author_names(&ids, "@moi:sion.test", None, &members)[5],
            "Nom du salon",
            "sans profil, le nom du salon reste la source"
        );
        assert_eq!(
            reaction_author_names(&ids, "@moi:sion.test", Some("  "), &members)[5],
            "Nom du salon",
            "un profil blanc ne remplace pas le nom du salon"
        );
        assert!(reaction_author_names(&[], "@moi:sion.test", Some("Mon profil"), &members).is_empty());
    }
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
    /// Distance peinte entre le bas du fil et le bas de la vue, l'équivalent
    /// de `scrollHeight - scrollTop - clientHeight` chez Tauri.
    ///
    /// `ListAlignment::Bottom` rend `item_ix == count` **uniquement** quand la
    /// vue est collée au bas : c'est le cas exact, sans mesure. Sinon la borne
    /// peinte du dernier message donne la distance réelle ; le rembourrage bas
    /// de la liste (20 px) la rend négative au repos, d'où le plancher à zéro.
    /// Dernière ligne non mesurée alors qu'on n'est pas en bas : on n'est pas
    /// en bas (`f32::MAX`), jamais l'inverse.
    pub(super) fn chat_distance_from_bottom(&self) -> f32 {
        let count = self.list.item_count();
        if count == 0 || self.list.logical_scroll_top().item_ix >= count {
            return 0.;
        }
        self.list
            .bounds_for_item(count - 1)
            .map(|bounds| {
                let viewport_bottom = f32::from(self.list.viewport_bounds().bottom());
                (f32::from(bounds.bottom()) - viewport_bottom).max(0.)
            })
            .unwrap_or(f32::MAX)
    }

    /// Même règle que Tauri (`atBottom = scrollHeight - scrollTop -
    /// clientHeight < 50`) : en dessous de 50 px du bas, on est « en bas ».
    pub(super) fn chat_at_bottom(&self) -> bool {
        self.chat_distance_from_bottom() < 50.
    }

    /// Flèche ronde « aller tout en bas » de `MessageList.tsx` : 36 px, fond
    /// `surface-container-high`, libellé `on-surface`, ombre portée, chevron
    /// 18 px à 12 px du bas et 24 px de la droite de la vue. Elle n'existe que
    /// si la vue n'est pas en bas, et porte le point rouge « nouveaux
    /// messages plus bas » (`nonLusEnDessous`) quand un message d'un autre est
    /// arrivé depuis.
    fn scroll_down_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let distance = self.chat_distance_from_bottom();
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = std::fs::write(
                self.backend.directory.join("preview-chat-scroll.json"),
                json!({
                    "distance_from_bottom": distance,
                    "at_bottom": distance < 50.,
                    "new_below": self.chat_new_below,
                    "item_ix": self.list.logical_scroll_top().item_ix,
                    "item_count": self.list.item_count(),
                })
                .to_string(),
            );
        }
        if distance < 50. {
            // Zone de taille nulle : frère absolu de la liste, il ne doit ni
            // décaler le contenu ni participer au flex de la colonne.
            return div().absolute().size(px(0.)).into_any_element();
        }
        let tip = if self.chat_new_below {
            // Même clé que l'`aria-label` du point rouge de Tauri.
            t("chat.unreadBelow")
        } else {
            t("gpui.ui.scroll_to_bottom")
        };
        #[cfg(debug_assertions)]
        let tooltip_trace = self
            .preview_mode
            .then(|| self.backend.directory.join("preview-chat-scroll-tooltip.json"));
        let mut button = self
            .bare_control("chat-scroll-down", UiAction::ScrollChatToBottom, cx)
            .absolute()
            .bottom(px(12.))
            .right(px(24.))
            .size(px(36.))
            .rounded_full()
            .bg(p.high)
            .text_color(p.text)
            .shadow(vec![BoxShadow {
                color: gpui::hsla(0., 0., 0., 0.3),
                offset: point(px(0.), px(2.)),
                blur_radius: px(8.),
                spread_radius: px(0.),
            inset: false,
            }])
            .hover(move |style| style.bg(p.highest))
            .child(Icon::new(IconName::ChevronDown).size(px(IconName::ChevronDown.pixels())))
            .tooltip(move |window, cx| {
                #[cfg(debug_assertions)]
                if let Some(path) = &tooltip_trace {
                    let _ = std::fs::write(
                        path,
                        json!({"id": "chat-scroll-down", "text": tip}).to_string(),
                    );
                }
                gpui_component::tooltip::Tooltip::new(tip).build(window, cx)
            });
        if self.chat_new_below {
            button = button.child(
                div()
                    .absolute()
                    .top(px(0.))
                    .right(px(0.))
                    .size(px(10.))
                    .rounded_full()
                    .bg(p.error)
                    .border_2()
                    .border_color(p.high)
                    .child(self.record_bounds("chat-scroll-dot")),
            );
        }
        button
            .child(self.record_bounds("chat-scroll-down"))
            .into_any_element()
    }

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
        // Un fil ouvert prend la place du salon dans la carte : son en-tête,
        // ses messages, la même saisie. Le salon revient en fondu au retour.
        let dive = self.open_thread_root().map(str::to_owned);
        let header = match &dive {
            Some(root) => self.render_thread_header(&room, root, cx),
            None => self.render_room_header(&room, cx).into_any_element(),
        };
        let header = self.thread_transition("header", header, dive.is_some());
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
        // Ruban d'invitation de transcription, sous l'en-tête et au-dessus des
        // épingles/du partage comme `TranscriptInviteBanner` dans MainArea.
        // Il ne peint que dans le chat du vocal connecté.
        conversation = conversation.child(self.render_transcript_invite(&room.id, cx));
        if self.can_write() && self.edit.is_none() {
            conversation = conversation
                .drag_over::<ExternalPaths>(move |style, _, _, _| style.border_color(p.accent))
                .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                    if !this.blocking_overlay() && this.can_write() && this.edit.is_none() {
                        if let Some(room) = this.preferences.active_room.clone() {
                            this.add_attachment_paths(room, paths.paths().to_vec());
                            this.composer
                                .update(cx, |input, cx| input.focus(window, cx));
                            cx.notify();
                        }
                    }
                }));
        }
        if self.drop_paths {
            conversation = conversation.child(self.render_drop_zone(cx));
        }
        #[cfg(feature = "native-voice")]
        if !self.share_keys().is_empty() && !self.preferences.layout.share_floating {
            let height = if self.share_panel_collapsed() {
                // Replié (image masquée, ou tout est dans une fenêtre) : une
                // barre suffit, le chat récupère le reste. Onglets (40) et
                // bande d'explication.
                92.
            } else {
                (f32::from(window.viewport_size().height) * self.preferences.layout.share_height_vh
                    / 100.)
                    .min((f32::from(window.viewport_size().height) - 280.).max(80.))
            };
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
        // Bande des caméras : au-dessus du chat, sous le panneau de partage,
        // exactement comme `CameraStrip` dans `MainArea.tsx`. Elle ne prend de
        // hauteur que si une caméra est réellement visible ; aucune caméra ne
        // crée donc de panneau partage vide.
        #[cfg(feature = "native-voice")]
        {
            conversation = conversation.child(self.render_camera_strip(cx));
        }
        if self.preview_mode {
            self.module_bounds.borrow_mut().retain(|key, _| {
                ![
                    "message-",
                    "markdown-",
                    "mention-",
                    "album-",
                    "attachment-",
                    "bubble-",
                    "file-",
                    "chat-scroll-",
                    // Salon ou fil ouvert : seule la vue affichée garde ses
                    // sondes (noms de fil, résumés, départ, pastille…).
                    "thread-",
                    "threads-",
                    // Les sondes de barre sont peintes comme les autres : sans
                    // purge, une lecture entre deux frames mélange la vue de
                    // l'ancienne taille avec les blocs de la nouvelle, et les
                    // assertions de borne comparent deux mises en page.
                    "scroll-",
                ]
                .iter()
                .any(|prefix| key.starts_with(prefix))
            });
        }
        if let Some(root) = &dive {
            let layer = self.render_thread_dive(&room, root, window, cx);
            let layer = self.thread_transition("messages", layer, true);
            conversation = conversation.child(layer);
        } else {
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
                // La liste garde son `RefCell` emprunté pendant ce rappel : aucune
                // méthode de `ListState` (`item_count`, `bounds_for_item`…) n'est
                // interrogeable ici — « RefCell already mutably borrowed ». L'état
                // « en bas » se lit donc dans l'évènement, qui porte déjà la
                // dernière ligne visible ; le rendu, lui, mesure au pixel.
                if event.visible_range.end >= event.count {
                    // Revenu en bas (molette, glisser ou barre) : le point rouge
                    // « nouveaux messages plus bas » n'a plus de raison d'être.
                    let _ = view.update(cx, |this, cx| {
                        if this.chat_new_below {
                            this.chat_new_below = false;
                            cx.notify();
                        }
                    });
                }
                if event.is_scrolled {
                    // Le menu ⋯ de transcription est ancré au module, pas à la
                    // liste : un défilement du chat referme ce contexte flottant.
                    let _ = view.update(cx, |this, cx| {
                        if this.transcript_end_confirm {
                            this.cancel_transcript_end();
                            cx.notify();
                        }
                    });
                }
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
            .with_sizing_behavior(ListSizingBehavior::Auto)
            .flex_1()
            .min_h_0()
            .py(px(20.));
            let room_layer = div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .child(self.record_bounds("chat-message-list"))
                .child(self.chat_width_probe(cx))
                .child(message_list)
                // Frère absolu de la liste, jamais enfant de la zone
                // défilante : un overlay défilant agrandirait le contenu.
                .child(self.scroll_down_button(cx))
                .child(self.scrollbar_over("chat", ScrollbarAxis::Vertical, &self.list));
            let room_layer = self.thread_transition("messages", room_layer.into_any_element(), false);
            conversation = conversation.child(room_layer);
        }
        if dive.is_none() && self.active_messages().is_empty() && !self.timelines.contains_key(&room.id) {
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

    /// En-tête du salon : nom, onglets des modules, Fils, épinglés, membres,
    /// partage et menu ⋯.
    fn render_room_header(&mut self, room: &Salon, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let channel_icon = self.channel_icon(room, false, false);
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
            tabs = tabs.child(self.panel_tab("transcription", t("transcript.title"), IconName::Mic, cx));
        }
        if connected {
            tabs = tabs
                .child(self.panel_tab("soundboard", "Soundboard", IconName::Soundboard, cx))
                .child(self.panel_tab("memeboard", "Memeboard", IconName::Memeboard, cx));
        }
        header = header.child(tabs).child(div().flex_1());
        let threads_open = self.thread_panel.menu;
        let threads_unread = self.followed_threads_unread();
        let mut actions = div().flex().items_center().gap(px(2.)).child(
            // 16 px comme les épinglés et les membres (24 px par défaut).
            // Le menu des fils s'ancre sur cette sonde.
            self.control("threads", UiAction::ThreadsMenu, cx)
                .p(px(8.))
                .child(Icon::new(IconName::MessageCircle).size(px(16.)))
                .relative()
                .child(self.record_bounds("header-threads"))
                // Menu ouvert : l'infobulle le chevaucherait.
                .when(!threads_open, |d| {
                    d.tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("gpui.threads.title")).build(window, cx)
                    })
                })
                .when(threads_open, |d| d.bg(p.accent_container).text_color(p.accent))
                // Du nouveau dans un fil suivi : un point, comme un salon non lu.
                .when(threads_unread, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(5.))
                            .right(px(5.))
                            .size(px(7.))
                            .rounded_full()
                            .bg(p.accent)
                            .when(self.preview_mode, |d| {
                                d.child(self.record_bounds("header-threads-unread"))
                            }),
                    )
                }),
        ).child(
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
            let share_tip: &'static str = if self.voice.share_starting {
                "gpui.ui.share_starting"
            } else if self.voice.sharing {
                "chat.stopShare"
            } else {
                "chat.shareScreen"
            };
            // Badge « Sans son » de Tauri : le son était demandé mais la piste
            // n'a pas pu être publiée. Le clic n'agit pas, l'aide est au
            // survol (`screenShare.audioNotCaptured`).
            if self.voice.sharing && self.voice.share_audio_missing {
                actions = actions.child(
                    div()
                        .id("share-audio-warning")
                        .relative()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .px(px(10.))
                        .py(px(4.))
                        .rounded(px(12.))
                        .bg(p.error_container)
                        .text_color(p.error)
                        .text_size(px(12.))
                        .child("⚠")
                        .child(t("screenShare.noAudio"))
                        .tooltip(|window, cx| {
                            gpui_component::tooltip::Tooltip::new(t("screenShare.audioNotCaptured"))
                                .build(window, cx)
                        })
                        .child(self.record_bounds("share-audio-warning")),
                );
            }
            let camera_tip: &'static str = if self.voice.camera {
                "camera.stop"
            } else {
                "camera.start"
            };
            actions = actions.child(if self.voice.camera {
                self.bare_control("share-camera", UiAction::Camera, cx)
                    .p(px(8.))
                    .bg(p.error.opacity(0.2))
                    .text_color(p.error)
                    .hover(|style| style.bg(p.error.opacity(0.3)))
                    .child(Icon::new(IconName::CameraOn).size(px(IconName::CameraOn.pixels())))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(t(camera_tip)).build(window, cx)
                    })
                    .relative()
                    .child(self.record_bounds("share-camera"))
            } else {
                self.icon_control("share-camera", IconName::CameraOff, UiAction::Camera, cx)
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(t(camera_tip)).build(window, cx)
                    })
                    .relative()
                    .child(self.record_bounds("share-camera"))
            });
            // ⚙ d'édition pendant le partage : rouvre la fenêtre d'options en
            // mode « Appliquer ».
            if self.voice.sharing {
                actions = actions.child(
                    self.icon_control(
                        "share-options-gear",
                        IconName::Settings,
                        UiAction::ShareOptions(true),
                        cx,
                    )
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("screenShare.title"))
                            .build(window, cx)
                    })
                    .relative()
                    .child(self.record_bounds("share-options-gear")),
                );
            }
            let starting_hover = self.hover_fill(p.accent_container);
            let mut share_button = self
                .bare_control("share-screen", UiAction::Share, cx)
                .p(px(8.))
                .child(Icon::new(IconName::Screen).size(px(IconName::Screen.pixels())));
            if self.voice.share_starting {
                share_button = share_button
                    .bg(p.accent_container)
                    .text_color(p.accent)
                    .hover(move |style| style.bg(starting_hover));
            } else if self.voice.sharing {
                share_button = share_button
                    .bg(p.error.opacity(0.2))
                    .text_color(p.error)
                    .hover(|style| style.bg(p.error.opacity(0.3)));
            } else {
                share_button = share_button.hover(|style| style.bg(p.high));
            }
            actions = actions.child(
                share_button
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(t(share_tip)).build(window, cx)
                    })
                    .relative()
                    .child(self.record_bounds("share-screen")),
            );
        }
        #[cfg(feature = "native-voice")]
        let sharing = self.voice.sharing;
        #[cfg(not(feature = "native-voice"))]
        let sharing = false;
        let mut menu_items: Vec<(String, UiAction)> = Vec::new();
        // Menu ⋯ de Tauri : « Options de partage d'écran » pendant le partage.
        // L'action contextuelle du partage passe en tête ; les réglages du
        // salon restent accessibles juste après.
        if sharing {
            menu_items.push((t("screenShare.title").into(), UiAction::ShareOptions(true)));
        }
        if !room.is_dm {
            let settings = if self.can_manage() {
                t("channels.settings")
            } else {
                t("gpui.roomMenuInfo")
            };
            menu_items.push((
                settings.into(),
                UiAction::RoomDialog(room.id.clone(), "general".into()),
            ));
            // Tauri n'affiche « Inviter » que pour un salon sur invitation ;
            // le menu contextuel, lui, suit les droits réels.
            let can_invite = self
                .details
                .get(&room.id)
                .is_some_and(|details| details.moi >= details.niveau_invitation);
            if can_invite {
                menu_items.push((
                    t("channels.invite").into(),
                    UiAction::RoomDialog(room.id.clone(), "members".into()),
                ));
            }
        }
        if !menu_items.is_empty() {
            actions = actions.child(
                div()
                    .relative()
                    .child(self.action_menu("room-settings", menu_items, cx))
                    .child(self.record_bounds("room-settings")),
            );
        }
        header = header.child(actions);
        header
    }

    /// Fondu d'entrée d'une couche de la carte (en-tête, messages) quand on
    /// ouvre un fil ou qu'on revient au salon : le fil arrive par la droite,
    /// le salon revient par la gauche. Rien au premier affichage.
    pub(super) fn thread_transition(&self, layer: &'static str, element: AnyElement, thread: bool) -> AnyElement {
        let transition = self.thread_panel.transition;
        if transition == 0 || thread != self.thread_panel.entering {
            return element;
        }
        let shift = if thread { 36. } else { -28. };
        div()
            .relative()
            .flex()
            .flex_col()
            .when(layer == "messages", |d| d.flex_1().min_h_0())
            .child(element)
            .with_animation(
                ElementId::NamedInteger(SharedString::from(format!("thread-{layer}")), transition),
                Animation::new(Duration::from_millis(if thread { 260 } else { 220 }))
                    .with_easing(ease_out_quint()),
                move |layer, delta| layer.opacity(delta).left(px(shift * (1. - delta))),
            )
            .into_any_element()
    }

    /// Largeur de la zone des messages, mesurée à chaque peinture : les
    /// bulles et les médias s'y calent, au salon comme dans un fil.
    pub(super) fn chat_width_probe(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.entity().downgrade();
        let previous_width = self.chat_width;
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
        .inset_0()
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
        let row = index;
        // Message qui précède à l'écran : la fin de la ligne d'avant. En
        // « Fils à part », les réponses de fil retirées ne comptent pas.
        let shown_before = |app: &Self, row: usize| {
            row.checked_sub(1)
                .and_then(|before| app.chat_rows.get(before))
                .and_then(|range| app.active_messages().get(range.end - 1))
                .map(|m| (m.sender_id.clone(), m.ts))
        };
        let index = self
            .chat_rows
            .get(index)
            .map(|r| r.start)
            .unwrap_or_else(|| {
                self.active_messages().len() + index.saturating_sub(self.chat_rows.len())
            });
        let Some(message) = self.active_messages().get(index).cloned() else {
            // Message pas encore confirmé par le serveur : une bulle comme les
            // autres, à sa place dans le fil, avec une roue à la place de
            // l'heure (Réessayer / Copier dessous en cas d'échec).
            let offset = index.saturating_sub(self.active_messages().len());
            let Some(pending) = self.active_pending_rows().nth(offset) else {
                return div().into_any_element();
            };
            let state = SendState {
                transaction: pending.transaction.clone(),
                text: pending.text.clone(),
                error: pending.error.clone(),
            };
            let message = self.pending_message(pending);
            let previous = match offset.checked_sub(1).and_then(|o| self.active_pending_rows().nth(o)) {
                Some(before) => Some((self.user_id().to_owned(), before.created)),
                None => shown_before(self, self.chat_rows.len()),
            };
            let first = self.chat_rows.is_empty() && offset == 0;
            return self.render_chat_message(message, previous, first, None, Some(state), window, cx);
        };
        let previous = shown_before(self, row);
        self.render_chat_message(message, previous, row == 0, None, None, window, cx)
    }

    /// Bulle d'un message en attente, construite comme un message reçu : mon
    /// nom et mon avatar tels que le fil les montre, la réponse citée.
    pub(super) fn pending_message(&self, pending: &PendingMessage) -> Message {
        let me = self.user_id().to_owned();
        let own = self.active_messages().iter().rev().find(|m| m.sender_id == me);
        let reply_to = pending.reply.as_ref().map(|id| {
            let target = self.active_messages().iter().find(|m| &m.event_id == id);
            sion_matrix::Reponse {
                event_id: id.clone(),
                sender_id: target.map(|m| m.sender_id.clone()),
                user: target.map(|m| m.user.clone()),
                text: target.map(|m| m.text.clone()),
                msgtype: target.and_then(|m| m.msgtype.clone()),
                attachment_name: target
                    .and_then(|m| m.attachments.as_ref()?.first().map(|a| a.name.clone())),
            }
        });
        let thread = match (&pending.reply, &pending.thread) {
            (Some(id), _) => self
                .active_messages()
                .iter()
                .find(|m| &m.event_id == id)
                .and_then(threads::reply_thread),
            (None, Some(root)) => Some(threads::thread_of_root(self.active_messages(), root)),
            (None, None) => None,
        };
        Message {
            id: format!("pending-{}", pending.transaction),
            event_id: String::new(),
            transaction_id: Some(pending.transaction.clone()),
            sender_id: me.clone(),
            user: own
                .map(|m| m.user.clone())
                .or_else(|| self.profile_name.clone())
                .unwrap_or(me),
            role: own.map_or("user", |m| m.role),
            avatar_url: own
                .and_then(|m| m.avatar_url.clone())
                .or_else(|| self.profile_avatar.clone()),
            ts: pending.created,
            text: pending.text.clone(),
            formatted_body: None,
            msgtype: Some("m.text".into()),
            attachments: None,
            edited: None,
            reply_to,
            reactions: None,
            poll: None,
            thread,
            thread_summary: None,
        }
    }

    /// Emplacement d'avatar d'une ligne de message. L'avatar n'est peint
    /// qu'au premier message d'une suite (`grouped == false`) ; les suivants
    /// gardent exactement sa largeur, sinon le bord droit des bulles change
    /// d'un message à l'autre. Règle Tauri : `Message.tsx` ne dessine
    /// l'avatar que si `showHeader`, quel que soit l'auteur — mes propres
    /// messages n'y échappent pas.
    pub(super) fn chat_avatar_slot(
        &mut self,
        message: &Message,
        grouped: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = &message.id;
        let mut slot = div().relative().w(px(36.)).flex_shrink_0();
        if self.preview_mode {
            slot = slot.child(self.record_bounds(&format!("slot-avatar-{key}")));
        }
        if grouped {
            return slot.into_any_element();
        }
        if self.preview_mode {
            slot = slot.child(self.record_bounds(&format!("avatar-{key}")));
        }
        let avatar = message.avatar_url.as_deref();
        slot = slot.child(self.avatar_tile(avatar, &message.user, 36., true));
        self.opens_profile(
            format!("avatar-{key}"),
            slot,
            &message.sender_id,
            &message.user,
            avatar,
            cx,
        )
        .into_any_element()
    }

    pub(super) fn render_chat_message(
        &mut self,
        mut message: Message,
        previous: Option<(String, i64)>,
        first: bool,
        available_width: Option<f32>,
        mut pending: Option<SendState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        // Modification en attente : le nouveau texte s'affiche déjà sur le
        // message, avec la même roue qu'un envoi.
        if pending.is_none() && !message.event_id.is_empty() {
            let room = self.preferences.active_room.as_deref();
            if let Some(edit) = self.pending.iter().find(|p| {
                p.edit.as_deref() == Some(message.event_id.as_str()) && Some(p.room.as_str()) == room
            }) {
                message.text = edit.text.clone();
                message.formatted_body = None;
                message.edited = Some(true);
                pending = Some(SendState {
                    transaction: edit.transaction.clone(),
                    text: edit.text.clone(),
                    error: edit.error.clone(),
                });
            }
        }
        // Nouveau message sans identifiant serveur : ni menu, ni réactions.
        let unsent = pending.is_some() && message.event_id.is_empty();
        let sending = pending.as_ref().is_some_and(|state| state.error.is_none());
        let preview = available_width.is_some();
        let available_width = available_width.unwrap_or_else(|| {
            if self.chat_width > 0. {
                self.chat_width
            } else {
                f32::from(window.viewport_size().width) - 300.
            }
        });
        let mine = message.sender_id == self.user_id();
        // Le repli texte d'un sondage contient la question : le corps ne doit
        // pas la réafficher au-dessus de la carte.
        let poll_message = message.msgtype.as_deref() == Some("m.poll");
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
        // Même règle que Tauri (`MessageList.tsx` showHeader) : même auteur et
        // même jour, sans fenêtre de temps — un message envoyé une heure plus
        // tard par la même personne reste dans son groupe.
        let grouped = previous
            .as_ref()
            .is_some_and(|(sender, _)| *sender == message.sender_id && previous_date == date);
        let mut author = div()
            .px_1()
            .mb_1()
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text)
            .child(message.user.clone());
        if self.preview_mode {
            author = author
                .relative()
                .child(self.record_bounds(&format!("author-{}", message.id)));
        }
        let mut body = div()
            .min_w_0()
            .min_h_0()
            .flex_shrink_0()
            .max_w(relative(0.7))
            .when(preview, |d| d.max_w(px(available_width * 0.7)))
            .when(preview, |d| d.w(px(available_width * 0.7)))
            .flex()
            .flex_col()
            .when(mine, |d| d.items_end())
            .when(!mine, |d| d.items_start())
            .when(!grouped, |d| {
                d.child(self.opens_profile(
                    format!("author-{}", message.id),
                    author,
                    &message.sender_id,
                    &message.user,
                    message.avatar_url.as_deref(),
                    cx,
                ))
            })
            .when(self.preview_mode, |d| {
                d.relative()
                    .child(self.record_bounds(&format!("message-body-{}", message.id)))
            });
        // Conversation : le nom du fil au-dessus de la réponse, dans le
        // salon seulement (pas dans le fil ouvert).
        if let Some(thread) = message
            .thread
            .as_ref()
            .filter(|_| !self.threads_separate() && self.open_thread_root().is_none())
        {
            body = body.child(self.thread_tag(&message.id, thread, cx));
        }
        let mut bubble = div()
            .relative()
            .when(preview, |d| d.w_full())
            // Dans le fil, la bulle n'a pas de largeur imposée : un bloc de
            // code sans retour à la ligne lui donne une largeur max-content
            // (mesuré 1200 px pour un fil de 764 px) et le texte est alors
            // peint sur une largeur que la hauteur de ligne mesurée ne
            // connaît pas — d'où un vide interne de plusieurs milliers de
            // pixels. Elle ne peut pas dépasser son corps, déjà borné à 70 %.
            .max_w_full()
            .min_h_0()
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
        let thread_fallback = message.thread.as_ref().is_some_and(|thread| thread.falling_back);
        if let Some(reply) = message.reply_to.as_ref().filter(|_| !thread_fallback) {
            let action = UiAction::Jump(reply.event_id.clone());
            bubble =
                bubble.child(
                    div()
                        .id(SharedString::from(format!("reply-{}", message.id)))
                        .when(self.preview_mode, |d| {
                            d.relative()
                                .child(self.record_bounds(&format!("reply-{}", message.id)))
                        })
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
        // Tauri rend le `formatted_body` même quand le corps texte est vide
        // (`MarkdownRenderer.tsx` teste `formattedBody` en premier).
        let has_body = !message.text.trim().is_empty()
            || message
                .formatted_body
                .as_deref()
                .is_some_and(|html| !html.trim().is_empty());
        if !has_attachments && has_body && !poll_message {
            bubble = bubble.child(self.message_body(
                &format!("message-content-{}", message.id),
                &message.text,
                message.formatted_body.as_deref(),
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
                // Son (dont `.ogx`) : lu dans sa carte, avec barre et volume.
                if !attachment.mime_type.starts_with("video/")
                    && crate::media::playable_attachment(&attachment.mime_type, &attachment.name)
                {
                    let room = self.preferences.active_room.clone().unwrap_or_default();
                    let mut card =
                        self.render_audio_card(&room, &message.event_id, attachment, width + 26., cx);
                    if self.preview_mode {
                        card = card.child(self.record_bounds(&format!("file-{}", message.id)));
                    }
                    let target = attachment.clone();
                    let menu_target = image_menu.clone();
                    card = card.on_mouse_down(MouseButton::Right, move |_, _, _| {
                        *menu_target.borrow_mut() = Some(target.clone());
                    });
                    bubble = bubble.child(card);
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
                    audio: false,
                };
                file =
                    file.w(px(width + 26.))
                        .h(px(if is_video { video_height + 74. } else { 66. }));
                if is_video {
                    if video_active {
                        file =
                            file.child(self.render_inline_surface(width, video_height, "row", cx));
                    } else {
                        let action = inline_action;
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
                                // Posée sur tout le cadre : sinon l'image prend la
                                // hauteur de ses proportions et une miniature
                                // verticale n'en montre que le haut, agrandi.
                                preview = preview.child(
                                    img(image)
                                        .absolute()
                                        .inset_0()
                                        .size_full()
                                        .object_fit(ObjectFit::Contain),
                                );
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
                                    // Le ▶ rond des sons, en plus grand.
                                    div()
                                        .size(px(56.))
                                        .rounded_full()
                                        .bg(self.palette.accent)
                                        .text_color(self.palette.on_accent)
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
                        // Vidéo : le ▶ rond de l'aperçu suffit, comme sur la maquette.
                        .children((!is_video).then(|| {
                            self.button(
                                SharedString::from(format!("open-{}", attachment.id)),
                                t("download.open"),
                                UiAction::Preview(attachment.url.clone(), attachment.name.clone()),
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
                // Clic droit sur la carte : le menu du message propose
                // « Enregistrer » et « Enregistrer sous… » pour ce fichier.
                let target = attachment.clone();
                let menu_target = image_menu.clone();
                file = file.on_mouse_down(MouseButton::Right, move |_, _, _| {
                    *menu_target.borrow_mut() = Some(target.clone());
                });
                bubble = bubble.child(file);
            }
        }
        if has_attachments && has_body && !poll_message {
            bubble = bubble.child(self.message_body(
                &format!("message-content-{}", message.id),
                &message.text,
                message.formatted_body.as_deref(),
                cx,
            ));
            if let Some(preview) = self.render_link_preview(&message.text, cx) {
                bubble = bubble.child(preview);
            }
        }
        if let Some(poll) = &message.poll {
            // Largeur plafonnée à 420 px comme la référence, mais réduite en
            // fenêtre étroite pour ne jamais déborder de la bulle.
            let width = ((available_width - 54.) * 0.7 - 58.).clamp(240., 420.);
            bubble = bubble.child(self.render_poll_card(
                &message.id,
                &message.event_id,
                poll,
                mine,
                width,
                window,
                cx,
            ));
        }
        let stamp_color = if mine { p.on_accent_container } else { p.outline };
        let label = format!(
            "{}{}",
            if message.edited == Some(true) {
                t("gpui.editedPrefix")
            } else {
                ""
            },
            time
        );
        // Mes messages portent leur état à droite de l'heure, comme Telegram
        // ou WhatsApp : une roue pendant l'envoi, une coche une fois le
        // message reçu par le serveur, une alerte en rouge s'il a échoué.
        let status = mine.then(|| match pending.as_ref().map(|state| state.error.is_some()) {
            Some(false) => div()
                .opacity(0.65)
                .child(
                    gpui_component::spinner::Spinner::new()
                        .icon(gpui_component::Icon::empty().path("icons/loader-circle.svg"))
                        .with_size(gpui_component::Size::XSmall)
                        .color(stamp_color),
                )
                .into_any_element(),
            Some(true) => gpui_component::Icon::empty()
                .path("icons/circle-alert.svg")
                .with_size(gpui_component::Size::XSmall)
                .text_color(p.error)
                .into_any_element(),
            None => div()
                .opacity(0.65)
                .child(
                    gpui_component::Icon::empty()
                        .path("icons/check.svg")
                        .with_size(gpui_component::Size::XSmall)
                        .text_color(stamp_color),
                )
                .into_any_element(),
        });
        // L'horodatage est posé en absolu : la bulle doit rester assez large
        // pour lui, sinon « Ok » couperait l'heure ou son état.
        let stamp_width = 20. + label.chars().count() as f32 * 6. + if mine { 15. } else { 0. };
        let stamp = div()
            .absolute()
            .bottom(px(4.))
            .right(px(10.))
            .flex()
            .items_center()
            .gap(px(3.))
            .text_size(px(10.))
            .text_color(stamp_color)
            .child(div().opacity(0.65).child(label))
            .children(status);
        bubble = bubble
            .min_w(px(stamp_width))
            .when(sending, |d| d.opacity(0.6))
            .child(stamp);
        if self.preview_mode {
            bubble = bubble.child(self.record_bounds(&format!("bubble-{}", message.id)));
        }
        // Le résumé du fil, sauf sur le départ du fil ouvert. En « Fils à
        // part », c'est un tiroir collé sous la bulle, à sa largeur : la
        // bulle perd ses coins du bas. Sous une bulle étroite, il se réduit
        // à « 3 réponses » (au moins sa propre largeur, débordant alors du
        // côté opposé à l'auteur).
        let card = if self.threads_separate() {
            threads::summary_card(&message, ((available_width - 54.) * 0.7 - 58.).max(1.).min(480.))
        } else {
            threads::SummaryCard::Full
        };
        let summary = message
            .thread_summary
            .as_ref()
            .filter(|_| self.open_thread_root() != Some(message.event_id.as_str()))
            .map(|summary| self.thread_summary_line(&message.id, &message.event_id, summary, card, mine, cx));
        match summary {
            Some(line) if self.threads_separate() => {
                body = body.child(
                    div()
                        .min_w_0()
                        .max_w_full()
                        .flex_shrink_0()
                        .when(preview, |d| d.w_full())
                        .flex()
                        .flex_col()
                        .when(mine, |d| d.items_end())
                        .when(!mine, |d| d.items_start())
                        .child(bubble.rounded_bl(px(0.)).rounded_br(px(0.)))
                        .child(
                            // Largeur nulle : la carte ne grandit pas le
                            // bloc, elle prend celle de la bulle.
                            div()
                                .w(px(0.))
                                .min_w(relative(1.))
                                .flex()
                                .when(mine, |d| d.justify_end())
                                .child(if card != threads::SummaryCard::Full {
                                    line.flex_shrink_0().min_w(relative(1.))
                                } else {
                                    line.flex_shrink_0().w_full()
                                }),
                        ),
                );
            }
            Some(line) => body = body.child(bubble).child(line),
            None => body = body.child(bubble),
        }
        if let Some(SendState {
            transaction,
            text,
            error: Some(error),
        }) = pending.as_ref()
        {
            // Une ligne courte sous la bulle, alignée sur elle : le détail de
            // l'erreur reste au survol de « Non envoyé ».
            let link = |id: String, label: &str, action: UiAction| {
                div()
                    .id(SharedString::from(id))
                    .cursor_pointer()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.accent)
                    .hover(|d| d.underline())
                    .child(label.to_owned())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.act(action.clone(), window, cx)
                    }))
            };
            let detail = t_args("gpui.pendingSendFailed", &[("error", error.clone())]);
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px_1()
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(
                        div()
                            .id(SharedString::from(format!("pending-error-{transaction}")))
                            .child(t("gpui.pendingNotSent").to_owned())
                            .tooltip(move |window, cx| {
                                gpui_component::tooltip::Tooltip::new(detail.clone()).build(window, cx)
                            }),
                    )
                    .child(div().text_color(p.muted).child("·"))
                    .child(link(
                        format!("retry-pending-{transaction}"),
                        t("gpui.ui.retry_send"),
                        UiAction::RetryPending(transaction.clone()),
                    ))
                    .child(div().text_color(p.muted).child("·"))
                    .child(link(
                        format!("copy-pending-{transaction}"),
                        t("gpui.ui.copy"),
                        UiAction::Copy(text.clone()),
                    )),
            );
        }
        if pending.is_none() {
            if let Some(reactions) = self.chat_reactions(&message, window, cx) {
                body = body.child(reactions);
            }
            let actions = self.chat_message_actions(&message, cx);
            body = body.child(actions);
        }
        let readers = self
            .preferences
            .active_room
            .as_ref()
            .and_then(|room| self.receipts.get(room))
            .and_then(|receipts| receipts.lectures.get(&message.event_id))
            .filter(|readers| !readers.is_empty() && !preview)
            .cloned();
        // Les avatars des lecteurs ne pendent pas à la bulle : ils se posent
        // sur toute la largeur de la ligne de message, collés au bord droit,
        // pour être toujours au même endroit d'un message à l'autre.
        let readers = readers
            .filter(|readers| !readers.is_empty())
            .map(|readers| {
                let shown = 4;
                let mut stack = div().flex().items_center();
                for (index, person) in readers.iter().take(shown).enumerate() {
                    stack =
                        stack.child(div().when(index > 0, |d| d.ml(px(-6.))).child(
                            self.avatar_tile(person.avatar.as_deref(), &person.nom, 16., true),
                        ));
                }
                // Survol : « Vu par a, b, c » comme `LecteursMessage.tsx` (title).
                let names = readers
                    .iter()
                    .map(|person| person.nom.clone())
                    .collect::<Vec<_>>()
                    .join(", ");
                let seen_by = t_args("chat.seenBy", &[("noms", names)]);
                let mut group = div()
                    .id(SharedString::from(format!("readers-stack-{}", message.id)))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .cursor_default()
                    .child(stack);
                if readers.len() > shown {
                    group = group.child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(format!("+{}", readers.len() - shown))
                            .when(self.preview_mode, |d| {
                                d.relative().child(
                                    self.record_bounds(&format!("readers-more-{}", message.id)),
                                )
                            }),
                    );
                }
                // Sonde de test : le constructeur d'infobulle n'est appelé qu'une
                // fois le survol reconnu (délai GPUI de 500 ms). Écrire le texte
                // attendu prouve que le survol du groupe — avatars et « +N » —
                // ouvre bien « Vu par … », sans comparer des pixels.
                #[cfg(debug_assertions)]
                let tooltip_trace = self
                    .preview_mode
                    .then(|| (self.backend.directory.clone(), message.id.clone()));
                let group = group.tooltip(move |window, cx| {
                    #[cfg(debug_assertions)]
                    if let Some((directory, id)) = &tooltip_trace {
                        let _ = std::fs::write(
                            directory.join("preview-tooltip.json"),
                            json!({"id": id, "text": seen_by.clone()}).to_string(),
                        );
                    }
                    gpui_component::tooltip::Tooltip::new(seen_by.clone()).build(window, cx)
                });
                let slot = div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .child(group);
                slot.when(self.preview_mode, |d| {
                    d.relative()
                        .child(self.record_bounds(&format!("readers-{}", message.id)))
                })
                .into_any_element()
            });
        let row = div()
            .id(SharedString::from(format!("message-{}", message.id)))
            .relative()
            .min_h_0()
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
                    .min_h_0()
                    .when(mine, |d| d.justify_end())
                    .when(!mine, |d| {
                        d.child(self.chat_avatar_slot(&message, grouped, cx))
                    })
                    .child(body)
                    .when(mine, |d| {
                        d.child(self.chat_avatar_slot(&message, grouped, cx))
                    }),
            )
            .children(readers);
        if unsent {
            return row.into_any_element();
        }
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
            // Résolution en une passe, avant les emprunts mutables du rendu :
            // les détails du salon actif sont la seule source de noms, sans
            // requête ni recherche dans un autre salon.
            let authors: Vec<String> = {
                let members = self
                    .preferences
                    .active_room
                    .as_ref()
                    .and_then(|room| self.details.get(room))
                    .map(|details| details.membres.as_slice())
                    .unwrap_or(&[]);
                let own_name = self.profile_name.as_deref();
                reactions
                    .iter()
                    .map(|reaction| {
                        reaction_author_names(
                            &reaction.user_ids,
                            self.user_id(),
                            own_name,
                            members,
                        )
                        .join(", ")
                    })
                    .collect()
            };
            let mut row = div().flex().flex_wrap().gap_2();
            for (reaction, authors) in reactions.iter().zip(authors) {
                let selected = reaction.user_ids.iter().any(|id| id == self.user_id());
                let emoji = self.reaction_emoji(&reaction.emoji, window);
                let mut button = self
                    .control(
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
                    .bg(if selected {
                        p.accent_container
                    } else {
                        p.high
                    })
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
                            .child(self.record_bounds(&format!(
                                "reaction-authors-{}-{}",
                                message.id, reaction.emoji
                            )))
                    });
                // Infobulle des auteurs, comme le `title` de `Message.tsx` mais
                // avec les noms connus du salon ; vide si Matrix ne fournit
                // aucun identifiant.
                if !authors.is_empty() {
                    #[cfg(debug_assertions)]
                    let tooltip_trace = if self.preview_mode {
                        Some((
                            self.backend.directory.clone(),
                            message.id.clone(),
                            reaction.emoji.clone(),
                        ))
                    } else {
                        None
                    };
                    button = button.tooltip(move |window, cx| {
                        #[cfg(debug_assertions)]
                        if let Some((directory, message_id, emoji)) = &tooltip_trace {
                            let _ = std::fs::write(
                                directory.join("preview-reaction-tooltip.json"),
                                json!({
                                    "key": format!("{message_id}-{emoji}"),
                                    "message": message_id,
                                    "emoji": emoji,
                                    "text": authors.as_str(),
                                })
                                .to_string(),
                            );
                        }
                        gpui_component::tooltip::Tooltip::new(authors.clone())
                            .max_w(px(420.))
                            .build(window, cx)
                    });
                }
                row = row.child(button);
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
            .when(self.preview_mode, |d| {
                d.relative().child(
                    self.record_bounds(&format!("message-actions-row-{}", message.id)),
                )
            })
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
        // message may create a menu while a modal is open; the Paramètres and
        // Compte side panels leave the chat usable (Tauri behavior). Le menu
        // lui-même est monté à la racine (`message_menu`) pour que sa phase de
        // confirmation garde la même ancre sans nouvelle fenêtre.
        row.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                this.open_message_menu(
                    &message,
                    image_menu.clone(),
                    event.position,
                    window,
                    cx,
                );
            }),
        )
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

    fn render_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // La liste suit le texte **et** le curseur, qui bouge aussi sans
        // événement `Change` (flèches, clic, sélection).
        self.sync_autocomplete(cx);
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
            .relative()
            .rounded(px(14.))
            .border_2()
            .border_color(Hsla::transparent_black())
            .bg(p.high)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(self.record_bounds("composer-field"));
        field = field.child(self.render_pending_files(cx));
        // Éjection du vocal (Tauri `ChatInput.tsx`) : bandeau persistant
        // au-dessus de la saisie, avec « Reconnecter » et la croix.
        if let Some((_, label)) = self.voice_kick.clone() {
            wrapper = wrapper.child(
                div()
                    .relative()
                    .mb(px(6.))
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(16.))
                    .bg(p.error_container)
                    .text_color(p.text)
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(self.record_bounds("voice-kick-banner"))
                    .child(Icon::new(IconName::PhoneOff).size(px(18.)).flex_shrink_0())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(relative(1.3))
                            .child(label),
                    )
                    .child(
                        div()
                            .id("voice-kick-reconnect")
                            .relative()
                            .flex_shrink_0()
                            .px(px(14.))
                            .py(px(7.))
                            .rounded(px(12.))
                            .bg(p.error)
                            .text_color(p.on_error)
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .child(self.record_bounds("voice-kick-reconnect"))
                            .child(t("voice.reconnect"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.act(UiAction::KickReconnect, window, cx)
                            })),
                    )
                    .child(
                        self.icon_control("voice-kick-close", IconName::X, UiAction::KickDismiss, cx)
                            .relative()
                            .flex_shrink_0()
                            .child(self.record_bounds("voice-kick-close")),
                    ),
            );
        }
        let thread_hint = self
            .reply
            .as_ref()
            .and_then(|reply| self.active_messages().iter().find(|m| &m.event_id == reply))
            .and_then(threads::reply_thread)
            .map(|thread| threads::composer_hint(crate::i18n::language(), &thread));
        if thread_hint.is_none() {
            // L'indication disparue ne repeint plus sa sonde : le harnais la
            // croirait encore affichée.
            self.forget_preview_bounds("composer-thread-hint");
        }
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
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .line_clamp(2)
                                    .text_size(px(12.))
                                    .text_color(p.muted)
                                    .child(preview),
                            )
                            .children(thread_hint.map(|hint| {
                                div()
                                    .relative()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .text_size(px(11.))
                                    .text_color(p.accent)
                                    .child(Icon::new(IconName::MessageCircle).size(px(12.)))
                                    .child(hint)
                                    .child(self.record_bounds("composer-thread-hint"))
                            })),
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
                            // GPUI Kit 0.12 ajoute les marges de la taille dans
                            // la zone multiligne : `xsmall` n'en garde que 4 px
                            // à l'horizontale, comme l'ancien `px(4.)`.
                            Textarea::new(&self.composer)
                                .xsmall()
                                .appearance(false)
                                .bordered(false)
                                .disabled(!can_write)
                                .px(px(0.))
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
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("chat.mention")).build(window, cx)
                    })
                    .relative()
                    .child(self.record_bounds("mention"))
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
                self.filled_control(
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
                .when(!enabled, |d| d.opacity(0.4))
                .relative()
                .child(self.record_bounds("send-message"))
                .child(Icon::new(IconName::Send).size(px(18.))),
            );
        field = field.child(toolbar);
        // Liste de mentions/smileys : ancre de hauteur nulle juste au-dessus de
        // la carte, liste absolue qui pousse vers le haut (Tauri : `bottom:
        // 100%`), et `deferred` pour échapper au `overflow_hidden` de la carte
        // de conversation. La carte garde son propre contenu non rogné.
        if let Some(list) = self.render_autocomplete(window, cx) {
            wrapper = wrapper.child(
                div().relative().w_full().h(px(0.)).child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(4.))
                        .child(gpui::deferred(list)),
                ),
            );
        }
        wrapper = wrapper.child(field);
        wrapper.into_any_element()
    }
}

impl SionApp {
    /// Entrée/sortie du glisser-déposer de fichiers. `drag_over` ne fournit
    /// aucun événement de sortie, donc la position est comparée aux limites
    /// du module de conversation, et `render` remet le drapeau à faux dès que
    /// le glisser n'est plus actif.
    pub(super) fn drag_paths_move(
        &mut self,
        event: &DragMoveEvent<ExternalPaths>,
        cx: &mut Context<Self>,
    ) {
        let inside = self
            .module_bounds
            .borrow()
            .get("chat")
            .is_some_and(|chat| chat.contains(&event.event.position));
        let active = inside
            && self.can_write()
            && !self.blocking_overlay()
            && self.edit.is_none();
        if self.drop_paths != active {
            self.drop_paths = active;
            cx.notify();
        }
    }

    /// Grand panneau de dépôt Tauri : contour pointillé, fond de carte et les
    /// deux textes, sans intercepter les événements (`DropZone.tsx` n'a pas
    /// `pointerEvents`, le dépôt reste géré par la conversation).
    pub(super) fn render_drop_zone(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let _ = cx;
        div()
            .absolute()
            .inset(px(12.))
            .rounded(px(28.))
            .bg(p.card)
            .opacity(0.95)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        // GPUI 0.2.2 n'a pas de bordure pointillée : le cadre
                        // est un chemin tracé avec un motif de tirets.
                        let mut path =
                            gpui::PathBuilder::stroke(px(2.)).dash_array(&[px(6.), px(4.)]);
                        let radius = px(28.);
                        let x = bounds.origin.x;
                        let y = bounds.origin.y;
                        let right = x + bounds.size.width;
                        let bottom = y + bounds.size.height;
                        path.move_to(point(x + radius, y));
                        path.line_to(point(right - radius, y));
                        path.arc_to(
                            point(radius, radius),
                            px(0.),
                            false,
                            true,
                            point(right, y + radius),
                        );
                        path.line_to(point(right, bottom - radius));
                        path.arc_to(
                            point(radius, radius),
                            px(0.),
                            false,
                            true,
                            point(right - radius, bottom),
                        );
                        path.line_to(point(x + radius, bottom));
                        path.arc_to(
                            point(radius, radius),
                            px(0.),
                            false,
                            true,
                            point(x, bottom - radius),
                        );
                        path.line_to(point(x, y + radius));
                        path.arc_to(
                            point(radius, radius),
                            px(0.),
                            false,
                            true,
                            point(x + radius, y),
                        );
                        path.close();
                        if let Ok(path) = path.build() {
                            window.paint_path(path, p.accent);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.accent)
                    .child(t("chat.dropFiles")),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .child(t("chat.dropFilesHint")),
            )
            .into_any_element()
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

/// Bulle pas encore confirmée par le serveur : une roue à la place de
/// l'heure pendant l'envoi, puis Réessayer / Copier en cas d'échec.
#[derive(Clone)]
pub(super) struct SendState {
    pub(super) transaction: String,
    pub(super) text: String,
    pub(super) error: Option<String>,
}
