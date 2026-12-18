use super::*;

pub(super) struct VoicePerson {
    /// Identité LiveKit exacte de la ligne (`@user:serveur:APPAREIL`) quand la
    /// session est connectée, sinon le user id Matrix. Clé des probes, de la
    /// géométrie et du contexte : deux appareils d'un même compte ont deux
    /// lignes, donc deux identités.
    pub(super) id: String,
    /// User id Matrix du compte : profil, rôles, MP et modération. Jamais
    /// l'identité suffixée — un même compte garde une seule conversation et
    /// un seul profil, comme le menu Tauri.
    pub(super) matrix_id: String,
    /// Appareil déclaré dans `m.call.member`, quand l'identité le porte.
    pub(super) device_id: Option<String>,
    /// Téléphone (android/ios) : badge de la liste déployée et du survol.
    pub(super) mobile: bool,
    pub(super) name: String,
    pub(super) avatar: Option<String>,
    pub(super) speaking: bool,
    pub(super) muted: bool,
    pub(super) deafened: bool,
    /// Emoji du son Soundboard/Memeboard en cours chez ce participant
    /// (`playingSoundEmoji` de Tauri). Lu dans `VoiceSnapshot::sound_badges`,
    /// seulement pour le salon vocal où la session est réellement connectée.
    pub(super) sound: Option<String>,
}

/// Rôle affiché d'un participant vocal, mêmes paliers que le client Tauri
/// (`plToRole` : 100 administrateur, 50 modérateur, sinon membre). Le rôle
/// vient des détails du salon ; un pair LiveKit absent des détails reste
/// « user » plutôt que d'inventer un droit.
pub(super) fn voice_role_key(power_level: Option<i64>) -> &'static str {
    match power_level {
        Some(level) if level >= 100 => "admin",
        Some(level) if level >= 50 => "mod",
        _ => "user",
    }
}

/// Hors appel (ou pendant une jonction), la liste Matrix agrégée reste la
/// source : une ligne par compte, son état de compte et son `mobileOnly`.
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

/// Complète la liste Matrix avec les pairs présents dans LiveKit : dans
/// l'appel, le SFU fait foi. Un participant dont la déclaration `call.member`
/// est invalidée par un témoin (client Tauri qui ne s'auto-répare pas) est
/// donc affiché quand même — le jeton LiveKit n'est délivré qu'aux membres du
/// salon. Nom et avatar viennent du membre du salon, avec repli sur la partie
/// locale de l'identifiant. La déduplication porte sur l'identité EXACTE :
/// l'ordinateur et le téléphone d'un même compte sont deux participants du
/// SFU et gardent deux lignes.
#[cfg(feature = "native-voice")]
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
            // Résolu sur les déclarations du salon (`appareil_declare`) : un
            // « dernier segment » brut confondrait le TLD d'un homeserver
            // (`@a:sion.test`) avec un identifiant d'appareil.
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

/// Utilisateur et appareil d'une identité LiveKit, résolus sur les
/// déclarations du salon. Le préfixe le plus long gagne : `@a:hs.fr` ne doit
/// pas être lu comme `@a:hs` + appareil `fr:DEV`. Une identité non suffixée
/// donne l'utilisateur et `None` — jamais un appareil inventé.
///
/// Un suffixe n'est retenu que s'il est réellement déclaré dans
/// `user.devices` : sans cette garde, `@alice:hs:8448` (hôte avec port, ou
/// identité historique de `@alice:hs:8448`) serait lu comme l'appareil `8448`
/// d'un autre compte `@alice:hs`. Un match exact d'identité reste direct.
#[cfg(feature = "native-voice")]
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

/// Lignes d'un appel connecté : une par identité LiveKit exacte, filtrées par
/// l'appartenance Matrix du salon — c'est le `matrixMemberIds` de
/// `ChannelItem.tsx`, qui empêche un SFU partagé de montrer les participants
/// d'un autre salon. Chaque appareil reprend son propre mute/AFK/mobile depuis
/// sa déclaration ; un appareil inconnu ne reçoit jamais le mute d'un autre.
/// Un seul local : l'identité exacte de notre appareil.
#[cfg(feature = "native-voice")]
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
    // Un pair n'est retenu que sur une preuve de CE salon : sa déclaration
    // (`call.member`) ou un témoin local. Pas de repli sur `matrix_user_id_of`
    // pour une identité ambiguë : il tronque un hôte avec port
    // (`@alice:hs:8448` → `@alice:hs`) et accepterait un autre compte.
    // Un pair dont la déclaration a été invalidée par un témoin disparaît de
    // `room.voice_users` ; le SFU le voit encore et le témoin de CE salon
    // prouve qu'il y était. C'est la seule dérogation au filtre d'appartenance
    // de Tauri : un participant d'un autre salon (SFU partagé) n'a ni
    // déclaration ni témoin ici et reste masqué.
    let temoin_ici = |identity: &str| {
        temoins.iter().any(|temoin| {
            // Le témoin porte déjà (user, appareil) : on reconstruit
            // l'identité exacte au lieu de re-découper un texte ambigu.
            temoin.salon == salon
                && identity == format!("{}:{}", temoin.user_id, temoin.device_id)
        })
    };
    let participants: Vec<String> = livekit
        .iter()
        .filter(|identity| {
            // Exact ou suffixe d'appareil RÉELLEMENT déclaré, sinon le match
            // ambigu est refusé ; le témoin exact du salon reste la reprise.
            appareil_declare(identity.as_str(), declarations).is_some()
                || temoin_ici(identity.as_str())
        })
        .cloned()
        .collect();
    let mut people = Vec::new();
    ajouter_pairs_livekit(&mut people, &participants, &membre);
    for person in &mut people {
        let Some((declaration, appareil)) = appareil_declare(&person.id, declarations) else {
            // Pair restauré par un témoin seulement : son compte et son
            // appareil viennent du témoin exact, jamais d'une troncature.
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
                // Appareil absent des déclarations : aucune garantie de mute,
                // et surtout pas celui d'un autre appareil du compte.
            }
            // Ancienne identité non suffixée : elle décrit le compte, son
            // état agrégé est donc le bon.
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

/// Une ligne du rail : la règle de `SionApp::sidebar_rooms`, pure pour être
/// testable sans application. Un salon de session de transcription n'y entre
/// jamais (ni à l'Accueil, ni dans les MP). Le salon d'administration non
/// plus, même rangé dans l'Espace actif : il s'ouvre depuis la fenêtre
/// Administration (choix GPUI, Tauri l'épinglait en tête).
///
/// Sans Espace actif, c'est l'Accueil : les seuls salons rangés dans aucun
/// Espace rejoint (`rattaches`), pas tous les salons du compte.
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
        // Même règle que la somme des non-lus par espace
        // (`unread::compter`) : la pastille d'un espace est la somme des
        // pastilles de ces lignes, rien d'autre.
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
    /// Le salon d'administration élu par le cœur, sans condition de droits :
    /// `findAdminRoom()` côté Tauri ne consulte pas les pouvoirs, et c'est
    /// cette salle-là que les non-lus, les alertes et les sons ignorent.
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
    /// L'Accueil a-t-il au moins un salon ? Sans salon hors Espace, son
    /// bouton n'apparaît pas et le rail reste celui d'avant.
    pub(super) fn has_home_rooms(&self) -> bool {
        let rattaches = super::unread::rattaches(&self.rooms);
        let admin = self.admin_room();
        self.rooms
            .iter()
            .any(|r| visible_dans_sidebar(r, None, false, admin, &rattaches))
    }
    /// Sans Espace actif, on est à l'Accueil. S'il est vide, on passe au
    /// premier Espace rejoint (hors `except`, l'Espace qu'on quitte) plutôt
    /// que d'afficher une liste vide. Vrai si l'Espace actif a changé.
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

    /// Tuile nue : avatar, opacité et anneau, sans pastille. Les badges vivent
    /// dans [`Self::voice_avatar_badges`], pour qu'une pile puisse les peindre
    /// après tous ses avatars sans recourir à `deferred` (qui, lui, passe
    /// par-dessus les modales et le lecteur d'images).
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
        // Anneau : le jaune du son prime sur le vert du parleur, même micro
        // coupé ou AFK (`UserAvatar.tsx:26-28`).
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
    /// Pastilles d'un avatar vocal, dans une boîte de la taille de la tuile.
    /// Aucune sonde de clic, aucun listener : la couche ne fait que peindre et
    /// laisse les clics au contrôle qui la porte.
    fn voice_avatar_badges(&mut self, person: &VoicePerson, size: f32, scope: &str) -> AnyElement {
        let p = self.palette;
        let mut box_ = div().relative().size(px(size)).flex_shrink_0();
        // Pastille d'emoji : 60 % de l'avatar, débordante d'un quart en bas à
        // droite (`UserAvatar.tsx:31-34,84-107` ; rail 20 px → 12 px à −4,
        // `ChannelItem.tsx:397-410`). Le son remplace le badge micro/AFK, comme
        // la priorité `sound > afk > muted` du rail Tauri.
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
            // Le slot reste peint en aperçu sans son : il donne un rectangle
            // stable au harnais, transparent, donc sans rien afficher.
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
    /// Même avatar, avec une sonde de pastille propre à la surface : une pile
    /// compacte et la carte de survol peignent les mêmes personnes, et une clé
    /// `voice-badge-*` partagée ferait mesurer le pixel de la mauvaise.
    /// Sans voisin à recouvrir, les badges suivent la tuile dans l'arbre : pas
    /// de `deferred`, donc plus de pastille au-dessus des fenêtres.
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
    /// Pile d'avatars vocaux : jusqu'à trois tuiles nues, puis — en dernier
    /// child, donc peint après elles — une couche absolue qui porte les badges
    /// de toutes les tuiles. Sans elle, l'avatar suivant recouvrait la pastille
    /// du précédent. La couche réplique exactement la rangée (mêmes tailles,
    /// mêmes chevauchements, copie invisible de la pilule « +N ») pour que le
    /// centrage coïncide ; elle n'ajoute ni id ni listener, les clics
    /// traversent.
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
            // Copie invisible : même largeur, même décalage, donc le centrage
            // de la couche de badges reste identique à celui de la rangée.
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
    /// Pastille « +N » qui clôt une pile de trois avatars vocaux, comme
    /// dans Tauri : même hauteur que les avatars, chevauchement identique.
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
        // Témoin de départ non publié (403, réseau) : le fantôme est écarté
        // localement. Dès que LiveKit est connecté à ce salon, sa liste fait
        // foi et le cache n'a plus à masquer personne.
        let connecte_ici = {
            #[cfg(feature = "native-voice")]
            {
                self.voice.room.as_ref() == Some(&room.id) && self.voice.connected
            }
            #[cfg(not(feature = "native-voice"))]
            {
                false
            }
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
        #[cfg(feature = "native-voice")]
        if self.voice.room.as_ref() == Some(&room.id) {
            // Une déclaration fantôme ou un pair sans déclaration : une ligne
            // au journal, dédupliquée par le module (rendu à chaque image).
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
                // Le call.member Matrix survit jusqu'à son TTL (~1 h) : dès
                // que LiveKit est connecté, c'est sa liste de pairs qui fait
                // foi, comme `liveKitParticipants` côté Tauri, mais par
                // identité EXACTE : trois appareils d'un compte font trois
                // lignes. Le filtre d'appartenance Matrix du salon reste
                // celui de `ChannelItem.tsx` (SFU partagé entre salons).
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
            // Dans l'appel, les états sont ceux de l'IDENTITÉ de la ligne :
            // un appareil ne prend ni le mute agrégé du compte ni celui d'un
            // autre appareil. Hors appel (jonction), la projection Matrix
            // agrégée garde l'ancienne comparaison par id réduit.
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
                // AFK annoncé en direct (`sion-afk`) : badge et parole coupée,
                // jamais la vidéo. L'état Matrix reste la base (il survit aux
                // paquets manqués) ; LiveKit le rafraîchit sous 30 s.
                person.deafened = person.deafened
                    || if exact_rows {
                        self.voice.afk.iter().any(|identity| identity == &person.id)
                    } else {
                        self.voice.afk.iter().any(|id| {
                            id == &person.id || id.starts_with(&format!("{}:", person.id))
                        })
                    };
                // Badge de lecture : seulement quand on est réellement dans ce
                // salon, comme `isConnectedChannel` côté Tauri. En appel le
                // badge est celui de l'appareil exact ; hors appel l'id réduit
                // accepte une identité suffixée.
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
            // Jonction en cours : la projection Matrix n'a pas encore
            // l'identité exacte, on garde la ligne locale historique.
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
            // Même avatar que le rail et la carte de survol : anneau jaune du
            // son (prioritaire sur le vert) et pastille d'emoji, comme
            // `UserAvatar` dans la liste déployée de Tauri.
            let tile = self.voice_avatar(person, 24.);
            let mut row = self
                .control(
                    SharedString::from(format!("voice-person-{}-{}", room.id, person.id)),
                    // Actions de compte : le user id Matrix, jamais l'identité
                    // suffixée d'un appareil — même profil, même MP.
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
            // Comme `ChannelItem.tsx` : téléphone, puis couronne/bouclier du
            // rôle, avant micro et AFK. Le rôle se lit dans les détails du
            // salon, la seule source de niveaux dont dispose la liste.
            // `mobile` est l'appareil de CETTE ligne, pas le `mobileOnly` du
            // compte : l'ordinateur d'un compte aussi présent sur téléphone ne
            // porte pas l'icône.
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
            if person.muted && !person.deafened {
                row = row.child(
                    div()
                        .relative()
                        .child(
                            Icon::new(IconName::MicOff)
                                .size(px(12.))
                                .text_color(p.error),
                        )
                        .child(self.record_bounds(&format!("voice-muted-{}", person.id))),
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
                        div()
                            .relative()
                            .child(
                                Icon::new(IconName::HeadphoneOff)
                                    .size(px(12.))
                                    .text_color(p.error),
                            )
                            .child(self.record_bounds(&format!("voice-afk-{}", person.id))),
                    );
            }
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

    /// Lancement avec une session enregistrée : rien à saisir, la session
    /// s'ouvre. Le formulaire n'apparaît que si la reprise échoue.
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
        // Ni MP ni Espace : l'Accueil, les salons rangés dans aucun Espace.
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
        if !dm && space.is_some() {
            list = list.child(
                self.control(
                    "browse-channels",
                    UiAction::SpaceBrowse(
                        self.preferences.active_space.clone().unwrap_or_default(),
                    ),
                    cx,
                )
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
        } else if home {
            // L'Accueil n'a pas d'Espace à parcourir : son « + » ouvre
            // Découvrir (annuaire public, lien, alias), d'où viennent
            // justement les salons rangés nulle part.
            list = list.child(
                self.control("home-discover", UiAction::Page(Page::Discover), cx)
                    .relative()
                    .child(self.record_bounds("home-discover"))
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
                    .child(t("gpui.ui.discover_channels")),
            );
        }
        let rooms = self.sidebar_rooms();
        let unread = self.unread();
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
            // Compteur de non-lus : la pastille se place avant les commandes du
            // salon, alignée à droite comme dans le client Tauri.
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
            // Demandes d'accès à traiter (modérateurs seulement) : la
            // pastille ouvre l'onglet Accès du salon.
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
                        .tooltip(move |window, cx| {
                            gpui_component::tooltip::Tooltip::new(t_args(
                                "gpui.access.requestsBadge",
                                &[("count", count.to_string())],
                            ))
                            .build(window, cx)
                        })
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
                    .child(t("transcript.joinShort")),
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
            // Clic droit : le menu du salon, comme sur les espaces. Ouvert au
            // niveau racine, un menu dans la colonne serait rogné.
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
            // Barre retirée, comme dans Tauri : la liste défile à la molette
            // et au pavé, mais une piste au bord de la carte se lit comme un
            // défaut. Les modules du rail droit, eux, gardent la leur.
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
        #[cfg(feature = "native-voice")]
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
        // Bloc vocal remplacé par la carte de reprise quand une session est
        // en cours de récupération ; vide sinon.
        #[cfg(feature = "native-voice")]
        let carte = self.render_reconnexion_card(compact, cx);
        #[cfg(not(feature = "native-voice"))]
        let carte = div().into_any_element();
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

// Test module volontairement sans `use super::*` : le prélude GPUI fournit un
// `#[test]` qui casse celui de la bibliothèque standard.
#[cfg(all(test, feature = "native-voice"))]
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
        // Pair LiveKit absent des détails : aucun droit inventé.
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
        // Identité locale absente du SFU (ou non déclarée) : une seule ligne
        // locale exacte est ajoutée, jamais dupliquée.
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

    /// Hôte avec port : `@alice:hs:8448` est le COMPTE, `:PC` son appareil.
    /// L'ancien `matrix_user_id_of` tronquait en `@alice:hs` et perdait le pair.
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

    /// L'identité ambiguë `@alice:hs:8448` n'est PAS l'appareil `8448` de
    /// `@alice:hs` quand aucun appareil de ce nom n'est déclaré : c'est
    /// l'identité historique d'un autre compte, et elle ne doit pas être
    /// acceptée par troncature. Le témoin exact, lui, la restaure.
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
        // Le même utilisateur sur un autre appareil EST une autre ligne.
        ajouter_pairs_livekit(&mut people, &["@picsou:sionchat.fr:TEL".to_owned()], |_| {
            (None, None)
        });
        assert_eq!(people.len(), 3);
        assert_eq!(people[2].id, "@picsou:sionchat.fr:TEL");
        assert_eq!(people[2].matrix_id, "@picsou:sionchat.fr");
        // Une identité répétée à l'identique ne crée jamais de doublon.
        ajouter_pairs_livekit(&mut people, &["@picsou:sionchat.fr:TEL".to_owned()], |_| {
            (None, None)
        });
        assert_eq!(people.len(), 3);
    }

    /// Régression du 19/11 : trois appareils d'un même compte font trois
    /// lignes, chacune avec SES statuts, et un seul local exact.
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
        // Les pairs suivent l'ordre du SFU ; la ligne locale est ajoutée en
        // fin (nos `participants` ne listent que les pairs).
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
        // Ordinateur de Picsou : micro ouvert, pas de téléphone.
        assert!(!people[0].muted && !people[0].mobile);
        assert_eq!(people[0].matrix_id, "@picsou:sion.test");
        // Téléphone de Picsou : son propre mute et son badge téléphone.
        assert!(people[1].muted && people[1].mobile);
        assert_eq!(people[1].matrix_id, "@picsou:sion.test");
        assert_eq!(people[1].device_id.as_deref(), Some("TEL"));
        assert!(people[2].mobile && people[2].deafened);
    }

    /// Hors appel, Tauri relit `channel.voiceUsers` : une ligne par compte.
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

    /// Identité historique non suffixée : une seule ligne de compte, jamais
    /// une ligne par appareil déclaré.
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

    /// Un homeserver voisin (`hs` / `hs.fr`) ne doit jamais être confondu.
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

    /// Départ d'un seul appareil : seul le device resté dans le SFU s'affiche.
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

    /// Témoin du même salon : le pair dont la déclaration a été invalidée
    /// reste affiché ; un participant d'un autre salon (SFU partagé) non.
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
        // Sans mute déclaré : aucune garantie inventée.
        assert!(!people[0].muted);
    }

    /// Le local est exact : un autre appareil du même compte n'hérite ni du
    /// profil ni du mute local.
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
        // Le local n'est pas dupliqué hors SFU.
        assert_eq!(people.iter().filter(|p| p.id == "@apercu:sion.test:PC-LOCAL").count(), 1);
    }

    fn salon_lateral(id: &str, transcript: bool) -> sion_matrix::Salon {
        sion_matrix::Salon {
            id: id.into(),
            name: id.into(),
            topic: None,
            icon: None,
            has_voice: false,
            voice_users: vec![],
            created_at: 0,
            last_activity: 0,
            is_dm: false,
            dm_user_id: None,
            dm_avatar_url: None,
            is_soundboard: false,
            is_space: false,
            space_children: vec![],
            common_room_ids: vec![],
            membership: "join".into(),
            board_room_id: None,
            is_transcript: transcript,
            transcript_parent: transcript.then(|| "!vocal:sion.test".into()),
            knock_requests: 0,
            invited_by: None,
        }
    }

    #[test]
    fn une_session_de_transcription_n_entre_jamais_dans_le_rail() {
        let vide = HashSet::new();
        let session = salon_lateral("!session", true);
        let ordinaire = salon_lateral("!general", false);
        assert!(!visible_dans_sidebar(&session, None, false, None, &vide));
        assert!(!visible_dans_sidebar(&session, None, true, None, &vide));
        // Même choisi comme salon d'administration, il reste masqué.
        assert!(!visible_dans_sidebar(&session, None, false, Some("!session"), &vide));
        assert!(visible_dans_sidebar(&ordinaire, None, false, None, &vide));
        // Dans un espace qui le liste, il reste absent.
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
        // Ni à l'Accueil, ni dans un Espace qui le range, ni en MP :
        // il s'ouvre depuis la fenêtre Administration.
        assert!(!visible_dans_sidebar(&admin, None, false, Some("!admin"), &vide));
        assert!(!visible_dans_sidebar(&admin, Some(&espace), false, Some("!admin"), &vide));
        assert!(!visible_dans_sidebar(&admin, None, true, Some("!admin"), &vide));
        // Les autres salons ne sont pas touchés par ce choix.
        assert!(visible_dans_sidebar(&ordinaire, Some(&espace), false, Some("!admin"), &vide));
        // Sans droits d'administration, `admin_room()` vaut `None` : le salon
        // suit la règle ordinaire.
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
        // Un Espace où l'on n'est qu'invité ne range rien : il ne s'ouvre
        // pas depuis le rail.
        let mut invite = salon_lateral("!invite", false);
        invite.is_space = true;
        invite.membership = "invite".into();
        invite.space_children = vec!["!tournoi".into()];
        let rooms = vec![range.clone(), libre.clone(), du_invite.clone(), mp.clone(), espace.clone(), invite];
        let rattaches = super::super::unread::rattaches(&rooms);
        let accueil: Vec<_> = rooms
            .iter()
            .filter(|r| visible_dans_sidebar(r, None, false, None, &rattaches))
            .map(|r| r.id.as_str())
            .collect();
        assert_eq!(accueil, ["!jardin", "!tournoi"]);
        // L'Espace actif garde ses salons, les MP restent au bouton MP.
        assert!(visible_dans_sidebar(&range, Some(&espace), false, None, &rattaches));
        assert!(!visible_dans_sidebar(&libre, Some(&espace), false, None, &rattaches));
        assert!(visible_dans_sidebar(&mp, None, true, None, &rattaches));
        // Le salon d'administration hors Espace n'ouvre pas l'Accueil.
        assert!(!visible_dans_sidebar(&libre, None, false, Some("!jardin"), &rattaches));
    }
}
