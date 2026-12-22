use super::*;

/// Bannière de l'aperçu (scénario `parity-member-menu-admin`).
pub(super) const PREVIEW_BANNER: &str = "mxc://sion.test/preview-banner";

#[derive(Clone)]
pub(super) struct MemberMenu {
    pub user: String,
    pub name: String,
    pub room: String,
    avatar: Option<String>,
    position: Point<Pixels>,
    pub request: u64,
    pub data: Value,
    common_open: bool,
    /// Sous-menu « Modération » ouvert à côté du menu.
    moderation_open: bool,
}

#[derive(Clone)]
pub(super) enum MemberAction {
    Message,
    Poke,
    Ignore(bool),
    LocalMute,
    ResetVolume,
    KickVoice,
    /// Expulser du salon, avec un motif (Tauri `contextMenu.kickRoom`).
    Kick,
    Ban,
    Role(i64),
    Common,
    /// Ouvre ou ferme le sous-menu Modération.
    Moderation,
    OpenRoom(String),
    Suspend,
}

/// Actions de modération proposées sur un membre, selon les niveaux de
/// pouvoir du salon. Mêmes règles que Tauri (`UserContextMenu.tsx`).
#[derive(Debug, PartialEq, Eq)]
struct MemberRights {
    /// Sortir du vocal n'est qu'un signal Sion (`com.sion.voice_kick`), pas
    /// une expulsion Matrix : un admin peut en sortir un autre, et le niveau
    /// infini d'un créateur de salon (v12) compte pour 100.
    voice_kick: bool,
    /// Expulsion et bannissement Matrix : niveau strictement supérieur, sinon
    /// le serveur refuse.
    moderate: bool,
    /// Changer un rôle exige d'être admin, au-dessus de la cible.
    change_role: bool,
}

impl MemberRights {
    fn new(own: bool, mine: i64, power: i64) -> Self {
        Self {
            voice_kick: !own && mine >= 50 && mine >= power.min(100),
            moderate: !own && mine >= 50 && mine > power,
            change_role: !own && mine >= 100 && mine > power,
        }
    }
}

impl SionApp {
    pub(super) fn open_member_menu(
        &mut self,
        user: String,
        name: String,
        avatar: Option<String>,
        room: String,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let volume = self
            .preferences
            .participant_volumes
            .get(&user)
            .cloned()
            .unwrap_or_default();
        let request = self.next_request();
        self.member_menu = None;
        self.member_volume
            .update(cx, |slider, cx| slider.set_value(volume.volume, window, cx));
        let mut data = Value::Null;
        if self.preview_mode {
            let details = self.details.get(&room).or_else(|| {
                self.preferences
                    .active_room
                    .as_ref()
                    .and_then(|r| self.details.get(r))
            });
            data = json!({
                "power":details.and_then(|d| d.membres.iter().find(|m| m.user_id == user)).map(|m| m.power_level).unwrap_or(0),
                "my_power":details.map(|d| d.moi).unwrap_or(0),"ignored":false,
                "version":{"version":"2.0.2","os":"Linux"},"common":["!preview-3:sion.test"],
                "server_admin":self.server_admin(),
                "banner": self.images.contains_key(PREVIEW_BANNER).then_some(PREVIEW_BANNER),
            });
        } else {
            self.backend.dispatch(Action::Query {
                id: request,
                kind: Query::Participant,
                room: room.clone(),
                term: user.clone(),
            });
        }
        self.admin_member_suspension(user.clone());
        self.member_menu = Some(MemberMenu {
            user,
            name,
            avatar,
            room,
            position,
            request,
            data,
            common_open: false,
            moderation_open: false,
        });
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Rend un élément du fil (avatar, nom de l'auteur, mention) cliquable :
    /// un clic, gauche ou droit, ouvre la carte de profil de la personne au
    /// lieu du menu du message. Sous une fenêtre, l'aperçu d'un message garde
    /// son propre menu.
    pub(super) fn opens_profile(
        &self,
        id: String,
        element: Div,
        user: &str,
        name: &str,
        avatar: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (user, name, avatar) = (user.to_owned(), name.to_owned(), avatar.map(str::to_owned));
        let open = move |this: &mut Self, position, window: &mut Window, cx: &mut Context<Self>| {
            if user.is_empty() || this.blocking_overlay() {
                return;
            }
            let room = this.preferences.active_room.clone().unwrap_or_default();
            // La photo à jour du salon, sinon celle du message.
            let avatar = this
                .details
                .get(&room)
                .and_then(|details| details.membres.iter().find(|m| m.user_id == user))
                .and_then(|member| member.avatar_url.clone())
                .or_else(|| avatar.clone());
            this.open_member_menu(user.clone(), name.clone(), avatar, room, position, window, cx);
            cx.stop_propagation();
        };
        let right = open.clone();
        element
            .id(SharedString::from(id))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    right(this, event.position, window, cx)
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                open(this, event.position(), window, cx)
            }))
    }

    pub(super) fn apply_member_volumes(&mut self) {
        self.persist();
        #[cfg(feature = "native-voice")]
        if !self.preview_mode {
            self.backend
                .voice
                .dispatch(crate::voice::VoiceCommand::ParticipantVolumes(
                    self.preferences.clone(),
                ));
        }
    }

    pub(super) fn member_menu_action(
        &mut self,
        action: MemberAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = &mut self.member_menu else {
            return;
        };
        match &action {
            MemberAction::LocalMute => {
                let volume = self
                    .preferences
                    .participant_volumes
                    .entry(menu.user.clone())
                    .or_default();
                volume.muted = !volume.muted;
                self.apply_member_volumes();
                return;
            }
            MemberAction::ResetVolume => {
                self.preferences
                    .participant_volumes
                    .insert(menu.user.clone(), Default::default());
                self.member_volume
                    .update(cx, |slider, cx| slider.set_value(1., window, cx));
                self.apply_member_volumes();
                return;
            }
            MemberAction::Common => {
                menu.common_open = !menu.common_open;
                return;
            }
            MemberAction::Moderation => {
                menu.moderation_open = !menu.moderation_open;
                return;
            }
            _ => {}
        }
        let menu = self.member_menu.take().unwrap();
        self.queue_voice_hover(None, cx);
        let account_action = matches!(action, MemberAction::Suspend);
        if self.preview_mode && !account_action {
            #[cfg(debug_assertions)]
            let _ = std::fs::write(
                self.backend.directory.join("preview-member-action.json"),
                json!({"user":menu.user,"room":menu.room}).to_string(),
            );
            return;
        }
        let mutation = match action {
            MemberAction::Message => Some((Mutation::DirectMessage, Value::Null)),
            MemberAction::Poke => Some((Mutation::Poke, Value::Null)),
            MemberAction::Ignore(ignored) => Some((
                if ignored {
                    Mutation::Unignore
                } else {
                    Mutation::Ignore
                },
                Value::Null,
            )),
            MemberAction::Role(level) => Some((Mutation::Power, json!({"level":level}))),
            MemberAction::OpenRoom(room) => {
                self.select_room(room, window, cx);
                return;
            }
            MemberAction::KickVoice
            | MemberAction::Kick
            | MemberAction::Ban
            | MemberAction::Suspend => {
                let resume = self.admin_is_suspended(&menu.user);
                let form = match action {
                    MemberAction::KickVoice => FormKind::VoiceKick,
                    MemberAction::Kick => FormKind::Kick,
                    MemberAction::Ban => FormKind::Ban,
                    _ => FormKind::AdminAccount(if resume { "resume" } else { "suspend" }),
                };
                self.open_form(form, menu.user, window, cx);
                if let Some(overlay) = &mut self.overlay {
                    if !account_action {
                        overlay.room = menu.room;
                        // Nommée dans la phrase de confirmation.
                        overlay.data = json!({"name": menu.name});
                    }
                }
                return;
            }
            _ => None,
        };
        if let Some((kind, fields)) = mutation {
            let id = self.next_request();
            self.backend.dispatch(Action::Mutate {
                id,
                kind,
                room: menu.room,
                target: menu.user,
                fields,
            });
        }
    }

    /// La personne est dans le vocal de ce salon : déclaration Matrix
    /// (`m.call.member`) ou pair de la session LiveKit en cours, comme
    /// `targetInVoice` de Tauri. Le Kick et le volume n'ont de sens qu'alors.
    fn member_in_voice(&self, user: &str, room: &str) -> bool {
        let declared = self
            .rooms
            .iter()
            .find(|r| r.id == room && r.has_voice)
            .is_some_and(|r| self.voice_people(r).iter().any(|person| person.matrix_id == user));
        #[cfg(feature = "native-voice")]
        let connected = self.voice.connected
            && self.voice.room.as_deref() == Some(room)
            && self
                .voice
                .participants
                .iter()
                .any(|id| id == user || id.starts_with(&format!("{user}:")));
        #[cfg(not(feature = "native-voice"))]
        let connected = false;
        declared || connected
    }

    /// Ligne du menu : icône, libellé, élément à droite éventuel. Une
    /// couleur `danger` teinte l'icône et le libellé.
    #[allow(clippy::too_many_arguments)]
    fn member_menu_row(
        &self,
        id: &'static str,
        icon: IconName,
        label: impl Into<SharedString>,
        action: MemberAction,
        danger: Option<Hsla>,
        trailing: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.bare_control(id, UiAction::MemberMenu(action), cx)
            .hover(move |style| style.bg(p.highest))
            .relative()
            .w_full()
            .justify_start()
            .gap(px(10.))
            .min_h(px(34.))
            .px(px(10.))
            .rounded(px(8.))
            .text_size(px(13.))
            .text_color(danger.unwrap_or(p.text))
            .child(Icon::new(icon).size(px(16.)).text_color(danger.unwrap_or(p.outline)))
            .child(div().flex_1().min_w_0().child(label.into()))
            .children(trailing)
            .child(self.record_bounds(id))
    }

    /// Bouton rapide sous l'en-tête : une tuile, icône et libellé court.
    /// `active` (coupé, ignoré) la peint à l'accent ; l'infobulle donne le
    /// libellé complet.
    #[allow(clippy::too_many_arguments)]
    fn member_quick_action(
        &self,
        id: &'static str,
        icon: IconName,
        label: &str,
        action: MemberAction,
        active: bool,
        color: Option<Hsla>,
        tooltip: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let (fill, ink, hover) = if active {
            (p.accent, p.on_accent, self.hover_fill(p.accent))
        } else {
            (p.highest, color.unwrap_or(p.text), p.outline_variant)
        };
        self.bare_control(id, UiAction::MemberMenu(action), cx)
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(58.))
            .flex_col()
            .gap(px(5.))
            .rounded(px(10.))
            .bg(fill)
            .hover(move |style| style.bg(hover))
            .text_color(ink)
            .text_size(px(11.))
            .line_height(relative(1.2))
            .child(Icon::new(icon).size(px(16.)).text_color(ink))
            .child(
                div()
                    .max_w_full()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(label.to_owned()),
            )
            .when_some(tooltip, |tile, key| {
                tile.tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(t(key)).build(window, cx)
                })
            })
            .child(self.record_bounds(id))
    }

    /// Étiquette d'information sous le nom (en vocal, version du client).
    fn member_chip(&self, icon: IconName, label: String) -> Div {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .px(px(7.))
            .py(px(3.))
            .rounded(px(6.))
            .bg(p.highest)
            .text_size(px(11.))
            .text_color(p.muted)
            .child(Icon::new(icon).size(px(12.)).text_color(p.muted))
            .child(label)
    }

    /// Un des deux segments du rôle ; le rôle actuel est peint à l'accent
    /// et ne renvoie rien.
    fn member_role_segment(
        &self,
        id: &'static str,
        label: &str,
        level: i64,
        on: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let hover = if on { self.hover_fill(p.accent) } else { p.highest };
        let action = if on {
            UiAction::Noop
        } else {
            UiAction::MemberMenu(MemberAction::Role(level))
        };
        self.bare_control(id, action, cx)
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(28.))
            .rounded(px(7.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .when(on, |d| d.bg(p.accent))
            .text_color(if on { p.on_accent } else { p.muted })
            .hover(move |style| style.bg(hover))
            .child(label.to_owned())
            .child(self.record_bounds(id))
    }

    /// Menu d'un membre en carte de profil (maquette B) : bannière et avatar,
    /// nom et identifiant, boutons rapides (message, poke, coupure pour soi,
    /// ignorer et, en vocal avec les droits, Kick), volume, salons en commun,
    /// puis la modération dans un sous-menu qui s'ouvre à côté.
    pub(super) fn render_member_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const MENU_WIDTH: f32 = 300.;
        const SUBMENU_WIDTH: f32 = 236.;
        let Some(menu) = self.member_menu.clone() else {
            return div().into_any_element();
        };
        let p = self.palette;
        let own = menu.user == self.user_id();
        let volume = self
            .preferences
            .participant_volumes
            .get(&menu.user)
            .cloned()
            .unwrap_or_default();
        let power = menu.data["power"].as_i64().unwrap_or(0);
        let mine = menu.data["my_power"].as_i64().unwrap_or(0);
        let MemberRights {
            voice_kick: can_voice_kick,
            moderate: can_moderate,
            change_role: can_change_role,
        } = MemberRights::new(own, mine, power);
        let server_admin = !own && menu.data["server_admin"].as_bool() == Some(true);
        let suspended = server_admin && self.admin_is_suspended(&menu.user);
        let in_voice = self.member_in_voice(&menu.user, &menu.room);
        let online = self
            .details
            .get(&menu.room)
            .and_then(|d| d.membres.iter().find(|m| m.user_id == menu.user))
            .is_some_and(|m| matches!(m.presence.as_deref(), Some("online" | "unavailable")));
        // Volume proposé en vocal, ou quand un réglage existe déjà (Tauri).
        let listening = !own
            && (in_voice || self.preferences.participant_volumes.contains_key(&menu.user));
        let moderation = can_moderate || can_change_role || server_admin;
        let separator = || div().h(px(1.)).mx(px(10.)).my(px(4.)).bg(p.highest);

        // ── En-tête : bannière 3:1 exacte, comme l'éditeur de recadrage et
        // Tauri, ou un simple bandeau ; l'avatar la chevauche.
        let mut bandeau = div()
            .relative()
            .w_full()
            .flex_shrink_0()
            .overflow_hidden()
            .rounded_t(px(12.))
            .bg(p.highest);
        if let Some(banner) = menu.data["banner"].as_str() {
            bandeau = bandeau
                .child(self.record_bounds("member-menu-banner"))
                .child(self.watch_image(banner, 512))
                .children(self.images.get(banner).map(|image| {
                    // Hors du flux : la taille propre de l'image (1500×500)
                    // ne doit pas agrandir le bandeau.
                    // L'image suit l'arrondi du menu : le découpage du
                    // bandeau est rectangulaire.
                    img(image.clone())
                        .absolute()
                        .inset_0()
                        .size_full()
                        .rounded_t(px(12.))
                        .object_fit(ObjectFit::Cover)
                }));
            bandeau.style().aspect_ratio = Some(3.);
        } else {
            bandeau = bandeau.h(px(40.));
        }
        let (role_key, role_fill, role_ink) = if power >= 100 {
            ("contextMenu.roleAdmin", p.accent, p.on_accent)
        } else if power >= 50 {
            ("contextMenu.roleModerator", p.accent_container, p.on_accent_container)
        } else {
            ("contextMenu.roleUser", p.highest, p.muted)
        };
        let avatar = self.avatar_tile(menu.avatar.as_deref(), &menu.name, 56., true);
        let identity = div()
            .flex()
            .items_end()
            .justify_between()
            .px(px(14.))
            .mt(px(-28.))
            .child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .size(px(64.))
                    .p(px(4.))
                    .rounded_full()
                    .bg(p.high)
                    .child(avatar)
                    .when(online, |d| {
                        d.child(
                            div()
                                .absolute()
                                .right(px(4.))
                                .bottom(px(4.))
                                .size(px(14.))
                                .rounded_full()
                                .border_2()
                                .border_color(p.high)
                                .bg(p.green),
                        )
                    }),
            )
            .child(
                div()
                    .mb(px(6.))
                    .px(px(7.))
                    .py(px(3.))
                    .rounded(px(6.))
                    .bg(role_fill)
                    .text_color(role_ink)
                    .text_size(px(10.))
                    .font_weight(FontWeight::BOLD)
                    .child(t(role_key).to_uppercase()),
            );
        let mut chips = Vec::new();
        if in_voice {
            chips.push(self.member_chip(IconName::Headphone, t("gpui.memberMenu.inVoice").into()));
        }
        if let Some(version) = menu.data["version"]["version"]
            .as_str()
            .filter(|_| mine >= 100)
        {
            let label = match menu.data["version"]["os"]
                .as_str()
                .filter(|os| !os.is_empty() && *os != "?")
            {
                Some(os) => format!("Sion {version} · {os}"),
                None => format!("Sion {version}"),
            };
            chips.push(self.member_chip(IconName::Monitor, label));
        }
        let names = div()
            .px(px(14.))
            .pt(px(6.))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_ellipsis()
                    .child(menu.name.clone()),
            )
            .child(
                div()
                    .mt(px(1.))
                    .text_size(px(12.))
                    .text_color(p.outline)
                    .text_ellipsis()
                    .child(menu.user.clone()),
            )
            .when(!chips.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .mt(px(8.))
                        .children(chips),
                )
            });
        let mut card = div()
            .relative()
            .flex()
            .flex_col()
            .child(self.record_bounds("member-menu-content"))
            .child(bandeau)
            .child(identity)
            .child(names);

        if !own {
            // ── Boutons rapides ────────────────────────────────────────────
            let muted = volume.muted;
            let ignored = menu.data["ignored"].as_bool();
            let is_ignored = ignored == Some(true);
            let mut quick = div()
                .flex()
                .gap(px(6.))
                .px(px(12.))
                .pt(px(12.))
                .pb(px(8.))
                .child(self.member_quick_action(
                    "member-direct-message",
                    IconName::MessageCircle,
                    t("gpui.memberMenu.message"),
                    MemberAction::Message,
                    false,
                    None,
                    Some("gpui.privateMessage"),
                    cx,
                ))
                .child(self.member_quick_action(
                    "member-poke",
                    IconName::Zap,
                    "Poke",
                    MemberAction::Poke,
                    false,
                    None,
                    None,
                    cx,
                ))
                .child(self.member_quick_action(
                    "member-local-mute",
                    IconName::VolumeOff,
                    t(if muted {
                        "gpui.memberMenu.unmute"
                    } else {
                        "gpui.memberMenu.mute"
                    }),
                    MemberAction::LocalMute,
                    muted,
                    None,
                    Some(if muted {
                        "contextMenu.unmuteForMe"
                    } else {
                        "contextMenu.muteForMe"
                    }),
                    cx,
                ))
                .child(self.member_quick_action(
                    "member-ignore",
                    IconName::EyeOff,
                    t(if is_ignored {
                        "gpui.memberMenu.ignored"
                    } else {
                        "contextMenu.ignore"
                    }),
                    MemberAction::Ignore(is_ignored),
                    is_ignored,
                    None,
                    Some(if is_ignored {
                        "contextMenu.unignore"
                    } else {
                        "contextMenu.ignore"
                    }),
                    cx,
                ));
            // Sortir du vocal : en accès rapide, seulement quand la personne
            // y est et que les droits le permettent.
            if can_voice_kick && in_voice {
                quick = quick.child(self.member_quick_action(
                    "member-kick",
                    IconName::LogOut,
                    t("contextMenu.kickVoice"),
                    MemberAction::KickVoice,
                    false,
                    Some(p.orange),
                    Some("contextMenu.kickTitle"),
                    cx,
                ));
            }
            card = card.child(quick);

            // ── Volume, pour soi ──────────────────────────────────────────
            if listening {
                card = card.child(
                    div()
                        .mx(px(12.))
                        .mb(px(6.))
                        .px(px(10.))
                        .py(px(8.))
                        .rounded(px(10.))
                        .bg(p.card)
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(Icon::new(IconName::Volume2).size(px(16.)).text_color(p.outline))
                        .child(
                            div()
                                .id("member-volume-slider")
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .h(px(20.))
                                .capture_any_mouse_down(cx.listener(
                                    |this, event: &MouseDownEvent, window, cx| {
                                        if event.button == MouseButton::Left
                                            && event.click_count == 2
                                        {
                                            this.member_menu_action(
                                                MemberAction::ResetVolume,
                                                window,
                                                cx,
                                            );
                                            cx.stop_propagation();
                                            cx.notify();
                                        }
                                    },
                                ))
                                .child(self.record_bounds("member-volume-slider"))
                                .child(Slider::new(&self.member_volume).disabled(muted)),
                        )
                        .child(
                            div()
                                .w(px(44.))
                                .flex_shrink_0()
                                .flex()
                                .justify_end()
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(if muted {
                                    t("gpui.memberMenu.muted").to_owned()
                                } else {
                                    format!("{} %", (volume.volume * 100.).round())
                                }),
                        ),
                );
            }
        }

        // ── Salons en commun, puis l'entrée du sous-menu Modération ────────
        let mut rows = div().flex().flex_col().px(px(6.)).pb(px(6.));
        let mut has_rows = false;
        if let Some(common) = menu.data["common"]
            .as_array()
            .filter(|v| !v.is_empty() && !own)
        {
            rows = rows.child(self.member_menu_row(
                "member-common",
                IconName::Hash,
                t_args(
                    "contextMenu.mutualRooms",
                    &[("count", common.len().to_string())],
                ),
                MemberAction::Common,
                None,
                Some(
                    Icon::new(if menu.common_open {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDownThin
                    })
                    .size(px(16.))
                    .text_color(p.outline)
                    .into_any_element(),
                ),
                cx,
            ));
            if menu.common_open {
                let mut list = div()
                    .flex()
                    .flex_wrap()
                    .gap(px(5.))
                    .pl(px(36.))
                    .pr(px(10.))
                    .pt(px(2.))
                    .pb(px(8.));
                for room in common.iter().filter_map(Value::as_str) {
                    if let Some(room) = self.rooms.iter().find(|r| r.id == room) {
                        list = list.child(
                            self.control(
                                SharedString::from(format!("member-common-{}", room.id)),
                                UiAction::MemberMenu(MemberAction::OpenRoom(room.id.clone())),
                                cx,
                            )
                            .px(px(8.))
                            .py(px(3.))
                            .rounded(px(6.))
                            .bg(p.highest)
                            .text_size(px(12.))
                            .child(format!("# {}", room.name)),
                        );
                    }
                }
                rows = rows.child(list);
            }
            has_rows = true;
        }
        if moderation {
            rows = rows.child(
                self.member_menu_row(
                    "member-moderation",
                    IconName::Shield,
                    t("gpui.memberMenu.moderation"),
                    MemberAction::Moderation,
                    None,
                    Some(
                        Icon::new(IconName::ChevronRight)
                            .size(px(16.))
                            .text_color(p.outline)
                            .into_any_element(),
                    ),
                    cx,
                )
                .when(menu.moderation_open, |d| d.bg(p.highest)),
            );
            has_rows = true;
        }
        card = if has_rows {
            card.child(rows)
        } else {
            card.child(div().h(px(if own { 12. } else { 2. })))
        };

        // ── Sous-menu Modération ───────────────────────────────────────────
        let max_height = (f32::from(window.viewport_size().height) - 16.).max(80.);
        let submenu = if moderation && menu.moderation_open {
            let mut submenu = div()
                .id("member-moderation-menu")
                .relative()
                .w(px(SUBMENU_WIDTH))
                .max_h(px(max_height))
                .flex_shrink_0()
                .flex()
                .flex_col()
                .p(px(6.))
                .rounded(px(12.))
                .bg(p.high)
                .shadow_lg()
                .occlude()
                .child(self.record_bounds("member-moderation-menu"));
            let mut sections = 0;
            if can_moderate {
                submenu = submenu
                    .child(self.member_menu_row(
                        "member-kick-room",
                        IconName::UserX,
                        t("contextMenu.kickRoom"),
                        MemberAction::Kick,
                        None,
                        None,
                        cx,
                    ))
                    .child(self.member_menu_row(
                        "member-ban",
                        IconName::Ban,
                        t("contextMenu.ban"),
                        MemberAction::Ban,
                        Some(p.error),
                        None,
                        cx,
                    ));
                sections += 1;
            }
            if can_change_role {
                if sections > 0 {
                    submenu = submenu.child(separator());
                }
                submenu = submenu
                    .child(
                        div()
                            .px(px(10.))
                            .pt(px(6.))
                            .pb(px(6.))
                            .text_size(px(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.outline)
                            .child(t("contextMenu.changeRole").to_uppercase()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(2.))
                            .mx(px(6.))
                            .mb(px(4.))
                            .p(px(2.))
                            .rounded(px(9.))
                            .bg(p.card)
                            .child(self.member_role_segment(
                                "member-role-user",
                                t("contextMenu.roleUser"),
                                0,
                                power < 50,
                                cx,
                            ))
                            .child(self.member_role_segment(
                                "member-role-moderator",
                                t("contextMenu.roleModerator"),
                                50,
                                power >= 50,
                                cx,
                            )),
                    );
                sections += 1;
            }
            if server_admin {
                if sections > 0 {
                    submenu = submenu.child(separator());
                }
                let id = if suspended {
                    "member-resume"
                } else {
                    "member-suspend"
                };
                submenu = submenu.child(
                    self.bare_control(id, UiAction::MemberMenu(MemberAction::Suspend), cx)
                        .hover(move |style| style.bg(p.highest))
                        .relative()
                        .w_full()
                        .justify_start()
                        .items_start()
                        .gap(px(10.))
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(8.))
                        .text_color(p.error)
                        .child(
                            div().pt(px(2.)).child(
                                Icon::new(IconName::PauseCircle)
                                    .size(px(16.))
                                    .text_color(p.error),
                            ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().text_size(px(13.)).child(t(if suspended {
                                    "contextMenu.unsuspend"
                                } else {
                                    "contextMenu.suspend"
                                })))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.outline)
                                        .child(t("gpui.memberMenu.suspendHint")),
                                ),
                        )
                        .child(self.record_bounds(id)),
                );
            }
            Some(submenu)
        } else {
            None
        };

        // Placé d'après sa taille réelle (bannière, droits, version) : GPUI
        // le remonte ou le décale pour qu'il tienne dans la fenêtre.
        let menu_box = self.with_scrollbar(
            "member-menu",
            ScrollbarAxis::Vertical,
            div()
                .id("member-menu")
                .w(px(MENU_WIDTH))
                .max_h(px(max_height))
                .overflow_y_scroll()
                .rounded(px(12.))
                .bg(p.high)
                .shadow_lg()
                .occlude()
                .child(self.record_scroll_bounds("member-menu", (0., 0.)))
                .child(card),
        );
        // Le sous-menu s'ouvre à droite, aligné sur le bas du menu (son
        // entrée est la dernière ligne) ; à gauche s'il n'y a pas la place,
        // sans déplacer le menu.
        let flip = submenu.is_some()
            && f32::from(menu.position.x) + MENU_WIDTH + 4. + SUBMENU_WIDTH + 8.
                > f32::from(window.viewport_size().width);
        let position = if flip {
            point(menu.position.x - px(SUBMENU_WIDTH + 4.), menu.position.y)
        } else {
            menu.position
        };
        let layer = div()
            .flex()
            .items_end()
            .gap(px(4.))
            .when(flip, |d| d.flex_row_reverse())
            .capture_any_mouse_down(|event, _, cx| {
                if event.button == MouseButton::Right {
                    cx.stop_propagation();
                }
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.member_menu = None;
                this.queue_voice_hover(None, cx);
                cx.notify();
            }))
            .child(menu_box)
            .children(submenu);
        anchored()
            .position(position)
            .anchor(Anchor::TopLeft)
            .snap_to_window_with_margin(px(8.))
            .child(layer)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::MemberRights;

    fn rights(mine: i64, power: i64) -> (bool, bool, bool) {
        let r = MemberRights::new(false, mine, power);
        (r.voice_kick, r.moderate, r.change_role)
    }

    #[test]
    fn un_admin_sort_un_autre_admin_du_vocal_sans_pouvoir_l_expulser() {
        assert_eq!(rights(100, 100), (true, false, false));
        // Créateur d'un salon v12 : niveau infini, compté pour 100.
        assert_eq!(rights(100, i64::MAX), (true, false, false));
    }

    #[test]
    fn les_roles_restent_aux_admins_et_la_moderation_au_dessus_de_la_cible() {
        assert_eq!(rights(100, 0), (true, true, true));
        assert_eq!(rights(100, 50), (true, true, true));
        assert_eq!(rights(50, 0), (true, true, false));
        assert_eq!(rights(50, 50), (true, false, false));
        assert_eq!(rights(50, 100), (false, false, false));
        assert_eq!(rights(0, 0), (false, false, false));
        assert_eq!(MemberRights::new(true, 100, 0), MemberRights::new(false, 0, 0));
    }
}
