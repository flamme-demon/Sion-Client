//! Liens d'invitation reçus du système (deep_links.rs) : navigateur, page
//! https://join.sionchat.fr ou relancement de Sion avec un lien.
//!
//! - Salon ou espace déjà rejoint : Sion y va directement (un alias est
//!   d'abord résolu par le serveur, sans rejoindre), et ferme Découvrir
//!   s'il était resté ouvert sur un lien précédent.
//! - Sinon, Découvrir s'ouvre avec le lien dans « Rejoindre » : rejoindre
//!   reste un geste de l'utilisateur, jamais l'effet d'un clic sur une page.
//! - Sans session prête (connexion, inscription en attente de validation,
//!   assistant d'accueil, première liste de salons), le lien attend, sur
//!   disque, au plus sept jours ; l'écran de connexion le rappelle.
use super::*;

const PENDING_FILE: &str = "pending-link.json";
/// Un lien oublié dans un profil ne ressort pas des semaines plus tard.
const PENDING_LIFETIME_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct PendingLink {
    pub link: String,
    pub received_at: i64,
}

#[derive(Default)]
pub(super) struct IncomingLinks {
    pub(super) pending: Option<PendingLink>,
    /// La liste des salons de la session est arrivée (compte vide compris).
    pub(super) rooms_seen: bool,
    /// Lien en cours de résolution auprès du serveur : requête et lien.
    pub(super) resolving: Option<(u64, PendingLink)>,
    /// Salon rejoint d'après le serveur, pas encore dans la liste locale (la
    /// première publication suit la connexion) : requête, salon et lien.
    pub(super) awaiting: Option<(u64, String, PendingLink)>,
}

impl IncomingLinks {
    /// Lien laissé par une session précédente, s'il est encore frais et lisible.
    pub(super) fn load(directory: &std::path::Path, now: i64) -> Self {
        let pending = std::fs::read(directory.join(PENDING_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<PendingLink>(&bytes).ok())
            .filter(|pending| fresh(pending, now));
        if pending.is_none() {
            let _ = std::fs::remove_file(directory.join(PENDING_FILE));
        }
        Self {
            pending,
            rooms_seen: false,
            resolving: None,
            awaiting: None,
        }
    }

    pub(super) fn save(&self, directory: &std::path::Path) {
        match &self.pending {
            Some(pending) => {
                if let Ok(bytes) = serde_json::to_vec(pending) {
                    let _ = crate::config::private_write(&directory.join(PENDING_FILE), &bytes);
                }
            }
            None => {
                let _ = std::fs::remove_file(directory.join(PENDING_FILE));
            }
        }
    }
}

fn fresh(pending: &PendingLink, now: i64) -> bool {
    (now - pending.received_at) < PENDING_LIFETIME_MS
        && crate::backend::adresse_espace(&pending.link).is_ok()
}

/// Attente de la première liste de salons après la connexion.
const AWAIT_PUBLICATION: Duration = Duration::from_secs(20);

/// Salon ou espace rejoint portant cet identifiant.
fn joined_room(rooms: &[Salon], id: &str) -> Option<Salon> {
    rooms.iter().find(|room| room.id == id && room.membership == "join").cloned()
}

/// Une bibliothèque de sons n'est pas un salon de la liste : son lien mène à
/// l'espace qui la porte (sa bibliothèque, sinon l'un de ses salons).
fn library_space(rooms: &[Salon], library: &Salon) -> Option<Salon> {
    let joined_space = |room: &&Salon| room.is_space && room.membership == "join";
    rooms
        .iter()
        .filter(joined_space)
        .find(|space| space.board_room_id.as_deref() == Some(library.id.as_str()))
        .or_else(|| rooms.iter().filter(joined_space).find(|space| space.space_children.contains(&library.id)))
        .cloned()
}

/// Espace où montrer le salon : les messages privés, l'espace courant s'il
/// le contient déjà, sinon un espace qui le contient, sinon « tous ».
pub(super) fn space_for_room(rooms: &[Salon], room: &Salon, active: Option<&str>) -> Option<String> {
    if room.is_dm {
        return Some("@dm".into());
    }
    let contains = |space: &str| {
        rooms
            .iter()
            .any(|candidate| candidate.id == space && candidate.space_children.contains(&room.id))
    };
    if let Some(active) = active.filter(|active| *active != "@dm" && contains(active)) {
        return Some(active.to_owned());
    }
    rooms
        .iter()
        .filter(|candidate| candidate.is_space && candidate.membership == "join")
        .find(|candidate| candidate.space_children.contains(&room.id))
        .map(|space| space.id.clone())
}

/// Ce que l'écran de connexion dit du lien en attente : l'alias tel quel, ou
/// le serveur d'un identifiant opaque (illisible pour un humain).
fn pending_label(link: &str) -> String {
    let Ok(address) = crate::backend::adresse_espace(link) else {
        return String::new();
    };
    if address.adresse.starts_with('#') {
        return t_args("gpui.links.pendingAlias", &[("address", address.adresse)]);
    }
    let server = address
        .via
        .first()
        .cloned()
        .or_else(|| address.adresse.split_once(':').map(|(_, server)| server.to_owned()));
    match server {
        Some(server) => t_args("gpui.links.pendingRoom", &[("server", server)]),
        None => t("gpui.links.pendingAny").to_owned(),
    }
}

impl SionApp {
    /// Sion relancé sur ce profil : premier plan, puis le lien éventuel.
    pub(super) fn receive_activate(&mut self, link: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        window.activate_window();
        if let Some(link) = link {
            self.accept_link(link, window, cx);
        }
        cx.notify();
    }

    fn accept_link(&mut self, link: String, window: &mut Window, cx: &mut Context<Self>) {
        // Invitation à créer un compte : jamais gardée sur disque ni écrite
        // dans un journal, elle porte un token d'inscription.
        if let Some(invitation) = sion_matrix::lire_invitation(&link) {
            self.log_preview_link(&format!("invitation:{}", invitation.serveur), "invitation");
            self.open_invitation(invitation, window, cx);
            return;
        }
        if crate::backend::adresse_espace(&link).is_err() {
            self.log_preview_link(&link, "rejected");
            self.set_error(t("gpui.links.unsupported").to_owned());
            return;
        }
        self.incoming_links.pending = Some(PendingLink {
            link,
            received_at: chrono::Utc::now().timestamp_millis(),
        });
        self.incoming_links.save(&self.backend.directory);
        if !self.links_ready() {
            let link = self.incoming_links.pending.as_ref().map(|p| p.link.clone()).unwrap_or_default();
            self.log_preview_link(&link, "pending");
        }
        self.open_pending_link(window, cx);
    }

    /// L'espace de travail est là, sans assistant d'accueil par-dessus, et la
    /// liste des salons dit déjà où l'on est membre.
    fn links_ready(&self) -> bool {
        // L'aperçu pose ses salons sans `Event::Rooms` : un compte d'aperçu
        // fraîchement inscrit n'en a aucun et doit pourtant ouvrir le lien.
        self.workspace_visible()
            && self.onboarding.is_none()
            && (self.incoming_links.rooms_seen || !self.rooms.is_empty() || self.preview_mode)
    }

    fn workspace_visible(&self) -> bool {
        connection_banner::affiche_espace(&self.connection, self.session_ouverte, self.compte().is_some())
            && !self.login.holds_screen()
    }

    /// Ouvre le lien en attente dès que la session le permet ; appelé après
    /// chaque événement du backend et à la fin de l'assistant d'accueil.
    pub(super) fn open_pending_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let publie = self
            .incoming_links
            .awaiting
            .as_ref()
            .and_then(|(_, room, _)| joined_room(&self.rooms, room));
        if let (Some(room), Some((_, _, pending))) = (publie, self.incoming_links.awaiting.take()) {
            self.open_joined_link(room, &pending.link, window, cx);
        }
        if self.incoming_links.pending.is_none() || !self.links_ready() {
            return;
        }
        // L'espace de travail s'affiche dès la reconnexion, avant que la
        // session puisse interroger le serveur : le lien attend « connecté ».
        if self.incoming_links.pending.as_ref().is_some_and(|pending| self.needs_server(&pending.link))
            && matches!(self.connection, EtatConnexion::Connexion)
        {
            return;
        }
        let Some(pending) = self.incoming_links.pending.take() else {
            return;
        };
        self.incoming_links.save(&self.backend.directory);
        self.forget_preview_bounds("pending-link");
        let Ok(address) = crate::backend::adresse_espace(&pending.link) else {
            return;
        };
        if let Some(room) = joined_room(&self.rooms, &address.adresse) {
            self.open_joined_link(room, &pending.link, window, cx);
            return;
        }
        // Invitation reçue à cet Espace : sa carte, pas Découvrir.
        if self.invited_space(&address.adresse) {
            self.open_invited_link(address.adresse, &pending.link, window, cx);
            return;
        }
        // Un alias ne dit pas son salon, et la liste locale peut ne pas être
        // encore publiée : le serveur dit où mène le lien, et
        // `link_target_event` reprend avec la réponse. Serveur injoignable :
        // Découvrir tout de suite, le lien y reste prérempli.
        if self.needs_server(&pending.link) && matches!(self.connection, EtatConnexion::Connecte { .. }) {
            let id = self.next_request();
            self.backend.dispatch(Action::Query {
                id,
                kind: Query::LinkTarget,
                room: String::new(),
                term: pending.link.clone(),
            });
            self.incoming_links.resolving = Some((id, pending));
            return;
        }
        self.open_link_in_discover(&pending.link, window, cx);
    }

    /// Salon ou alias absent de la liste locale : seul le serveur sait s'il
    /// est rejoint.
    fn needs_server(&self, link: &str) -> bool {
        !self.preview_mode
            && crate::backend::adresse_espace(link).is_ok_and(|address| {
                address.adresse.starts_with(['#', '!']) && joined_room(&self.rooms, &address.adresse).is_none()
            })
    }

    /// Réponse à la résolution d'un alias ; `true` si l'événement lui revenait.
    pub(super) fn link_target_event(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (id, data, error) = match event {
            Event::Completed { id, data } => (*id, Some(data), None),
            Event::Failed { id: Some(id), message } => (*id, None, Some(message)),
            _ => return false,
        };
        let Some((_, pending)) = self.incoming_links.resolving.take_if(|(expected, _)| *expected == id) else {
            return false;
        };
        match (data, error) {
            (Some(data), _) => log::info!(
                "[Sion][liens] {} mène à {} ({})",
                pending.link,
                data["room"].as_str().unwrap_or("?"),
                data["membership"].as_str().unwrap_or("jamais vu")
            ),
            (None, Some(message)) => log::warn!("[Sion][liens] {} non résolu : {message}", pending.link),
            _ => {}
        }
        let rejoint = data
            .filter(|data| data["membership"] == "join")
            .and_then(|data| data["room"].as_str())
            .map(str::to_owned);
        match rejoint.as_deref().map(|room| (room, joined_room(&self.rooms, room))) {
            Some((_, Some(room))) => self.open_joined_link(room, &pending.link, window, cx),
            // Rejoint, mais la liste locale n'est pas encore publiée (lien
            // qui a lancé Sion) : il s'ouvre dès qu'elle l'est.
            Some((room, None)) => self.await_joined_link(id, room.to_owned(), pending, window, cx),
            None => {
                let invitation = data
                    .filter(|data| data["membership"] == "invite")
                    .and_then(|data| data["room"].as_str())
                    .filter(|room| self.invited_space(room))
                    .map(str::to_owned);
                match invitation {
                    Some(space) => self.open_invited_link(space, &pending.link, window, cx),
                    // Pas membre, ou serveur muet : Découvrir, où « Rejoindre »
                    // redemandera et donnera l'erreur s'il le faut.
                    None => self.open_link_in_discover(&pending.link, window, cx),
                }
            }
        }
        true
    }

    /// Attend la publication d'un salon rejoint ; Découvrir après
    /// `AWAIT_PUBLICATION` si la liste ne vient pas.
    fn await_joined_link(&mut self, id: u64, room: String, pending: PendingLink, window: &mut Window, cx: &mut Context<Self>) {
        self.incoming_links.awaiting = Some((id, room, pending));
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(AWAIT_PUBLICATION).await;
            let _ = view.update_in(cx, |this, window, cx| {
                if let Some((_, _, pending)) = this.incoming_links.awaiting.take_if(|(attendu, _, _)| *attendu == id) {
                    log::warn!("[Sion][liens] {} : salon toujours absent de la liste, Découvrir", pending.link);
                    this.open_link_in_discover(&pending.link, window, cx);
                }
            });
        })
        .detach();
    }

    fn open_invited_link(&mut self, space: String, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.overlay.as_ref().map(|o| &o.kind), Some(OverlayKind::Page(Page::Discover))) {
            self.overlay = None;
            self.previous_overlay = None;
        }
        self.open_space_dialog(space, spaces::SpaceTab::General, window, cx);
        self.log_preview_link(link, "invitation");
    }

    fn open_joined_link(&mut self, room: Salon, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        let room = if room.is_soundboard { library_space(&self.rooms, &room).unwrap_or(room) } else { room };
        // Découvrir, resté ouvert sur un lien précédent, cacherait le salon.
        if matches!(self.overlay.as_ref().map(|o| &o.kind), Some(OverlayKind::Page(Page::Discover))) {
            self.overlay = None;
            self.previous_overlay = None;
        }
        if room.is_space {
            self.act(UiAction::Space(Some(room.id.clone())), window, cx);
            self.log_preview_link(link, "space");
        } else {
            let space = space_for_room(&self.rooms, &room, self.preferences.active_space.as_deref());
            if self.preferences.active_space != space {
                self.act(UiAction::Space(space), window, cx);
            }
            self.act(UiAction::Room(room.id.clone()), window, cx);
            self.log_preview_link(link, "room");
        }
        cx.notify();
    }

    /// Pas encore membre : « Rejoindre » prérempli dans Découvrir ; le
    /// serveur tranchera entre salon, espace et demande.
    fn open_link_in_discover(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_page(Page::Discover, window, cx);
        if let Some(directory) = &mut self.directory {
            if directory.address_request.is_none() {
                directory.address_result = None;
                let value = link.to_owned();
                directory
                    .address
                    .update(cx, |input, cx| input.set_value(value, window, cx));
            }
        }
        self.log_preview_link(link, "discover");
        cx.notify();
    }

    pub(super) fn forget_pending_link(&mut self) {
        self.incoming_links.pending = None;
        self.incoming_links.save(&self.backend.directory);
        self.forget_preview_bounds("pending-link");
    }

    /// Rappel sur l'écran de connexion : le lien attend la session.
    pub(super) fn render_pending_link_notice(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(pending) = self.incoming_links.pending.as_ref().filter(|_| !self.workspace_visible()) else {
            self.forget_preview_bounds("pending-link");
            return div().into_any_element();
        };
        let p = self.palette;
        let viewport = window.viewport_size();
        let view_width = f32::from(viewport.width);
        let width = 440_f32.min(view_width - 32.).max(240.);
        // Centré sous le formulaire de connexion (le volet de gauche n'est
        // pas une zone de saisie), sinon dans la fenêtre.
        let center = self
            .module_bounds
            .borrow()
            .get("login-form")
            .map(|form| f32::from(form.left()) + f32::from(form.size.width) / 2.)
            .unwrap_or(view_width / 2.);
        let left = (center - width / 2.).clamp(8., (view_width - width - 8.).max(8.));
        let forget_tip = t("gpui.links.forget");
        div()
            .id("pending-link")
            .absolute()
            .left(px(left))
            .bottom(px(20.))
            .w(px(width))
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(14.))
            .py(px(12.))
            .rounded(px(14.))
            .border_1()
            .border_color(p.accent)
            .bg(p.card)
            .shadow_lg()
            .occlude()
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(34.))
                    .rounded_full()
                    .bg(p.accent_container)
                    .text_color(p.on_accent_container)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Link).size(px(16.))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(t("gpui.links.pendingTitle").to_owned()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(relative(1.35))
                            .text_color(p.muted)
                            .child(pending_label(&pending.link)),
                    ),
            )
            .child(
                self.bare_control("pending-link-forget", UiAction::PendingLinkForget, cx)
                    .size(px(26.))
                    .rounded(px(7.))
                    .text_color(p.muted)
                    .hover(move |style| style.bg(p.highest))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(forget_tip).build(window, cx)
                    })
                    .child(Icon::new(IconName::X).size(px(14.)))
                    .child(self.record_bounds("pending-link-forget")),
            )
            .child(self.record_bounds("pending-link"))
            .into_any_element()
    }

    /// Harnais : chaque lien reçu et ce qu'il est devenu.
    fn log_preview_link(&self, link: &str, outcome: &str) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            use std::io::Write;
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.backend.directory.join("preview-links.jsonl"))
            {
                let _ = writeln!(file, "{}", json!({ "link": link, "outcome": outcome }));
            }
        }
        #[cfg(not(debug_assertions))]
        let _ = (link, outcome);
    }
}

#[cfg(test)]
mod tests {
    use super::{fresh, library_space, space_for_room, IncomingLinks, PendingLink, PENDING_LIFETIME_MS};
    use sion_matrix::Salon;

    fn salon(id: &str, space: bool, children: &[&str], dm: bool) -> Salon {
        Salon {
            id: id.into(),
            name: id.into(),
            topic: None,
            icon: None,
            has_voice: false,
            voice_users: Vec::new(),
            created_at: 0,
            last_activity: 0,
            is_dm: dm,
            dm_user_id: None,
            dm_avatar_url: None,
            is_soundboard: false,
            is_space: space,
            space_children: children.iter().map(|child| (*child).into()).collect(),
            common_room_ids: Vec::new(),
            membership: "join".into(),
            board_room_id: None,
            is_transcript: false,
            transcript_parent: None,
            knock_requests: 0,
            invited_by: None,
        }
    }

    #[test]
    fn une_bibliotheque_de_sons_mene_a_son_espace() {
        let mut library = salon("!sons", false, &[], false);
        library.is_soundboard = true;
        let mut proprietaire = salon("!equipe", true, &[], false);
        proprietaire.board_room_id = Some("!sons".into());
        let voisin = salon("!voisin", true, &["!sons"], false);
        let rooms = vec![voisin.clone(), proprietaire, library.clone()];
        assert_eq!(library_space(&rooms, &library).map(|s| s.id), Some("!equipe".into()));
        let sans_proprietaire = vec![voisin, library.clone()];
        assert_eq!(library_space(&sans_proprietaire, &library).map(|s| s.id), Some("!voisin".into()));
        assert_eq!(library_space(std::slice::from_ref(&library), &library), None);
    }

    #[test]
    fn the_room_opens_in_a_space_that_shows_it() {
        let rooms = vec![
            salon("!a", true, &["!salon"], false),
            salon("!b", true, &["!salon", "!autre"], false),
            salon("!salon", false, &[], false),
            salon("!seul", false, &[], false),
            salon("!mp", false, &[], true),
        ];
        let room = |id: &str| rooms.iter().find(|room| room.id == id).unwrap().clone();
        // L'espace courant le contient : on y reste.
        assert_eq!(space_for_room(&rooms, &room("!salon"), Some("!b")).as_deref(), Some("!b"));
        // Sinon le premier espace qui le contient.
        assert_eq!(space_for_room(&rooms, &room("!salon"), Some("@dm")).as_deref(), Some("!a"));
        // Hors de tout espace : la vue de tous les salons.
        assert_eq!(space_for_room(&rooms, &room("!seul"), Some("!a")), None);
        assert_eq!(space_for_room(&rooms, &room("!mp"), None).as_deref(), Some("@dm"));
    }

    #[test]
    fn a_pending_link_survives_a_restart_for_a_week_only() {
        let directory = tempfile::tempdir().unwrap();
        let now = 1_800_000_000_000;
        let mut links = IncomingLinks::default();
        links.pending = Some(PendingLink {
            link: "https://join.sionchat.fr/#/!a:sionchat.fr?via=sionchat.fr".into(),
            received_at: now,
        });
        links.save(directory.path());
        assert_eq!(IncomingLinks::load(directory.path(), now + 1000).pending, links.pending);
        assert_eq!(IncomingLinks::load(directory.path(), now + PENDING_LIFETIME_MS).pending, None);
        assert!(!directory.path().join(super::PENDING_FILE).exists(), "un lien périmé est effacé");
        assert!(!fresh(
            &PendingLink { link: "https://example.com/".into(), received_at: now },
            now
        ));
    }
}
