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
        });
        self.focus.focus(window, cx);
        cx.notify();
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

    fn member_menu_button(
        &self,
        id: &'static str,
        label: String,
        action: MemberAction,
        color: Hsla,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.control(id, UiAction::MemberMenu(action), cx)
            .relative()
            .w_full()
            .justify_start()
            .px(px(14.))
            .py(px(9.))
            .rounded(px(8.))
            .text_size(px(13.))
            .text_color(color)
            .child(label)
            .child(self.record_bounds(id))
    }

    pub(super) fn render_member_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
        let separator = || div().h(px(1.)).mx(px(14.)).my(px(4.)).bg(p.border);
        let mut content = div().flex().flex_col();
        if let Some(banner) = menu.data["banner"].as_str() {
            // 3:1 exact, comme l'éditeur de recadrage et Tauri : le bandeau
            // montre ce que son auteur a cadré, sans rognure supplémentaire.
            let mut bandeau = div()
                .relative()
                .w_full()
                .overflow_hidden()
                .rounded(px(8.))
                .child(self.record_bounds("member-menu-banner"))
                .child(self.watch_image(banner, 512))
                .children(self.images.get(banner).map(|image| {
                    // Hors du flux : la taille propre de l'image (1500×500)
                    // ne doit pas agrandir le bandeau.
                    img(image.clone())
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                }));
            bandeau.style().aspect_ratio = Some(3.);
            content = content.child(bandeau);
        }
        content = content.child(
            div()
                .px(px(14.))
                .pt(px(8.))
                .pb(px(4.))
                .flex()
                .items_center()
                .gap(px(6.))
                .child(self.avatar_tile(menu.avatar.as_deref(), &menu.name, 24., true))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .text_size(px(11.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(menu.name.clone()),
                )
                .when(power >= 50, |d| {
                    d.child(
                        div()
                            .px(px(5.))
                            .py(px(2.))
                            .rounded(px(5.))
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .text_size(px(9.))
                            .child(if power >= 100 { "ADMIN" } else { "MOD" }),
                    )
                }),
        );
        if let Some(version) = menu.data["version"]["version"]
            .as_str()
            .filter(|_| mine >= 100)
        {
            content = content.child(
                div()
                    .px(px(14.))
                    .py(px(8.))
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(div().pb(px(4.)).child(t("members.clientVersion")))
                    .child(format!(
                        "{version} · {}",
                        menu.data["version"]["os"].as_str().unwrap_or("")
                    )),
            );
        }
        if !own {
            content = content
                .child(
                    div()
                        .px(px(14.))
                        .py(px(8.))
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(t("contextMenu.volume"))
                                .child(if volume.muted {
                                    t("contextMenu.mutedForMe").to_owned()
                                } else {
                                    format!("{} %", (volume.volume * 100.).round())
                                }),
                        )
                        .child(
                            div()
                                .id("member-volume-slider")
                                .relative()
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
                                .child(Slider::new(&self.member_volume).disabled(volume.muted)),
                        ),
                )
                .child(
                    self.member_menu_button(
                        "member-local-mute",
                        if volume.muted {
                            t("contextMenu.unmuteForMe")
                        } else {
                            t("contextMenu.muteForMe")
                        }
                        .into(),
                        MemberAction::LocalMute,
                        p.text,
                        cx,
                    ),
                )
                .child(self.member_menu_button(
                    "member-direct-message",
                    t("gpui.privateMessage").into(),
                    MemberAction::Message,
                    p.text,
                    cx,
                ))
                .child(self.member_menu_button(
                    "member-poke",
                    "👉 Poke".into(),
                    MemberAction::Poke,
                    p.text,
                    cx,
                ));
            if let Some(common) = menu.data["common"].as_array().filter(|v| !v.is_empty()) {
                content = content.child(self.member_menu_button(
                    "member-common",
                    t_args(
                        "contextMenu.mutualRooms",
                        &[("count", common.len().to_string())],
                    ),
                    MemberAction::Common,
                    p.text,
                    cx,
                ));
                if menu.common_open {
                    for room in common.iter().filter_map(Value::as_str) {
                        if let Some(room) = self.rooms.iter().find(|r| r.id == room) {
                            content = content.child(
                                self.control(
                                    SharedString::from(format!("member-common-{}", room.id)),
                                    UiAction::MemberMenu(MemberAction::OpenRoom(room.id.clone())),
                                    cx,
                                )
                                .px(px(18.))
                                .py(px(7.))
                                .text_size(px(12.))
                                .child(room.name.clone()),
                            );
                        }
                    }
                }
            }
            if let Some(ignored) = menu.data["ignored"].as_bool() {
                content = content.child(
                    self.member_menu_button(
                        "member-ignore",
                        if ignored {
                            t("contextMenu.unignore")
                        } else {
                            t("contextMenu.ignore")
                        }
                        .into(),
                        MemberAction::Ignore(ignored),
                        p.text,
                        cx,
                    ),
                );
            }
        }
        if can_voice_kick || can_moderate {
            content = content.child(separator());
        }
        if can_voice_kick {
            content = content.child(self.member_menu_button(
                "member-kick",
                t("contextMenu.kickVoice").into(),
                MemberAction::KickVoice,
                rgb(0xffb454).into(),
                cx,
            ));
        }
        if can_moderate {
            content = content
                .child(self.member_menu_button(
                    "member-kick-room",
                    t("gpui.ui.kick_the_member").into(),
                    MemberAction::Kick,
                    p.text,
                    cx,
                ))
                .child(self.member_menu_button(
                    "member-ban",
                    t("contextMenu.ban").into(),
                    MemberAction::Ban,
                    p.error,
                    cx,
                ));
        }
        if can_change_role {
            content = content
                .child(separator())
                .child(
                    div()
                        .px(px(14.))
                        .py(px(8.))
                        .text_size(px(10.))
                        .text_color(p.outline)
                        .child(t("contextMenu.changeRole").to_uppercase()),
                )
                .child(self.member_menu_button(
                    "member-role-user",
                    t("contextMenu.roleUser").into(),
                    MemberAction::Role(0),
                    p.text,
                    cx,
                ))
                .child(self.member_menu_button(
                    "member-role-moderator",
                    t("contextMenu.roleModerator").into(),
                    MemberAction::Role(50),
                    p.text,
                    cx,
                ));
        }
        if !own && menu.data["server_admin"].as_bool() == Some(true) {
            let suspended = self.admin_is_suspended(&menu.user);
            content = content.child(separator()).child(
                self.member_menu_button(
                    if suspended {
                        "member-resume"
                    } else {
                        "member-suspend"
                    },
                    t(if suspended {
                        "contextMenu.unsuspend"
                    } else {
                        "contextMenu.suspend"
                    })
                    .into(),
                    MemberAction::Suspend,
                    p.error,
                    cx,
                ),
            );
        }
        let width = 240.;
        let left = f32::from(menu.position.x).clamp(
            8.,
            (f32::from(window.viewport_size().width) - width - 8.).max(8.),
        );
        let height = (if can_moderate {
            650_f32
        } else if own {
            100.
        } else {
            470.
        })
        .min(f32::from(window.viewport_size().height) - 16.);
        let top = f32::from(menu.position.y).clamp(
            8.,
            (f32::from(window.viewport_size().height) - height - 8.).max(8.),
        );
        self.with_scrollbar(
            "member-menu",
            ScrollbarAxis::Vertical,
            div()
                .id("member-menu")
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .max_h(px(
                    (f32::from(window.viewport_size().height) - top - 8.).max(80.)
                ))
                .overflow_y_scroll()
                .p(px(4.))
                .rounded(px(12.))
                .bg(p.high)
                .shadow_lg()
                .occlude()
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
                .child(self.record_bounds("member-menu"))
                .child(content),
        )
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
