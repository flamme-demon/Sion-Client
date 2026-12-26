use super::*;

pub(super) struct VoicePerson {
    /// Exact LiveKit identity of the line (`@user:server:DEVICE`) when the
    /// session is connected, otherwise the Matrix user id. Key of the probes,
    /// of the geometry and of the context: two devices of a same account have
    /// two lines, so two identities.
    pub(super) id: String,
    /// Matrix user id of the account: profile, roles, direct messages and
    /// moderation. Never the suffixed identity: a same account keeps a single
    /// conversation and a single profile.
    pub(super) matrix_id: String,
    /// Device declared in `m.call.member`, when the identity carries it.
    pub(super) device_id: Option<String>,
    /// Phone (android/ios): badge of the unfolded list and of the hover card.
    pub(super) mobile: bool,
    pub(super) name: String,
    pub(super) avatar: Option<String>,
    pub(super) speaking: bool,
    pub(super) muted: bool,
    pub(super) deafened: bool,
    /// Emoji of the soundboard/memeboard sound in progress at this participant.
    /// Read from `VoiceSnapshot::sound_badges`, only for the voice room where
    /// the session is really connected.
    pub(super) sound: Option<String>,
}

/// Displayed role of a voice participant (100 administrator, 50 moderator,
/// otherwise member). The role comes from the details of the room; a LiveKit
/// peer missing from the details stays "user" rather than being given an
/// invented right.
pub(super) fn voice_role_key(power_level: Option<i64>) -> &'static str {
    match power_level {
        Some(level) if level >= 100 => "admin",
        Some(level) if level >= 50 => "mod",
        _ => "user",
    }
}

/// Outside a call (or while joining), the aggregated Matrix list stays the
/// source: one line per account, its account state and its `mobileOnly`.
fn lignes_matrix(declarations: &[sion_matrix::UtilisateurVocal]) -> Vec<VoicePerson> {
    declarations
        .iter()
        .map(|person| VoicePerson {
            id: person.id.clone(),
            matrix_id: person.id.clone(),
            device_id: None,
            mobile: person.mobile_only,
            name: person.name.clone(),
            avatar: person.avatar_url.clone(),
            speaking: person.speaking,
            muted: person.muted,
            deafened: person.deafened,
            sound: None,
        })
        .collect()
}

/// Completes the Matrix list with the peers present in LiveKit: in the call,
/// the SFU is authoritative. A participant whose `call.member` declaration is
/// invalidated by a witness (client that does not repair itself) is therefore
/// displayed all the same: the LiveKit token is only given to the members of
/// the room. Name and avatar come from the member of the room, falling back to
/// the local part of the identifier. The deduplication is on the EXACT
/// identity: the computer and the phone of a same account are two participants
/// of the SFU and keep two lines.
fn ajouter_pairs_livekit(
    people: &mut Vec<VoicePerson>,
    livekit_identities: &[String],
    membre: impl Fn(&str) -> (Option<String>, Option<String>),
) {
    for identity in livekit_identities {
        let id = crate::voice::matrix_user_id_of(identity);
        if people.iter().any(|person| person.id == *identity) {
            continue;
        }
        let (nom, avatar) = membre(id);
        let name = nom.filter(|nom| !nom.trim().is_empty()).unwrap_or_else(|| {
            id.strip_prefix('@')
                .and_then(|reste| reste.split(':').next())
                .filter(|local| !local.is_empty())
                .unwrap_or(id)
                .to_owned()
        });
        people.push(VoicePerson {
            id: identity.clone(),
            matrix_id: id.to_owned(),
            // Resolved from the declarations of the room (`appareil_declare`):
            // a raw "last segment" would take the TLD of a homeserver
            // (`@a:sion.test`) for a device identifier.
            device_id: None,
            mobile: false,
            name,
            avatar,
            speaking: false,
            muted: false,
            deafened: false,
            sound: None,
        });
    }
}

/// User and device of a LiveKit identity, resolved from the declarations of the
/// room. The longest prefix wins: `@a:hs.fr` must not be read as `@a:hs` +
/// device `fr:DEV`. An identity without a suffix gives the user and `None`,
/// never an invented device.
///
/// A suffix is only kept when it is really declared in `user.devices`: without
/// this guard, `@alice:hs:8448` (host with a port, or legacy identity of
/// `@alice:hs:8448`) would be read as the device `8448` of another account
/// `@alice:hs`. An exact match of the identity stays direct.
fn appareil_declare<'a>(
    identity: &str,
    declarations: &'a [sion_matrix::UtilisateurVocal],
) -> Option<(&'a sion_matrix::UtilisateurVocal, Option<String>)> {
    declarations
        .iter()
        .filter_map(|user| {
            if identity == user.id {
                return Some((user, None));
            }
            identity
                .strip_prefix(user.id.as_str())
                .and_then(|reste| reste.strip_prefix(':'))
                .filter(|appareil| {
                    !appareil.is_empty()
                        && user.devices.iter().any(|device| device.id == *appareil)
                })
                .map(|appareil| (user, Some(appareil.to_owned())))
        })
        .max_by_key(|(user, _)| user.id.len())
}

/// Lines of a connected call: one per exact LiveKit identity, filtered by the
/// Matrix membership of the room, which keeps a shared SFU from showing the
/// participants of another room. Each device takes its own mute/AFK/mobile
/// state from its declaration; an unknown device never receives the mute state
/// of another one. A single local one: the exact identity of this device.
fn lignes_connectees(
    declarations: &[sion_matrix::UtilisateurVocal],
    livekit: &[String],
    local_identity: Option<&str>,
    local_user: &str,
    local_name: &str,
    local_avatar: Option<&str>,
    salon: &str,
    temoins: &[crate::call_witness::TemoinLocal],
    membre: impl Fn(&str) -> (Option<String>, Option<String>),
) -> Vec<VoicePerson> {
    // A peer is only kept on a proof of THIS room: its declaration
    // (`call.member`) or a local witness. No fallback to `matrix_user_id_of`
    // for an ambiguous identity: it truncates a host with a port
    // (`@alice:hs:8448` → `@alice:hs`) and would accept another account. A peer
    // whose declaration was invalidated by a witness disappears from
    // `room.voice_users`; the SFU still sees it and the witness of THIS room
    // proves that it was there. This is the only exception to the membership
    // filter: a participant of another room (shared SFU) has neither a
    // declaration nor a witness here and stays hidden.
    let temoin_ici = |identity: &str| {
        temoins.iter().any(|temoin| {
            // The witness already carries (user, device): rebuild the exact
            // identity instead of cutting an ambiguous text again.
            temoin.salon == salon
                && identity == format!("{}:{}", temoin.user_id, temoin.device_id)
        })
    };
    let participants: Vec<String> = livekit
        .iter()
        .filter(|identity| {
            // Exact, or suffix of a device REALLY declared, otherwise the
            // ambiguous match is refused; the exact witness of the room stays
            // the way to recover it.
            appareil_declare(identity.as_str(), declarations).is_some()
                || temoin_ici(identity.as_str())
        })
        .cloned()
        .collect();
    let mut people = Vec::new();
    ajouter_pairs_livekit(&mut people, &participants, &membre);
    for person in &mut people {
        let Some((declaration, appareil)) = appareil_declare(&person.id, declarations) else {
            // Peer restored by a witness only: its account and its device come
            // from the exact witness, never from a truncation.
            if let Some(temoin) = temoins.iter().find(|temoin| {
                temoin.salon == salon
                    && person.id == format!("{}:{}", temoin.user_id, temoin.device_id)
            }) {
                person.matrix_id = temoin.user_id.clone();
                person.device_id = Some(temoin.device_id.clone());
            }
            continue;
        };
        person.matrix_id = declaration.id.clone();
        person.device_id = appareil;
        if !declaration.name.trim().is_empty() {
            person.name = declaration.name.clone();
        }
        if declaration.avatar_url.is_some() {
            person.avatar = declaration.avatar_url.clone();
        }
        match person.device_id.as_deref() {
            Some(device) => {
                if let Some(appareil) = declaration
                    .devices
                    .iter()
                    .find(|appareil| appareil.id == device)
                {
                    person.muted = appareil.muted;
                    person.deafened = appareil.deafened;
                    person.mobile = appareil.mobile;
                }
                // Device missing from the declarations: no guarantee on the
                // mute state, and above all not that of another device of the
                // account.
            }
            // Older identity without a suffix: it describes the account, so its
            // aggregated state is the right one.
            None => {
                person.muted = declaration.muted;
                person.deafened = declaration.deafened;
                person.mobile = declaration.mobile_only;
            }
        }
    }
    let local_row = local_identity.unwrap_or(local_user);
    if let Some(person) = people.iter_mut().find(|person| person.id == local_row) {
        person.matrix_id = local_user.to_owned();
    } else if local_identity.is_some()
        || !people.iter().any(|person| person.matrix_id == local_user)
    {
        people.push(VoicePerson {
            id: local_row.to_owned(),
            matrix_id: local_user.to_owned(),
            device_id: appareil_declare(local_row, declarations)
                .and_then(|(_user, appareil)| appareil),
            mobile: false,
            name: local_name.to_owned(),
            avatar: local_avatar.map(str::to_owned),
            speaking: false,
            muted: false,
            deafened: false,
            sound: None,
        });
    }
    people
}

/// A line of the rail: the rule of `SionApp::sidebar_rooms`, pure so that it
/// can be tested without the application. A transcription session room never
/// enters it (neither in Home nor in the direct messages). Nor does the
/// administration room, even when stored in the active space: it opens from the
/// Administration window.
///
/// Without an active space, this is Home: only the rooms stored in no joined
/// space (`rattaches`), not all the rooms of the account.
pub(super) fn visible_dans_sidebar(
    salon: &Salon,
    space: Option<&Salon>,
    dm: bool,
    admin: Option<&str>,
    rattaches: &HashSet<&str>,
) -> bool {
    if super::salon_masque(salon) || admin == Some(salon.id.as_str()) {
        return false;
    }
    if dm {
        salon.is_dm && !salon.is_space
    } else {
        // Same rule as the sum of the unread counts per space
        // (`unread::compter`): the badge of a space is the sum of the badges of
        // these lines, nothing else.
        match space {
            Some(space) => {
                super::unread::compte_dans_espace(salon)
                    && space.space_children.contains(&salon.id)
            }
            None => super::unread::hors_espace(salon, rattaches),
        }
    }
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
    /// The administration room elected by the core, without a condition on the
    /// rights: it is this room that the unread counts, the alerts and the
    /// sounds ignore.
    pub(super) fn admin_salon(&self) -> Option<&str> {
        self.server_navigation
            .as_ref()
            .and_then(|n| n.salon.as_deref())
    }
    pub(super) fn admin_control(
        &self,
        id: &'static str,
        size: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let selected = self.admin.open;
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
            .children(self.admin_badge(id))
    }
    /// Does Home have at least one room? Without a room outside any space, its
    /// button does not appear.
    pub(super) fn has_home_rooms(&self) -> bool {
        let rattaches = super::unread::rattaches(&self.rooms);
        let admin = self.admin_room();
        self.rooms
            .iter()
            .any(|r| visible_dans_sidebar(r, None, false, admin, &rattaches))
    }
    /// Without an active space, this is Home. When it is empty, go to the first
    /// joined space (except `except`, the space being left) rather than show an
    /// empty list. True when the active space changed.
    pub(super) fn leave_empty_home(&mut self, except: Option<&str>) -> bool {
        if self.preferences.active_space.is_some() || self.has_home_rooms() {
            return false;
        }
        let Some(space) = self
            .rooms
            .iter()
            .find(|r| r.is_space && r.membership == "join" && Some(r.id.as_str()) != except)
            .map(|r| r.id.clone())
        else {
            return false;
        };
        self.preferences.active_space = Some(space);
        self.sync_admin_scope();
        true
    }
    pub(super) fn sidebar_rooms(&self) -> Vec<Salon> {
        let dm = self.preferences.active_space.as_deref() == Some("@dm");
        let space = self
            .rooms
            .iter()
            .find(|r| Some(&r.id) == self.preferences.active_space.as_ref());
        let admin = self.admin_room();
        let rattaches = super::unread::rattaches(&self.rooms);
        let mut rooms: Vec<_> = self
            .rooms
            .iter()
            .filter(|r| visible_dans_sidebar(r, space, dm, admin, &rattaches))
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
        self.voice_avatar_scoped(person, size, "voice")
    }

    /// Bare tile: avatar, opacity and ring, without a badge. The badges live in
    /// [`Self::voice_avatar_badges`], so that a stack can paint them after all
    /// its avatars without `deferred` (which would go over the dialogs and the
    /// picture viewer).
    fn voice_avatar_tile(&mut self, person: &VoicePerson, size: f32) -> Div {
        let p = self.palette;
        let avatar = self.avatar_tile(person.avatar.as_deref(), &person.name, size, true);
        let mut tile = div().relative().size(px(size)).flex_shrink_0().child(
            div()
                .size_full()
                .opacity(if person.deafened { 0.55 } else { 1. })
                .child(avatar)
                .child(self.record_bounds(&format!("voice-avatar-{}", person.id))),
        );
        // Ring: the yellow of the sound wins over the green of the speaker,
        // even when muted or AFK.
        let ring = if person.sound.is_some() {
            Some(p.yellow)
        } else if person.speaking && !person.muted && !person.deafened {
            Some(p.green)
        } else {
            None
        };
        if let Some(color) = ring {
            tile = tile.child(
                div()
                    .absolute()
                    .left(px(-2.))
                    .top(px(-2.))
                    .size(px(size + 4.))
                    .rounded_full()
                    .border_2()
                    .border_color(color),
            );
        }
        tile
    }
    /// Badges of a voice avatar, in a box of the size of the tile. No click
    /// probe, no listener: the layer only paints and leaves the clicks to the
    /// control that carries it.
    fn voice_avatar_badges(&mut self, person: &VoicePerson, size: f32, scope: &str) -> AnyElement {
        let p = self.palette;
        let mut box_ = div().relative().size(px(size)).flex_shrink_0();
        // Emoji badge: 60 % of the avatar, overflowing by a quarter at the
        // bottom right (20 px rail → 12 px at −4). The sound replaces the
        // microphone/AFK badge: `sound > afk > muted`.
        if person.sound.is_some() || self.preview_mode {
            let badge = (size * 0.6).round().max(12.);
            let offset = -(badge * 0.25).round().max(4.);
            let mut slot = div()
                .absolute()
                .right(px(offset))
                .bottom(px(offset))
                .size(px(badge));
            if let Some(emoji) = person.sound.clone() {
                slot = slot.child(
                    div()
                        .size_full()
                        .rounded_full()
                        .bg(p.surface)
                        .border(px(1.5))
                        .border_color(p.yellow)
                        .shadow(vec![BoxShadow {
                            color: gpui::hsla(0., 0., 0., 0.35),
                            offset: point(px(0.), px(1.)),
                            blur_radius: px(4.),
                            spread_radius: px(0.),
                        inset: false,
                        }])
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px((badge * 0.7).round()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(emoji),
                );
            }
            // The slot stays painted in preview mode without a sound: it gives
            // the harness a stable rectangle, transparent, so without showing
            // anything.
            box_ =
                box_.child(slot.child(self.record_bounds(&format!("{scope}-badge-{}", person.id))));
        }
        if person.sound.is_none() && (person.deafened || person.muted) {
            box_ = box_.child(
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
        box_.into_any_element()
    }
    /// Same avatar, with a badge probe of its own surface: a compact stack and
    /// the hover card paint the same people, and a shared `voice-badge-*` key
    /// would measure the pixel of the wrong one. Without a neighbour to cover,
    /// the badges follow the tile in the tree: no `deferred`, so no badge above
    /// the windows.
    pub(super) fn voice_avatar_scoped(
        &mut self,
        person: &VoicePerson,
        size: f32,
        scope: &str,
    ) -> AnyElement {
        let badges = self.voice_avatar_badges(person, size, scope);
        self.voice_avatar_tile(person, size)
            .child(div().absolute().inset_0().child(badges))
            .into_any_element()
    }
    /// Stack of voice avatars: up to three bare tiles, then, as the last child
    /// (so painted after them), an absolute layer that carries the badges of
    /// all the tiles. Without it, the next avatar would cover the badge of the
    /// previous one. The layer copies the row exactly (same sizes, same
    /// overlaps, invisible copy of the "+N" pill) so that the centring matches;
    /// it adds neither an id nor a listener, the clicks go through.
    pub(super) fn voice_avatar_stack(
        &mut self,
        people: &[VoicePerson],
        size: f32,
        scope: &str,
        centered: bool,
    ) -> AnyElement {
        let shown = people.len().min(3);
        let extra = people.len().saturating_sub(shown);
        let mut row = div().relative().flex().items_center();
        if centered {
            row = row.justify_center();
        }
        for (index, person) in people.iter().take(shown).enumerate() {
            row = row.child(
                div()
                    .size(px(size))
                    .flex_shrink_0()
                    .when(index > 0, |d| d.ml(px(-7.)))
                    .child(self.voice_avatar_tile(person, size)),
            );
        }
        if extra > 0 {
            row = row.child(self.voice_overflow(extra));
        }
        let mut badges = div().absolute().inset_0().flex().items_center();
        if centered {
            badges = badges.justify_center();
        }
        for (index, person) in people.iter().take(shown).enumerate() {
            let layer = self.voice_avatar_badges(person, size, scope);
            badges = badges.child(
                div()
                    .size(px(size))
                    .flex_shrink_0()
                    .when(index > 0, |d| d.ml(px(-7.)))
                    .child(layer),
            );
        }
        if extra > 0 {
            // Invisible copy: same width, same offset, so the centring of the
            // badge layer stays identical to that of the row.
            badges = badges.child(
                div()
                    .flex()
                    .items_center()
                    .opacity(0.)
                    .child(self.voice_overflow(extra)),
            );
        }
        row.child(badges).into_any_element()
    }
    /// "+N" badge that closes a stack of three voice avatars: same height as
    /// the avatars, identical overlap.
    pub(super) fn voice_overflow(&self, extra: usize) -> AnyElement {
        let p = self.palette;
        div()
            .h(px(20.))
            .min_w(px(20.))
            .px(px(3.))
            .ml(px(-7.))
            .flex_shrink_0()
            .rounded_full()
            .border_2()
            .border_color(p.surface)
            .bg(p.highest)
            .text_color(p.muted)
            .text_size(px(9.))
            .font_weight(FontWeight::BOLD)
            .flex()
            .items_center()
            .justify_center()
            .child(format!("+{extra}"))
            .into_any_element()
    }
    pub(super) fn voice_people(&self, room: &Salon) -> Vec<VoicePerson> {
        // Matrix call.member describes every room, including calls we have
        // not joined. A shared SFU's remote participant list cannot do that.
        let mut people = lignes_matrix(&room.voice_users);
        // Witness of a leave that was not published (403, network): the ghost
        // is set aside locally. As soon as LiveKit is connected to this room,
        // its list is authoritative and the cache has nobody left to hide.
        let connecte_ici = {
            self.voice.room.as_ref() == Some(&room.id) && self.voice.connected
        };
        if !connecte_ici {
            let temoins = crate::call_witness::pour_salon(
                &self.preferences.call_witnesses,
                &room.id,
                self.user_id(),
            );
            if !temoins.is_empty() {
                people.retain(|person| {
                    let appareils: Vec<(String, i64)> = room
                        .voice_users
                        .iter()
                        .find(|u| u.id == person.id)
                        .map(|u| {
                            u.devices
                                .iter()
                                .map(|d| (d.id.clone(), d.origin_server_ts))
                                .collect()
                        })
                        .unwrap_or_default();
                    !crate::call_witness::est_fantome(&person.id, &appareils, &temoins)
                });
            }
        }
        if self.voice.room.as_ref() == Some(&room.id) {
            // A ghost declaration or a peer without a declaration: one line in
            // the log, deduplicated by the module (rendered at each frame).
            if self.voice.connected {
                let matrix: Vec<String> = room.voice_users.iter().map(|u| u.id.clone()).collect();
                crate::call_witness::journaliser_ecart(
                    &room.id,
                    &matrix,
                    &self.voice.participants,
                    self.user_id(),
                );
            }
            if self.voice.connected {
                // The Matrix call.member survives until its TTL (~1 h): as soon
                // as LiveKit is connected, its list of peers is authoritative,
                // by EXACT identity: three devices of an account make three
                // lines. The Matrix membership of the room stays the filter
                // (SFU shared between rooms).
                let details = self.details.get(&room.id);
                let local_name = self
                    .profile_name
                    .clone()
                    .unwrap_or_else(|| self.user_id().to_owned());
                people = lignes_connectees(
                    &room.voice_users,
                    &self.voice.participants,
                    self.voice.local_identity.as_deref(),
                    self.user_id(),
                    &local_name,
                    self.profile_avatar.as_deref(),
                    &room.id,
                    &self.preferences.call_witnesses,
                    |id| {
                        details
                            .and_then(|details| {
                                details.membres.iter().find(|membre| membre.user_id == id)
                            })
                            .map(|membre| {
                                (Some(membre.display_name.clone()), membre.avatar_url.clone())
                            })
                            .unwrap_or((None, None))
                    },
                );
            }
            // In the call, the states are those of the IDENTITY of the line: a
            // device takes neither the aggregated mute state of the account nor
            // that of another device. Outside a call (joining), the aggregated
            // Matrix projection keeps the comparison by reduced id.
            let exact_rows = self.voice.connected;
            for person in &mut people {
                person.speaking = if exact_rows {
                    self.voice.speakers.iter().any(|identity| identity == &person.id)
                } else {
                    self.voice.speakers.iter().any(|identity| {
                        identity == &person.id
                            || identity.starts_with(&format!("{}:", person.id))
                    })
                };
                // AFK announced live (`sion-afk`): badge and speech cut, never
                // the video. The Matrix state stays the base (it survives
                // missed packets); LiveKit refreshes it within 30 s.
                person.deafened = person.deafened
                    || if exact_rows {
                        self.voice.afk.iter().any(|identity| identity == &person.id)
                    } else {
                        self.voice.afk.iter().any(|id| {
                            id == &person.id || id.starts_with(&format!("{}:", person.id))
                        })
                    };
                // Playback badge: only when really in this room. In a call the
                // badge is that of the exact device; outside a call the reduced
                // id accepts a suffixed identity.
                person.sound = if connecte_ici {
                    if exact_rows {
                        self.voice
                            .sound_emoji_exact(&person.id)
                            .map(str::to_owned)
                    } else {
                        self.voice.sound_emoji(&person.matrix_id).map(str::to_owned)
                    }
                } else {
                    None
                };
                let local_row = self
                    .voice
                    .local_identity
                    .as_deref()
                    .unwrap_or(self.user_id());
                if person.id == local_row && person.matrix_id == self.user_id() {
                    person.speaking =
                        self.voice.local_speaking && !self.voice.muted && !self.voice.deafened;
                    person.muted = self.voice.muted;
                    person.deafened = self.voice.deafened;
                }
            }
            // Joining in progress: the Matrix projection does not have the
            // exact identity yet, keep the older local line.
            if !self.voice.connected && !people.iter().any(|p| p.id == self.user_id()) {
                people.push(VoicePerson {
                    id: self.user_id().into(),
                    matrix_id: self.user_id().into(),
                    device_id: None,
                    mobile: false,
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
                    sound: if connecte_ici {
                        self.voice
                            .sound_emoji(self.user_id())
                            .map(str::to_owned)
                    } else {
                        None
                    },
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
            // Same avatar as the rail and the hover card: yellow ring of the
            // sound (which wins over the green) and emoji badge.
            let tile = self.voice_avatar(person, 24.);
            let mut row = self
                .control(
                    SharedString::from(format!("voice-person-{}-{}", room.id, person.id)),
                    // Account actions: the Matrix user id, never the suffixed
                    // identity of a device: same profile, same direct message.
                    if person.matrix_id == self.user_id() {
                        UiAction::Page(Page::Profile)
                    } else {
                        UiAction::Mutate(
                            Mutation::DirectMessage,
                            person.matrix_id.clone(),
                            Value::Null,
                        )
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
            // Phone, then crown/shield of the role, before microphone and AFK.
            // The role is read from the details of the room, the only source of
            // levels that the list has. `mobile` is the device of THIS line,
            // not the `mobileOnly` of the account: the computer of an account
            // also present on a phone does not carry the icon.
            if person.mobile {
                row = row.child(
                    div()
                        .relative()
                        .child(
                            Icon::new(IconName::Smartphone)
                                .size(px(11.))
                                .text_color(p.outline),
                        )
                        .child(self.record_bounds(&format!("voice-mobile-{}", person.id))),
                );
            }
            let role = voice_role_key(
                self.details
                    .get(&room.id)
                    .and_then(|details| {
                        details
                            .membres
                            .iter()
                            .find(|membre| membre.user_id == person.matrix_id)
                    })
                    .map(|membre| membre.power_level),
            );
            if role != "user" {
                row = row.child(
                    Icon::new(if role == "admin" {
                        IconName::Crown
                    } else {
                        IconName::Shield
                    })
                    .size(px(12.))
                    .text_color(if role == "admin" {
                        p.accent
                    } else {
                        p.on_accent_container
                    }),
                );
            }
            row = self.voice_marks(row, person.muted, person.deafened, &person.id, "voice");
            let (user, name, avatar, room_id) = (
                person.matrix_id.clone(),
                person.name.clone(),
                person.avatar.clone(),
                room.id.clone(),
            );
            row = row.child(self.record_bounds(&format!(
                "voice-row-{}-{}",
                room.id, person.id
            )));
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

    /// Start with a saved session: nothing to type, the session opens. The form
    /// only appears when the resumption fails.
    pub(super) fn render_session_opening(&self) -> AnyElement {
        let p = self.palette;
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_4()
            .child(
                div()
                    .size(px(72.))
                    .rounded(px(24.))
                    .bg(p.high)
                    .text_color(p.text)
                    .text_size(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_weight(FontWeight::BOLD)
                    .child("S")
                    .with_animation(
                        "session-opening-logo",
                        Animation::new(Duration::from_millis(1400)).repeat(),
                        |logo, delta| {
                            let wave = if delta < 0.5 { delta * 2. } else { 2. - delta * 2. };
                            logo.opacity(0.55 + 0.45 * ease_in_out(wave))
                        },
                    ),
            )
            .child(self.heading("Sion"))
            .child(self.caption(t("gpui.ui.opening_your_session")))
            .child(self.record_bounds("session-opening"))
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
        // Neither direct messages nor a space: Home, the rooms stored in no
        // space.
        let home = !dm && space.is_none();
        let title = if dm {
            t("channels.directMessages").into()
        } else {
            space
                .as_ref()
                .map(|r| r.name.clone())
                .unwrap_or_else(|| t("gpui.home.title").into())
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
            t("gpui.home.subtitle").into()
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
                        if home {
                            return Icon::new(IconName::House).size(px(22.)).into_any_element();
                        }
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
        let add_row = |d: Stateful<Div>| {
            d.w_full()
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
        };
        if !dm && space.is_some() {
            list = list.child(
                self.control(
                    "browse-channels",
                    UiAction::SpaceBrowse(
                        self.preferences.active_space.clone().unwrap_or_default(),
                    ),
                    cx,
                )
                .map(add_row)
                .child(t("spaces.browseRooms")),
            );
        } else if home {
            // Home has no space to browse: its "+" opens Discover (public
            // directory, link, alias), which is where the rooms stored nowhere
            // come from.
            list = list.child(
                self.control("home-discover", UiAction::Page(Page::Discover), cx)
                    .relative()
                    .child(self.record_bounds("home-discover"))
                .map(add_row)
                    .child(t("gpui.ui.discover_channels")),
            );
        }
        let rooms = self.sidebar_rooms();
        let unread = self.unread();
        for room in rooms {
            let people = self.voice_people(&room);
            let connected = {
                self.voice.room.as_ref() == Some(&room.id)
            };
            let expanded = connected || self.expanded_voice_rooms.contains(&room.id);
            let icon = self.channel_icon(&room, false, true);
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
            // Unread counter: the badge comes before the controls of the room,
            // aligned to the right.
            let pending = unread.room(&room.id);
            if pending > 0 {
                let label: SharedString = if pending > 99 {
                    "99+".into()
                } else {
                    pending.to_string().into()
                };
                row = row.child(
                    div()
                        .min_w(px(18.))
                        .h(px(18.))
                        .px(px(5.))
                        .rounded_full()
                        .bg(p.error)
                        .text_color(p.on_error)
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(label),
                );
            }
            // Requests to join to handle (moderators only): the badge opens the
            // Access tab of the room.
            if room.knock_requests > 0 {
                let id = room.id.clone();
                let key = format!("knock-badge-{}", room.id);
                let count = room.knock_requests;
                row = row.child(
                    div()
                        .id(SharedString::from(key.clone()))
                        .relative()
                        .h(px(18.))
                        .px(px(5.))
                        .gap(px(3.))
                        .rounded_full()
                        .bg(p.accent_container)
                        .text_color(p.accent)
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .child(Icon::new(IconName::Users).size(px(10.)))
                        .child(count.to_string())
                        .child(self.record_bounds(&key))
                        .tooltip(knock_tooltip(count))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_room_dialog(
                                id.clone(),
                                room_settings::RoomTab::Access,
                                window,
                                cx,
                            );
                        })),
                );
            }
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
                    .child(t("common.join")),
                );
            } else if room.has_voice {
                if !people.is_empty() {
                    let avatars = self.voice_avatar_stack(&people, 20., "voice", false);
                    row = row.child(avatars);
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
            // Right click: the menu of the room, as on the spaces. Opened at
            // the root level: a menu in the column would be cropped.
            let menu_room = room.id.clone();
            row = row.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.open_room_menu(menu_room.clone(), event.position, cx);
                    cx.stop_propagation();
                }),
            );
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
            // No bar: the list scrolls with the wheel and the touchpad, but a
            // track at the edge of the card reads as a defect. The modules of
            // the right rail keep theirs.
            .child(list.track_scroll(&self.scroll_handle("channels")))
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
            self.voice
                .room
                .as_ref()
                .and_then(|id| self.rooms.iter().find(|r| &r.id == id))
                .map(|r| r.name.clone())
                .unwrap_or_else(|| t("server.online").into())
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
        {
            if self.voice.reprise.is_none() {
                controls = controls
                    .child(if self.voice.muted {
                        self.bare_control("profile-mute", UiAction::Mute, cx)
                            .p(px(8.))
                            .bg(p.error.opacity(0.15))
                            .text_color(p.error)
                            .hover(|style| style.bg(p.error.opacity(0.25)))
                            .child(Icon::new(IconName::MicOff).size(px(IconName::MicOff.pixels())))
                    } else {
                        self.icon_control("profile-mute", IconName::Mic, UiAction::Mute, cx)
                    })
                    .child(if self.voice.deafened {
                        self.bare_control("profile-deafen", UiAction::Deafen, cx)
                            .p(px(8.))
                            .bg(p.error.opacity(0.15))
                            .text_color(p.error)
                            .hover(|style| style.bg(p.error.opacity(0.25)))
                            .child(
                                Icon::new(IconName::HeadphoneOff)
                                    .size(px(IconName::HeadphoneOff.pixels())),
                            )
                    } else {
                        self.icon_control(
                            "profile-deafen",
                            IconName::Headphone,
                            UiAction::Deafen,
                            cx,
                        )
                    });
            }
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
        if self.voice.room.is_some() && self.voice.reprise.is_none() {
            controls = controls.child(div().flex_1()).child(
                self.bare_control("hangup", UiAction::LeaveVoice, cx)
                    .p(px(8.))
                    .bg(p.error.opacity(0.22))
                    .text_color(p.error)
                    .hover(|style| style.bg(p.error.opacity(0.32)))
                    .child(Icon::new(IconName::PhoneOff).size(px(IconName::PhoneOff.pixels()))),
            );
        }
        // Voice block replaced by the resumption card when a session is being
        // recovered; empty otherwise.
        let carte = self.render_reconnexion_card(compact, cx);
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
            .child(carte)
            .into_any_element()
    }
}

// Test module without `use super::*` on purpose: the GPUI prelude provides a
// `#[test]` that breaks that of the standard library.
#[cfg(test)]
mod tests {
    use super::{
        VoicePerson, ajouter_pairs_livekit, lignes_connectees, lignes_matrix, voice_role_key,
        visible_dans_sidebar,
    };
    use std::collections::HashSet;

    fn ids(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    fn appareil(
        id: &str,
        muted: bool,
        deafened: bool,
        mobile: bool,
    ) -> sion_matrix::AppareilVocal {
        sion_matrix::AppareilVocal {
            id: id.into(),
            muted,
            deafened,
            mobile,
            membership_ts: 0,
            origin_server_ts: 0,
        }
    }

    fn declaration(
        id: &str,
        name: &str,
        muted: bool,
        deafened: bool,
        mobile_only: bool,
        devices: Vec<sion_matrix::AppareilVocal>,
    ) -> sion_matrix::UtilisateurVocal {
        sion_matrix::UtilisateurVocal {
            id: id.into(),
            name: name.into(),
            role: "user",
            avatar_url: None,
            speaking: false,
            muted,
            deafened,
            devices,
            mobile_only,
        }
    }

    fn temoin(salon: &str, user_id: &str, device_id: &str) -> crate::call_witness::TemoinLocal {
        crate::call_witness::TemoinLocal {
            salon: salon.into(),
            state_key: format!("_{user_id}_{device_id}_m.call"),
            user_id: user_id.into(),
            device_id: device_id.into(),
            membership_ts: 0,
            left_ts: 0,
        }
    }

    #[test]
    fn le_role_vocal_suit_les_paliers_de_tauri() {
        assert_eq!(voice_role_key(Some(100)), "admin");
        assert_eq!(voice_role_key(Some(101)), "admin");
        assert_eq!(voice_role_key(Some(50)), "mod");
        assert_eq!(voice_role_key(Some(49)), "user");
        assert_eq!(voice_role_key(Some(0)), "user");
        // LiveKit peer missing from the details: no invented right.
        assert_eq!(voice_role_key(None), "user");
    }

    #[test]
    fn participant_disconnected_is_dropped() {
        let declarations = vec![declaration(
            "@a:hs",
            "A",
            false,
            false,
            false,
            vec![appareil("APPAREIL", false, false, false)],
        )];
        let livekit = ids(&["@a:hs:APPAREIL", "@b:hs:APPAREIL"]);
        let people = lignes_connectees(
            &declarations,
            &livekit,
            None,
            "@local:hs",
            "Local",
            None,
            "!salon:hs",
            &[],
            |_| (None, None),
        );
        let distants: Vec<&str> = people
            .iter()
            .map(|p| p.id.as_str())
            .filter(|id| id.starts_with("@a:") || id.starts_with("@b:"))
            .collect();
        assert_eq!(distants, vec!["@a:hs:APPAREIL"], "seul le pair déclaré reste");
    }

    #[test]
    fn device_suffix_identity_keeps_the_user() {
        let declarations = vec![declaration(
            "@b:hs",
            "B",
            false,
            false,
            false,
            vec![appareil("APPAREIL", false, false, false)],
        )];
        let livekit = ids(&["@b:hs:APPAREIL"]);
        let people = lignes_connectees(
            &declarations,
            &livekit,
            None,
            "@a:hs",
            "A",
            None,
            "!salon:hs",
            &[],
            |_| (None, None),
        );
        assert_eq!(people[0].id, "@b:hs:APPAREIL");
        assert_eq!(people[0].matrix_id, "@b:hs");
    }

    #[test]
    fn local_user_is_always_kept() {
        // Local identity missing from the SFU (or not declared): a single exact
        // local line is added, never duplicated.
        let declarations = vec![declaration(
            "@b:hs",
            "B",
            false,
            false,
            false,
            vec![appareil("APPAREIL", false, false, false)],
        )];
        let livekit = ids(&["@b:hs:APPAREIL"]);
        let people = lignes_connectees(
            &declarations,
            &livekit,
            Some("@a:hs:PC"),
            "@a:hs",
            "A",
            None,
            "!salon:hs",
            &[],
            |_| (None, None),
        );
        assert_eq!(people[0].id, "@b:hs:APPAREIL");
        assert_eq!(people[1].id, "@a:hs:PC");
        assert_eq!(people.iter().filter(|p| p.id == "@a:hs:PC").count(), 1);
    }

    #[test]
    fn similar_server_names_are_not_confused() {
        let declarations = vec![
            declaration("@a:hs.fr", "A fr", false, false, false, vec![appareil("PC", false, false, false)]),
            declaration("@a:hs", "A", false, false, false, vec![appareil("PC", false, false, false)]),
        ];
        let livekit = ids(&["@a:hs:PC"]);
        let people = lignes_connectees(
            &declarations,
            &livekit,
            None,
            "@local:hs",
            "Local",
            None,
            "!salon:hs",
            &[],
            |_| (None, None),
        );
        let distants: Vec<&str> = people
            .iter()
            .map(|p| p.id.as_str())
            .filter(|id| id.starts_with("@a:"))
            .collect();
        assert_eq!(distants, vec!["@a:hs:PC"]);
        assert_eq!(people[0].matrix_id, "@a:hs", "le bon homeserver, pas hs.fr");
    }

    /// Host with a port: `@alice:hs:8448` is the ACCOUNT, `:PC` its device.
    /// Truncating to `@alice:hs` would lose the peer.
    #[test]
    fn un_hote_avec_port_garde_ses_appareils() {
        let declarations = vec![declaration(
            "@alice:hs:8448",
            "Alice",
            false,
            false,
            false,
            vec![appareil("PC", false, false, false)],
        )];
        let people = lignes_connectees(
            &declarations,
            &ids(&["@alice:hs:8448:PC"]),
            None,
            "@local:hs:8448",
            "Local",
            None,
            "!salon:hs:8448",
            &[],
            |_| (None, None),
        );
        let alice = people
            .iter()
            .find(|p| p.id == "@alice:hs:8448:PC")
            .expect("l'appareil du compte à port doit être affiché");
        assert_eq!(alice.matrix_id, "@alice:hs:8448");
        assert_eq!(alice.device_id.as_deref(), Some("PC"));
    }

    /// The ambiguous identity `@alice:hs:8448` is NOT the device `8448` of
    /// `@alice:hs` when no device of this name is declared: it is the older
    /// identity of another account, and must not be accepted by truncation. The
    /// exact witness restores it.
    #[test]
    fn identite_ambigue_refusee_sans_appareil_declare_ni_temoin() {
        let declarations = vec![declaration(
            "@alice:hs",
            "Alice",
            false,
            false,
            false,
            vec![appareil("PC", false, false, false)],
        )];
        let livekit = ids(&["@alice:hs:8448"]);
        let sans_temoin = lignes_connectees(
            &declarations,
            &livekit,
            None,
            "@local:hs",
            "Local",
            None,
            "!salon:hs",
            &[],
            |_| (None, None),
        );
        assert!(
            sans_temoin.iter().all(|p| p.id != "@alice:hs:8448"),
            "un hôte à port lu par troncature comme appareil de @alice:hs"
        );
        let temoins = vec![temoin("!salon:hs", "@alice:hs:8448", "PC")];
        let avec_temoin = lignes_connectees(
            &declarations,
            &ids(&["@alice:hs:8448:PC"]),
            None,
            "@local:hs",
            "Local",
            None,
            "!salon:hs",
            &temoins,
            |_| (None, None),
        );
        assert!(
            avec_temoin.iter().any(|p| p.id == "@alice:hs:8448:PC"),
            "le témoin exact du salon doit restaurer l'appareil"
        );
    }

    #[test]
    fn participant_livekit_masque_par_un_temoin_reste_affiche() {
        let mut people: Vec<VoicePerson> = Vec::new();
        ajouter_pairs_livekit(
            &mut people,
            &[
                "@picsou:sionchat.fr:1imSpFDuBW".to_owned(),
                "@narkow:sionchat.fr:oWMq6gu0cm".to_owned(),
            ],
            |id| match id {
                "@picsou:sionchat.fr" => (
                    Some("Picsou".to_owned()),
                    Some("mxc://sionchat.fr/picsou".to_owned()),
                ),
                _ => (None, None),
            },
        );
        assert_eq!(people.len(), 2, "une ligne par identité exacte");
        assert_eq!(people[0].id, "@picsou:sionchat.fr:1imSpFDuBW");
        assert_eq!(people[0].matrix_id, "@picsou:sionchat.fr");
        assert!(
            people[0].device_id.is_none(),
            "l'appareil se résout sur les déclarations du salon, pas sur le texte"
        );
        assert_eq!(people[0].name, "Picsou", "nom du membre du salon");
        assert_eq!(
            people[0].avatar.as_deref(),
            Some("mxc://sionchat.fr/picsou")
        );
        assert_eq!(people[1].name, "narkow", "repli sur la partie locale");
        // The same user on another device IS another line.
        ajouter_pairs_livekit(&mut people, &["@picsou:sionchat.fr:TEL".to_owned()], |_| {
            (None, None)
        });
        assert_eq!(people.len(), 3);
        assert_eq!(people[2].id, "@picsou:sionchat.fr:TEL");
        assert_eq!(people[2].matrix_id, "@picsou:sionchat.fr");
        // An identity repeated identically never creates a duplicate.
        ajouter_pairs_livekit(&mut people, &["@picsou:sionchat.fr:TEL".to_owned()], |_| {
            (None, None)
        });
        assert_eq!(people.len(), 3);
    }

    /// Three devices of a same account make three lines, each with ITS states,
    /// and a single exact local one.
    #[test]
    fn trois_appareils_du_meme_compte_font_trois_lignes_en_appel() {
        let local = "@apercu:sion.test";
        let local_identity = "@apercu:sion.test:PC-LOCAL";
        let declarations = vec![
            declaration(
                "@picsou:sion.test",
                "Picsou",
                false,
                false,
                false,
                vec![
                    appareil("PC", false, false, false),
                    appareil("TEL", true, false, true),
                ],
            ),
            declaration(
                "@lou:sion.test",
                "Lou",
                true,
                true,
                true,
                vec![appareil("MOBILE", true, true, true)],
            ),
        ];
        let livekit = ids(&[
            local_identity,
            "@picsou:sion.test:PC",
            "@picsou:sion.test:TEL",
            "@lou:sion.test:MOBILE",
        ]);
        let people = lignes_connectees(
            &declarations,
            &livekit,
            Some(local_identity),
            local,
            "Aperçu",
            None,
            "!preview-3:sion.test",
            &[],
            |_| (None, None),
        );
        assert_eq!(people.len(), 4, "4 lignes : local, 2 Picsou, Lou");
        // The peers follow the order of the SFU; the local line is added at the
        // end (`participants` only lists the peers).
        assert_eq!(
            people.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            vec![
                "@picsou:sion.test:PC",
                "@picsou:sion.test:TEL",
                "@lou:sion.test:MOBILE",
                local_identity,
            ]
        );
        assert_eq!(people[3].matrix_id, local, "la ligne locale est le compte");
        assert_eq!(people.iter().filter(|p| p.matrix_id == local).count(), 1);
        // Computer of Picsou: open microphone, not a phone.
        assert!(!people[0].muted && !people[0].mobile);
        assert_eq!(people[0].matrix_id, "@picsou:sion.test");
        // Phone of Picsou: its own mute state and its phone badge.
        assert!(people[1].muted && people[1].mobile);
        assert_eq!(people[1].matrix_id, "@picsou:sion.test");
        assert_eq!(people[1].device_id.as_deref(), Some("TEL"));
        assert!(people[2].mobile && people[2].deafened);
    }

    /// Outside a call: one line per account.
    #[test]
    fn hors_appel_l_agregat_matrix_reste_une_ligne_par_compte() {
        let declarations = vec![declaration(
            "@picsou:sion.test",
            "Picsou",
            true,
            false,
            false,
            vec![
                appareil("PC", true, false, false),
                appareil("TEL", false, false, true),
            ],
        )];
        let people = lignes_matrix(&declarations);
        assert_eq!(people.len(), 1);
        assert_eq!(people[0].id, "@picsou:sion.test");
        assert_eq!(people[0].matrix_id, "@picsou:sion.test");
        assert!(people[0].muted, "état agrégé du compte");
        assert!(!people[0].mobile, "mobileOnly faux : le PC est déclaré");
    }

    /// Older identity without a suffix: a single account line, never one line
    /// per declared device.
    #[test]
    fn identite_historique_sans_suffixe_ne_multiplie_pas_les_appareils() {
        let declarations = vec![declaration(
            "@picsou:sion.test",
            "Picsou",
            true,
            false,
            false,
            vec![
                appareil("PC", true, false, false),
                appareil("TEL", false, false, true),
            ],
        )];
        let people = lignes_connectees(
            &declarations,
            &ids(&["@picsou:sion.test"]),
            None,
            "@apercu:sion.test",
            "Aperçu",
            None,
            "!preview-3:sion.test",
            &[],
            |_| (None, None),
        );
        assert_eq!(people.len(), 2, "Picsou + le local");
        assert_eq!(people[0].id, "@picsou:sion.test");
        assert!(people[0].device_id.is_none());
        assert!(people[0].muted, "l'identité non suffixée décrit le compte");
        assert!(!people[0].mobile);
    }

    /// A neighbouring homeserver (`hs` / `hs.fr`) must never be confused.
    #[test]
    fn voisin_de_homeserver_ne_collisionne_pas() {
        let declarations = vec![
            declaration("@a:hs.fr", "A fr", false, false, false, vec![appareil("PC", false, false, false)]),
            declaration("@a:hs", "A", false, false, false, vec![appareil("PC", false, false, false)]),
        ];
        let people = lignes_connectees(
            &declarations,
            &ids(&["@a:hs.fr:PC"]),
            None,
            "@apercu:sion.test",
            "Aperçu",
            None,
            "!preview-3:sion.test",
            &[],
            |_| (None, None),
        );
        let distants: Vec<&str> = people
            .iter()
            .map(|p| p.id.as_str())
            .filter(|id| id.starts_with("@a:"))
            .collect();
        assert_eq!(distants, vec!["@a:hs.fr:PC"]);
    }

    /// A single device leaves: only the device still in the SFU shows.
    #[test]
    fn depart_d_un_seul_appareil_retire_sa_ligne() {
        let declarations = vec![declaration(
            "@picsou:sion.test",
            "Picsou",
            false,
            false,
            false,
            vec![
                appareil("PC", false, false, false),
                appareil("TEL", true, false, true),
            ],
        )];
        let construire = |livekit: &[&str]| {
            lignes_connectees(
                &declarations,
                &ids(livekit),
                None,
                "@apercu:sion.test",
                "Aperçu",
                None,
                "!preview-3:sion.test",
                &[],
                |_| (None, None),
            )
        };
        let deux = construire(&["@picsou:sion.test:PC", "@picsou:sion.test:TEL"]);
        assert_eq!(deux.len(), 3, "deux appareils + local");
        let un = construire(&["@picsou:sion.test:PC"]);
        let distants: Vec<&str> = un.iter().map(|p| p.id.as_str()).filter(|id| id.starts_with("@picsou")).collect();
        assert_eq!(distants, vec!["@picsou:sion.test:PC"]);
    }

    /// Witness of the same room: the peer whose declaration was invalidated
    /// stays displayed; a participant of another room (shared SFU) does not.
    #[test]
    fn temoin_du_salon_restaure_le_pair_sans_elargir_au_sfu_partage() {
        let declarations: Vec<sion_matrix::UtilisateurVocal> = Vec::new();
        let temoins = vec![temoin("!preview-3:sion.test", "@picsou:sion.test", "PC")];
        let livekit = ids(&[
            "@picsou:sion.test:PC",
            "@etranger:sion.test:PC",
        ]);
        let people = lignes_connectees(
            &declarations,
            &livekit,
            None,
            "@apercu:sion.test",
            "Aperçu",
            None,
            "!preview-3:sion.test",
            &temoins,
            |_| (None, None),
        );
        let distants: Vec<&str> = people
            .iter()
            .map(|p| p.id.as_str())
            .filter(|id| !id.starts_with("@apercu"))
            .collect();
        assert_eq!(distants, vec!["@picsou:sion.test:PC"]);
        // Without a declared mute state: no invented guarantee.
        assert!(!people[0].muted);
    }

    /// The local one is exact: another device of the same account inherits
    /// neither the profile nor the local mute state.
    #[test]
    fn un_seul_local_exact_meme_avec_un_autre_appareil_du_compte() {
        let local = "@apercu:sion.test";
        let declarations = vec![declaration(
            local,
            "Aperçu",
            false,
            false,
            false,
            vec![
                appareil("PC-LOCAL", false, false, false),
                appareil("TEL", true, false, true),
            ],
        )];
        let people = lignes_connectees(
            &declarations,
            &ids(&["@apercu:sion.test:PC-LOCAL", "@apercu:sion.test:TEL"]),
            Some("@apercu:sion.test:PC-LOCAL"),
            local,
            "Aperçu",
            None,
            "!preview-3:sion.test",
            &[],
            |_| (None, None),
        );
        assert_eq!(people.len(), 2);
        assert_eq!(people[0].id, "@apercu:sion.test:PC-LOCAL");
        assert_eq!(people[1].id, "@apercu:sion.test:TEL");
        assert!(people[1].muted, "le téléphone garde SON mute");
        // The local one is not duplicated outside the SFU.
        assert_eq!(people.iter().filter(|p| p.id == "@apercu:sion.test:PC-LOCAL").count(), 1);
    }

    fn salon_lateral(id: &str, transcript: bool) -> sion_matrix::Salon {
        sion_matrix::Salon {
            id: id.into(),
            name: id.into(),
            membership: "join".into(),
            is_transcript: transcript,
            transcript_parent: transcript.then(|| "!vocal:sion.test".into()),
            ..Default::default()
        }
    }

    #[test]
    fn une_session_de_transcription_n_entre_jamais_dans_le_rail() {
        let vide = HashSet::new();
        let session = salon_lateral("!session", true);
        let ordinaire = salon_lateral("!general", false);
        assert!(!visible_dans_sidebar(&session, None, false, None, &vide));
        assert!(!visible_dans_sidebar(&session, None, true, None, &vide));
        // Even chosen as the administration room, it stays hidden.
        assert!(!visible_dans_sidebar(&session, None, false, Some("!session"), &vide));
        assert!(visible_dans_sidebar(&ordinaire, None, false, None, &vide));
        // In a space that lists it, it stays absent.
        let mut espace = salon_lateral("!espace", false);
        espace.is_space = true;
        espace.space_children = vec!["!session".into(), "!general".into()];
        assert!(!visible_dans_sidebar(&session, Some(&espace), false, None, &vide));
        assert!(visible_dans_sidebar(&ordinaire, Some(&espace), false, None, &vide));
    }

    #[test]
    fn le_salon_d_administration_n_entre_jamais_dans_le_rail() {
        let vide = HashSet::new();
        let admin = salon_lateral("!admin", false);
        let ordinaire = salon_lateral("!general", false);
        let mut espace = salon_lateral("!espace", false);
        espace.is_space = true;
        espace.space_children = vec!["!admin".into(), "!general".into()];
        // Neither in Home, nor in a space that stores it, nor in the direct
        // messages: it opens from the Administration window.
        assert!(!visible_dans_sidebar(&admin, None, false, Some("!admin"), &vide));
        assert!(!visible_dans_sidebar(&admin, Some(&espace), false, Some("!admin"), &vide));
        assert!(!visible_dans_sidebar(&admin, None, true, Some("!admin"), &vide));
        // The other rooms are not affected by this choice.
        assert!(visible_dans_sidebar(&ordinaire, Some(&espace), false, Some("!admin"), &vide));
        // Without administration rights, `admin_room()` is `None`: the room
        // follows the ordinary rule.
        assert!(visible_dans_sidebar(&admin, Some(&espace), false, None, &vide));
    }
    #[test]
    fn l_accueil_ne_liste_que_les_salons_hors_espace() {
        let range = salon_lateral("!general", false);
        let libre = salon_lateral("!jardin", false);
        let du_invite = salon_lateral("!tournoi", false);
        let mut mp = salon_lateral("!mp", false);
        mp.is_dm = true;
        let mut espace = salon_lateral("!espace", false);
        espace.is_space = true;
        espace.space_children = vec!["!general".into()];
        // A space to which the user is only invited stores nothing: it does not
        // open from the rail.
        let mut invite = salon_lateral("!invite", false);
        invite.is_space = true;
        invite.membership = "invite".into();
        invite.space_children = vec!["!tournoi".into()];
        let rooms = vec![range.clone(), libre.clone(), du_invite, mp.clone(), espace.clone(), invite];
        let rattaches = super::super::unread::rattaches(&rooms);
        let accueil: Vec<_> = rooms
            .iter()
            .filter(|r| visible_dans_sidebar(r, None, false, None, &rattaches))
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(accueil, ["!jardin", "!tournoi"]);
        // The active space keeps its rooms, the direct messages stay under
        // their button.
        assert!(visible_dans_sidebar(&range, Some(&espace), false, None, &rattaches));
        assert!(!visible_dans_sidebar(&libre, Some(&espace), false, None, &rattaches));
        assert!(visible_dans_sidebar(&mp, None, true, None, &rattaches));
        // The administration room outside any space does not open Home.
        assert!(!visible_dans_sidebar(&libre, None, false, Some("!jardin"), &rattaches));
    }
}
