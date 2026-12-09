//! Liens d'invitation reçus du système (deep_links.rs) : navigateur, page
//! https://join.sionchat.fr ou relancement de Sion avec un lien.
//!
//! - Salon ou espace déjà rejoint : Sion y va directement.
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
        }
    }

    fn save(&self, directory: &std::path::Path) {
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
        if self.incoming_links.pending.is_none() || !self.links_ready() {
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
        let joined = self
            .rooms
            .iter()
            .find(|room| room.id == address.adresse && room.membership == "join")
            .cloned();
        if let Some(room) = joined {
            if room.is_space {
                self.act(UiAction::Space(Some(room.id.clone())), window, cx);
                self.log_preview_link(&pending.link, "space");
            } else {
                let space = space_for_room(&self.rooms, &room, self.preferences.active_space.as_deref());
                if self.preferences.active_space != space {
                    self.act(UiAction::Space(space), window, cx);
                }
                self.act(UiAction::Room(room.id.clone()), window, cx);
                self.log_preview_link(&pending.link, "room");
            }
            cx.notify();
            return;
        }
        // Pas encore membre (ou alias) : « Rejoindre » prérempli dans
        // Découvrir ; le serveur tranchera entre salon, espace et demande.
        self.open_page(Page::Discover, window, cx);
        if let Some(directory) = &mut self.directory {
            if directory.address_request.is_none() {
                directory.address_result = None;
                let link = pending.link.clone();
                directory
                    .address
                    .update(cx, |input, cx| input.set_value(link, window, cx));
            }
        }
        self.log_preview_link(&pending.link, "discover");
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
    use super::{fresh, space_for_room, IncomingLinks, PendingLink, PENDING_LIFETIME_MS};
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
