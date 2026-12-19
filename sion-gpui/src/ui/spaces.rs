//! Fenêtre « Gérer l'Espace » : les six onglets du client Tauri, branchés sur
//! le menu contextuel des espaces et sur la page de gestion existante.
//!
//! Le noyau ne connaît pas cet écran : chaque action passe par une `Query` ou
//! une `Mutation` du backend, jamais par un appel direct depuis l'exécuteur
//! GPUI (une requête réseau y paniquerait). Toute donnée reçue est rangée avec
//! l'identifiant de l'espace qui l'a demandée : une réponse tardive pour un
//! autre espace est ignorée au lieu d'être affichée.

use super::*;
use super::components::DialogButton;

/// Onglets de la fenêtre, dans l'ordre du client Tauri.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SpaceTab {
    General,
    Rooms,
    Library,
    Members,
    Conservation,
    Access,
}

impl SpaceTab {
    pub(super) const ALL: [SpaceTab; 6] = [
        Self::General,
        Self::Rooms,
        Self::Library,
        Self::Members,
        Self::Conservation,
        Self::Access,
    ];

    /// Identifiant stable des onglets, repris par la vérification graphique.
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Rooms => "rooms",
            Self::Library => "library",
            Self::Members => "members",
            Self::Conservation => "conservation",
            Self::Access => "access",
        }
    }

    pub(super) fn parse(id: &str) -> Self {
        match id {
            "rooms" => Self::Rooms,
            "library" => Self::Library,
            "members" => Self::Members,
            "conservation" => Self::Conservation,
            "access" => Self::Access,
            _ => Self::General,
        }
    }

    /// Clés partagées du client Tauri : aucune clé native n'est nécessaire.
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::General => t("spaces.general"),
            Self::Rooms => t("spaces.rooms"),
            Self::Library => t("spaces.library"),
            Self::Members => t("spaces.members"),
            Self::Conservation => t("conservation.title"),
            Self::Access => t("spaces.access"),
        }
    }

    pub(super) fn icon(self) -> IconName {
        match self {
            Self::General => IconName::Settings,
            Self::Rooms => IconName::Hash,
            Self::Library => IconName::Soundboard,
            Self::Members => IconName::Users,
            Self::Conservation => IconName::History,
            Self::Access => IconName::Link,
        }
    }
}

/// Requête en cours pour la fenêtre d'espace. Les mutations partagent la même
/// table : une seule réponse à la fois, comme le formulaire Tauri qui désactive
/// ses contrôles pendant `spaces.working`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SpaceRequest {
    Overview,
    Rooms,
    Library,
    Conservation,
    Directory,
    /// Personnes déjà côtoyées : suggestions de l'invitation.
    Known,
    Mutation,
}

/// État complet de la fenêtre. Les caches portent l'identifiant de l'espace :
/// `(espace, valeur)`, jetés dès que la fenêtre vise un autre espace.
pub(super) struct SpaceDialog {
    pub space: String,
    pub tab: SpaceTab,
    pub busy: bool,
    /// Ligne de statut : (message, erreur).
    pub status: Option<(String, bool)>,
    pub overview: Option<(String, Value)>,
    pub rooms: Option<(String, Value)>,
    pub library: Option<(String, Value)>,
    pub conservation: Option<(String, Value)>,
    pub conservation_preview: Option<(String, Value)>,
    pub directory: Option<(String, Value)>,
    /// Terme de la recherche d'annuaire qui a produit `directory`.
    pub directory_term: String,
    /// Personnes déjà côtoyées, indépendantes de l'espace.
    pub known: Option<Value>,
    /// Frappe en cours dans la recherche : seule la dernière lance l'annuaire.
    pub invite_typing: u64,
    /// Abonnements gardés en vie avec la fenêtre.
    _subscriptions: Vec<Subscription>,
    pub pending: HashMap<u64, SpaceRequest>,
    pub name: Entity<InputState>,
    pub description: Entity<TextareaState>,
    pub room_name: Entity<InputState>,
    pub invite_term: Entity<InputState>,
    /// (identifiant, nom affiché) du profil choisi pour une invitation.
    pub invite_choice: Option<(String, String)>,
    pub room_voice: bool,
    pub room_common: bool,
    pub room_encrypted: bool,
    /// Salon existant choisi dans la liste déroulante, et son ouverture.
    pub link_choice: Option<String>,
    pub link_menu: bool,
    pub library_list: usize,
    pub library_target: Option<Value>,
    pub library_ban: bool,
    pub library_reason: Entity<InputState>,
    pub confirm_leave: bool,
    /// Quitter aussi les salons de l'espace (case de `DepartEspace`).
    pub leave_with_rooms: bool,
    pub leave_selection: HashSet<String>,
    pub conservation_unlimited: bool,
    pub conservation_days: Entity<InputState>,
    /// Ouverte par « Inviter quelqu'un sans compte » : l'onglet Membres
    /// commence par « Pas encore de compte ? ».
    pub newcomer_first: bool,
}

impl SpaceDialog {
    fn new(
        space: String,
        tab: SpaceTab,
        name: String,
        topic: String,
        window: &mut Window,
        cx: &mut Context<SionApp>,
    ) -> Self {
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(name)
                .placeholder(t("spaces.name"))
        });
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .default_value(topic)
                .placeholder(t("spaces.description"))
                .auto_grow(3, 7)
        });
        let room_name = cx.new(|cx| InputState::new(window, cx).placeholder(t("spaces.roomName")));
        let invite_term = cx
            .new(|cx| InputState::new(window, cx).placeholder(t("spaces.searchMemberPlaceholder")));
        // Les suggestions se filtrent à chaque frappe ; l'annuaire du serveur
        // suit après une pause, comme Tauri, ou tout de suite sur Entrée.
        let subscriptions = vec![cx.subscribe_in(
            &invite_term,
            window,
            |this, _, event: &InputEvent, _, cx| {
                match event {
                    InputEvent::PressEnter { secondary: false, .. } => this.space_invite_search(cx),
                    InputEvent::Change => {
                        let Some(dialog) = &mut this.space_dialog else {
                            return;
                        };
                        dialog.invite_typing += 1;
                        let frappe = dialog.invite_typing;
                        cx.spawn(async move |view, cx| {
                            cx.background_executor().timer(Duration::from_millis(250)).await;
                            let _ = view.update(cx, |this, cx| {
                                if this.space_dialog.as_ref().is_some_and(|dialog| dialog.invite_typing == frappe) {
                                    this.space_invite_search(cx);
                                }
                            });
                        })
                        .detach();
                    }
                    _ => return,
                }
                cx.notify();
            },
        )];
        let conservation_days = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("30")
                .placeholder(t("conservation.customDays"))
        });
        let library_reason =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("spaces.libraryReason")));
        Self {
            space,
            tab,
            busy: false,
            status: None,
            overview: None,
            rooms: None,
            library: None,
            conservation: None,
            conservation_preview: None,
            directory: None,
            directory_term: String::new(),
            known: None,
            invite_typing: 0,
            _subscriptions: subscriptions,
            pending: HashMap::new(),
            name: name_input,
            description,
            room_name,
            invite_term,
            invite_choice: None,
            room_voice: false,
            room_common: true,
            room_encrypted: false,
            link_choice: None,
            link_menu: false,
            library_list: 0,
            library_target: None,
            library_ban: false,
            library_reason,
            confirm_leave: false,
            leave_with_rooms: true,
            leave_selection: HashSet::new(),
            newcomer_first: false,
            conservation_unlimited: false,
            conservation_days,
        }
    }

    /// Valeur mise en cache pour cet espace uniquement.
    fn cached<'a>(&'a self, cache: &'a Option<(String, Value)>) -> Option<&'a Value> {
        cache
            .as_ref()
            .filter(|(espace, _)| espace == &self.space)
            .map(|(_, valeur)| valeur)
    }

    pub(super) fn gestion(&self) -> bool {
        self.cached(&self.overview)
            .and_then(|v| v.get("gestion"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }
}

// ── Aides pures (testées sans interface) ────────────────────────────────────

/// `encodeURIComponent` : mêmes caractères laissés tels quels, pour que le lien
/// copié soit identique à celui du client Tauri.
pub(super) fn space_percent_encode(valeur: &str) -> String {
    let mut sortie = String::new();
    for octet in valeur.bytes() {
        let caractere = octet as char;
        if caractere.is_ascii_alphanumeric() || "-_.!~*'()".contains(caractere) {
            sortie.push(caractere);
        } else {
            sortie.push_str(&format!("%{octet:02X}"));
        }
    }
    sortie
}

/// Lien d'invitation : le format `matrix.to` de Tauri (`lienEspace`) avec les
/// serveurs de routage, mais sur la page Sion (`LIEN_SION`), qui propose
/// Sion Client d'abord puis les autres applications Matrix.
pub(super) fn space_link(espace: &str, serveurs: &[String]) -> String {
    let mut lien = format!("{}#/{}", crate::backend::LIEN_SION, space_percent_encode(espace));
    let via: Vec<String> = serveurs
        .iter()
        .filter(|serveur| !serveur.is_empty())
        .map(|serveur| format!("via={}", space_percent_encode(serveur)))
        .collect();
    if !via.is_empty() {
        lien.push('?');
        lien.push_str(&via.join("&"));
    }
    lien
}

/// Serveurs de routage du lien : le mien puis ceux du vocal, trois au plus.
pub(super) fn space_servers(utilisateur: &str, room: Option<&Salon>) -> Vec<String> {
    let mut candidats: Vec<&str> = Vec::new();
    if !utilisateur.is_empty() {
        candidats.push(utilisateur);
    }
    if let Some(room) = room {
        candidats.extend(room.voice_users.iter().map(|membre| membre.id.as_str()));
    }
    let mut domaines: Vec<String> = Vec::new();
    for id in candidats {
        if let Some((_, domaine)) = id.split_once(':') {
            if !domaines.iter().any(|connu| connu == domaine) {
                domaines.push(domaine.to_owned());
            }
        }
    }
    domaines.truncate(3);
    domaines
}

/// Un enfant de l'espace tel que la hiérarchie le présente.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SpaceChild {
    pub room_id: String,
    pub name: String,
    pub join_rule: String,
    pub via: Vec<String>,
}

/// Enfants de l'espace (`children_state`), hors sous-espaces, comme le filtre
/// `GestionEspaces.tsx`.
pub(super) fn space_children(hierarchie: Option<&Value>, espace: &str) -> Vec<SpaceChild> {
    let Some(hierarchie) = hierarchie else {
        return Vec::new();
    };
    let Some(rooms) = hierarchie.get("rooms").and_then(Value::as_array) else {
        return Vec::new();
    };
    let racine = rooms
        .iter()
        .find(|room| room.get("room_id").and_then(Value::as_str) == Some(espace));
    let liens = racine
        .and_then(|room| room.get("children_state"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut enfants = Vec::new();
    for room in rooms {
        let room_id = room
            .get("room_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if room_id.is_empty() || room_id == espace {
            continue;
        }
        if room.get("room_type").and_then(Value::as_str) == Some("m.space") {
            continue;
        }
        // Seuls les salons réellement listés comme enfants comptent.
        let lien = liens.iter().find(|lien| {
            lien.get("state_key").and_then(Value::as_str) == Some(room_id)
                && lien.get("type").and_then(Value::as_str) == Some("m.space.child")
        });
        let Some(lien) = lien else {
            continue;
        };
        let via = lien
            .pointer("/content/via")
            .and_then(Value::as_array)
            .map(|via| {
                via.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        enfants.push(SpaceChild {
            room_id: room_id.to_owned(),
            name: room
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(room_id)
                .to_owned(),
            join_rule: room
                .get("join_rule")
                .and_then(Value::as_str)
                .unwrap_or("invite")
                .to_owned(),
            via,
        });
    }
    enfants.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.room_id.cmp(&b.room_id))
    });
    enfants
}

/// Salons rejoignables hors espace (`candidats` de GestionEspaces).
pub(super) fn space_candidates(
    rooms: &[Salon],
    espace: &str,
    hierarchie: Option<&Value>,
) -> Vec<(String, String)> {
    let enfants: HashSet<String> = space_children(hierarchie, espace)
        .into_iter()
        .map(|enfant| enfant.room_id)
        .collect();
    let mut candidats: Vec<(String, String)> = rooms
        .iter()
        .filter(|room| {
            !super::salon_masque(room)
                && !room.is_space
                && !room.is_dm
                && !room.is_soundboard
                && room.membership != "invite"
                && room.id != espace
                && !enfants.contains(&room.id)
        })
        .map(|room| (room.id.clone(), room.name.clone()))
        .collect();
    candidats.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    candidats
}

/// Rôle affiché d'un niveau Matrix : 0 membre, 50 modérateur, 100 admin.
pub(super) fn space_role_level(power: i64) -> i64 {
    if power >= 100 {
        100
    } else if power >= 50 {
        50
    } else {
        0
    }
}

pub(super) fn space_role_label(power: i64) -> &'static str {
    match space_role_level(power) {
        100 => t("spaces.admin"),
        50 => t("spaces.moderator"),
        _ => t("spaces.member"),
    }
}

/// Nom d'action écrit par l'aperçu pour chaque mutation d'espace.
#[cfg(any(debug_assertions, test))]
pub(super) fn space_action_name(kind: &Mutation) -> &'static str {
    match kind {
        Mutation::SpaceJoin => "join",
        Mutation::SpaceUnlink => "unlink",
        Mutation::SpaceLink => "link",
        Mutation::SpaceCreateRoom => "create-room",
        Mutation::SpaceRole => "role",
        Mutation::SpaceInvite => "invite",
        Mutation::RoomJoinRule => "join-rule",
        Mutation::DirectoryVisibility => "directory",
        Mutation::Kick => "kick",
        Mutation::SpaceEdit => "edit",
        Mutation::SpaceLibraryCreate => "library-create",
        Mutation::SpaceLibraryInvite => "library-invite",
        Mutation::SpaceLibraryModerate => "library-moderate",
        Mutation::SpaceLeave => "leave",
        Mutation::Leave => "leave",
        Mutation::ConservationPreview => "conservation-preview",
        Mutation::ConservationSave => "conservation-save",
        _ => "other",
    }
}

/// Une ligne du plan de départ : salon rejoint de l'espace, partagé ou non.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DepartureRoom {
    pub id: String,
    pub name: String,
    pub is_space: bool,
    pub is_soundboard: bool,
    pub shared_with: Vec<String>,
}

/// Salons quittés avec l'espace (`planDepartEspace`) : l'espace lui-même, ses
/// enfants rejoints, et les espaces qui le contiennent déjà.
pub(super) fn space_departure_plan(rooms: &[Salon], espace: &str) -> Vec<DepartureRoom> {
    let Some(courant) = rooms.iter().find(|room| room.id == espace) else {
        return Vec::new();
    };
    let mut plan = Vec::new();
    for room in rooms {
        let concerne = room.id == espace
            || (room.membership == "join" && courant.space_children.contains(&room.id));
        if !concerne || room.id == espace && room.membership == "invite" {
            continue;
        }
        let partage: Vec<String> = rooms
            .iter()
            .filter(|autre| autre.is_space && autre.id != espace)
            .filter(|autre| autre.space_children.contains(&room.id))
            .map(|autre| autre.name.clone())
            .collect();
        plan.push(DepartureRoom {
            id: room.id.clone(),
            name: room.name.clone(),
            is_space: room.is_space,
            is_soundboard: room.is_soundboard,
            shared_with: partage,
        });
    }
    plan.sort_by(|a, b| {
        (a.id != espace)
            .cmp(&(b.id != espace))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    plan
}

/// Invitations en attente : `m.room.member` en `invite`, hors membres rejoints.
pub(super) fn space_pending_invitations(overview: Option<&Value>) -> Vec<(String, String)> {
    overview
        .and_then(|v| v.get("invitations"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|invitation| {
            let id = invitation.get("userId").and_then(Value::as_str)?;
            let nom = invitation
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or(id);
            Some((id.to_owned(), nom.to_owned()))
        })
        .collect()
}

// ── Ouverture, réponses et mutations ───────────────────────────────────────

impl SionApp {
    pub(super) fn open_space_dialog(
        &mut self,
        space: String,
        tab: SpaceTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Les rectangles de l'ancienne fenêtre (ou de l'onglet précédent) ne
        // doivent pas survivre : le vérificateur les lirait comme présents.
        self.clear_space_bounds();
        let (nom, sujet) = self
            .rooms
            .iter()
            .find(|room| room.id == space)
            .map(|room| (room.name.clone(), room.topic.clone().unwrap_or_default()))
            .unwrap_or_default();
        self.space_menu = None;
        self.space_browse = None;
        // Une invitation n'a que sa carte : les lectures de gestion d'un
        // Espace pas encore rejoint ne donneraient qu'un refus du serveur.
        let invitation = self.rooms.iter().any(|room| room.id == space && room.membership == "invite");
        self.space_dialog = Some(SpaceDialog::new(space, tab, nom, sujet, window, cx));
        if !invitation {
            self.space_request(SpaceRequest::Overview);
            self.space_request(SpaceRequest::Rooms);
            if tab == SpaceTab::Members {
                self.space_request(SpaceRequest::Known);
                if let Some(space) = self.space_dialog.as_ref().map(|dialog| dialog.space.clone()) {
                    self.asks_open_space(&space, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// « Choisir des salons » de cet Espace, sélection et erreurs remises à
    /// zéro. Tauri remplace la vue « Gérer l'Espace » par le parcours
    /// (`GestionEspaces.tsx:45`) : garder la fenêtre de gestion ouverte
    /// laisserait son voile et son panneau au-dessus de la liste, qui ne
    /// serait ni lisible ni cliquable.
    pub(super) fn open_space_browse(&mut self, espace: String) {
        if self.space_dialog.is_some() {
            self.close_space_dialog();
        }
        self.space_browse = Some(espace);
        self.space_selection.clear();
        self.space_join_request = None;
        self.space_join_pending = false;
        self.space_join_error = None;
        self.space_joined_rooms.clear();
    }

    pub(super) fn close_space_dialog(&mut self) {
        self.clear_space_bounds();
        self.asks_release();
        self.space_dialog = None;
        self.space_browse = None;
        self.space_rooms = None;
        self.space_selection.clear();
        self.space_join_request = None;
        self.space_join_pending = false;
        self.space_join_error = None;
        self.space_joined_rooms.clear();
    }

    /// Purge la trace des rectangles de la fenêtre d'espace. Elle est refaite
    /// au prochain rendu ; sans cela, un onglet fermé laisserait ses clés et
    /// `preview-layout.json` mentirait au vérificateur.
    fn clear_space_bounds(&self) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.module_bounds
                .borrow_mut()
                .retain(|cle, _| !cle.starts_with("space-"));
        }
    }

    fn space_forced(&mut self) {
        if let Some(dialog) = &mut self.space_dialog {
            dialog.overview = None;
            dialog.rooms = None;
            dialog.library = None;
            dialog.conservation = None;
            dialog.conservation_preview = None;
        }
    }

    /// Demande la donnée d'un onglet, ou la recharge si elle manque.
    pub(super) fn space_request(&mut self, kind: SpaceRequest) {
        let Some(dialog) = &self.space_dialog else {
            return;
        };
        let space = dialog.space.clone();
        let deja = match kind {
            SpaceRequest::Overview => dialog.cached(&dialog.overview).is_some(),
            SpaceRequest::Rooms => dialog.cached(&dialog.rooms).is_some(),
            SpaceRequest::Library => dialog.cached(&dialog.library).is_some(),
            SpaceRequest::Conservation => dialog.cached(&dialog.conservation).is_some(),
            SpaceRequest::Directory => dialog.cached(&dialog.directory).is_some(),
            SpaceRequest::Known => dialog.known.is_some(),
            SpaceRequest::Mutation => true,
        };
        if deja {
            return;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let valeur = match kind {
                SpaceRequest::Overview => space_fixture(&space),
                SpaceRequest::Rooms => space_rooms_fixture(&space),
                SpaceRequest::Library => space_library_fixture(&space),
                SpaceRequest::Conservation => space_conservation_fixture(),
                SpaceRequest::Known => space_known_fixture(),
                SpaceRequest::Directory | SpaceRequest::Mutation => Value::Null,
            };
            if let Some(dialog) = &mut self.space_dialog {
                match kind {
                    SpaceRequest::Known => dialog.known = Some(valeur),
                    SpaceRequest::Overview => dialog.overview = Some((space, valeur)),
                    SpaceRequest::Rooms => dialog.rooms = Some((space, valeur)),
                    SpaceRequest::Library => dialog.library = Some((space, valeur)),
                    SpaceRequest::Conservation => dialog.conservation = Some((space, valeur)),
                    _ => {}
                }
            }
            return;
        }
        let id = self.next_request();
        let query = match kind {
            SpaceRequest::Overview => Query::SpaceOverview,
            SpaceRequest::Rooms => Query::SpaceHierarchy,
            SpaceRequest::Library => Query::SpaceLibrary,
            SpaceRequest::Conservation => Query::Conservation,
            SpaceRequest::Directory => Query::Directory,
            SpaceRequest::Known => Query::KnownPeople,
            SpaceRequest::Mutation => return,
        };
        let terme = self
            .space_dialog
            .as_ref()
            .map(|dialog| dialog.directory_term.clone())
            .unwrap_or_default();
        if let Some(dialog) = &mut self.space_dialog {
            dialog.pending.insert(id, kind);
            dialog.busy = true;
        }
        self.backend.dispatch(Action::Query {
            id,
            kind: query,
            room: space,
            term: terme,
        });
    }

    /// Réponse attendue par la fenêtre : renvoie `true` si l'événement lui
    /// appartenait, pour ne pas le laisser au formulaire ou à la page.
    pub(super) fn space_event(&mut self, event: &Event) -> bool {
        let (id, data, erreur) = match event {
            Event::Completed { id, data } => (*id, Some(data.clone()), None),
            Event::Failed {
                id: Some(id),
                message,
            } => (*id, None, Some(message.clone())),
            _ => return false,
        };
        let Some(kind) = self
            .space_dialog
            .as_mut()
            .and_then(|dialog| dialog.pending.remove(&id))
        else {
            return false;
        };
        let espace = match &self.space_dialog {
            Some(dialog) => dialog.space.clone(),
            None => return false,
        };
        let mut mutation = false;
        if let Some(dialog) = &mut self.space_dialog {
            dialog.busy = !dialog.pending.is_empty();
            match kind {
                SpaceRequest::Overview => {
                    if let Some(data) = data.clone() {
                        dialog.overview = Some((espace.clone(), data));
                    }
                }
                SpaceRequest::Rooms => {
                    if let Some(data) = data.clone() {
                        dialog.rooms = Some((espace.clone(), data));
                    }
                }
                SpaceRequest::Library => {
                    if let Some(data) = data.clone() {
                        dialog.library = Some((espace.clone(), data));
                    }
                }
                SpaceRequest::Conservation => {
                    if let Some(data) = data.clone() {
                        dialog.conservation = Some((espace.clone(), data));
                    }
                }
                SpaceRequest::Directory => {
                    if let Some(data) = data.clone() {
                        dialog.directory = Some((espace.clone(), data));
                    }
                }
                SpaceRequest::Known => {
                    if let Some(data) = data.clone() {
                        dialog.known = Some(data);
                    }
                }
                SpaceRequest::Mutation => mutation = true,
            }
            // Des suggestions manquantes n'empêchent pas la recherche.
            if let Some(message) = erreur.clone().filter(|_| kind != SpaceRequest::Known) {
                dialog.status = Some((message, true));
            }
        }
        if mutation {
            if erreur.is_none() {
                self.space_status(t("spaces.saved").to_owned(), false);
                // Un départ ferme la fenêtre ; les autres mutations relisent
                // l'espace (nom, rôles, salons, bibliothèque).
                if data.as_ref().and_then(|data| data.get("left")).is_some() {
                    self.close_space_dialog();
                } else {
                    let tab = self
                        .space_dialog
                        .as_ref()
                        .map(|dialog| dialog.tab)
                        .unwrap_or(SpaceTab::General);
                    self.space_forced();
                    self.space_request(SpaceRequest::Overview);
                    self.space_request(match tab {
                        SpaceTab::Rooms => SpaceRequest::Rooms,
                        SpaceTab::Library => SpaceRequest::Library,
                        SpaceTab::Conservation => SpaceRequest::Conservation,
                        _ => SpaceRequest::Overview,
                    });
                }
            }
        }
        true
    }

    /// Espace dont j'ai reçu l'invitation, sans l'avoir encore rejoint.
    pub(super) fn invited_space(&self, id: &str) -> bool {
        self.rooms.iter().any(|room| room.id == id && room.is_space && room.membership == "invite")
    }

    /// Annonce chaque invitation d'Espace une seule fois (notification et
    /// pulsation), puis oublie celles qui ont reçu une réponse.
    pub(super) fn announce_space_invitations(&mut self, cx: &mut Context<Self>) {
        // Liste vide : démarrage ou déconnexion, elle ne dit rien des invitations.
        if self.rooms.is_empty() {
            return;
        }
        let nouvelles = unannounced_space_invitations(
            &self.rooms,
            &self.preferences.knocked,
            &self.preferences.announced_invites,
        );
        let avant = self.preferences.announced_invites.len();
        self.preferences
            .announced_invites
            .retain(|id| self.rooms.iter().any(|room| &room.id == id && room.membership == "invite"));
        let mut modifie = avant != self.preferences.announced_invites.len();
        // Sans notifications sur cette plateforme, rien n'est marqué annoncé :
        // l'invitation le sera le jour où elles existeront. L'anneau et la
        // pulsation la signalent en attendant.
        if crate::notifications::Service::SUPPORTED {
            for space in &nouvelles {
                self.notify_space_invitation(space);
                self.preferences.announced_invites.push(space.id.clone());
                modifie = true;
            }
        }
        if !nouvelles.is_empty() || !self.invite_pulse_primed {
            self.invite_pulse_primed = true;
            self.pulse_invitations(cx);
        }
        if modifie {
            self.persist();
        }
    }

    /// Quelques pulsations autour des invitations en attente, pas une boucle :
    /// une animation permanente redessinerait la fenêtre sans fin.
    pub(super) fn pulse_invitations(&mut self, cx: &mut Context<Self>) {
        if !self.rooms.iter().any(|room| room.is_space && room.membership == "invite") {
            return;
        }
        let fin = std::time::Instant::now() + INVITE_PULSE;
        self.invite_pulse_until = Some(fin);
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(INVITE_PULSE).await;
            let _ = view.update(cx, |this, cx| {
                if this.invite_pulse_until == Some(fin) {
                    this.invite_pulse_until = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// Vrai quand rien de non différé ne couvre la barre d'espaces : une page,
    /// la visionneuse ou une modale de capture se peignent dans l'arbre, et
    /// l'icône invitée, peinte après, passerait devant.
    pub(super) fn dock_uncovered(&self) -> bool {
        #[cfg(feature = "native-voice")]
        if self.camera_modal.is_some() {
            return false;
        }
        self.overlay.is_none() && self.image_gallery.is_none() && self.share_options.is_none()
    }

    /// La pulsation est en cours.
    pub(super) fn invite_pulsing(&self) -> bool {
        self.invite_pulse_until.is_some_and(|fin| fin > std::time::Instant::now())
    }

    /// Notification du bureau pour une invitation jamais annoncée ; un clic
    /// ouvre sa carte.
    pub(super) fn notify_space_invitation(&self, space: &Salon) {
        if !crate::notifications::should_notify(&self.preferences.notification_mode, true, false, false, false) {
            return;
        }
        let title = t("gpui.spaceInvitationTitle").to_owned();
        let body = match &space.invited_by {
            Some(auteur) => t_args("gpui.spaceInvitedTo", &[("name", auteur.clone()), ("space", space.name.clone())]),
            None => t_args("gpui.spaceInvitationTo", &[("space", space.name.clone())]),
        };
        let target = crate::notifications::Target {
            user: self.user_id().into(),
            room: space.id.clone(),
            event: String::new(),
        };
        let backend = self.backend.clone();
        self.backend.runtime.spawn(async move {
            if let Err(error) = backend
                .notifications
                .show(&backend.directory, backend.events.clone(), &title, &body, target)
                .await
            {
                log::warn!("Notification : {error}");
            }
        });
    }

    /// Recherche du terme saisi dans l'annuaire du serveur, à partir de
    /// deux caractères et une seule fois par terme.
    fn space_invite_search(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.space_dialog else {
            return;
        };
        let terme = dialog.invite_term.read(cx).value().trim().to_owned();
        if terme.chars().count() < 2 || (terme == dialog.directory_term && dialog.cached(&dialog.directory).is_some()) {
            return;
        }
        dialog.directory = None;
        dialog.directory_term = terme;
        self.space_request(SpaceRequest::Directory);
        cx.notify();
    }

    /// Une personne à inviter : choisie d'un clic, envoyée par le bouton.
    fn space_invite_row(
        &mut self,
        cle: &str,
        utilisateur: &Value,
        choix: &Option<(String, String)>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let id = utilisateur["userId"].as_str().unwrap_or_default().to_owned();
        let nom = utilisateur["displayName"].as_str().unwrap_or(&id).to_owned();
        let avatar = utilisateur["avatarUrl"].as_str().map(str::to_owned);
        let choisi = choix.as_ref().is_some_and(|(choix, _)| choix == &id);
        let cible = (id.clone(), nom.clone());
        div()
            .id(SharedString::from(cle.to_owned()))
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .py(px(5.))
            .rounded(px(9.))
            .when(choisi, |d| d.bg(p.high))
            .hover(|d| d.bg(p.high).cursor_pointer())
            .child(self.record_bounds(cle))
            .child(self.avatar_tile(avatar.as_deref(), &nom, 24., true))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().text_size(px(11.)).child(nom))
                    .child(div().text_size(px(9.)).text_color(p.muted).child(id)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(dialog) = &mut this.space_dialog {
                    dialog.invite_choice = Some(cible.clone());
                }
                cx.notify();
            }))
    }

    /// Écrit un statut dans la ligne du bas.
    pub(super) fn space_status(&mut self, message: String, erreur: bool) {
        if let Some(dialog) = &mut self.space_dialog {
            dialog.status = Some((message, erreur));
        }
    }

    /// Mutation d'espace : le `room` est toujours l'espace de la fenêtre.
    pub(super) fn space_mutate(
        &mut self,
        kind: Mutation,
        target: String,
        fields: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &self.space_dialog else {
            return;
        };
        if !dialog.pending.is_empty() {
            return;
        }
        let space = dialog.space.clone();
        if let Some(dialog) = &mut self.space_dialog {
            dialog.status = None;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let payload = json!({
                "action": space_action_name(&kind),
                "space": space,
                "target": target,
                "fields": fields,
            });
            if let Ok(mut fichier) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.backend.directory.join("preview-space-actions.jsonl"))
            {
                use std::io::Write as _;
                let _ = writeln!(fichier, "{payload}");
            }
            let entree = matches!(kind, Mutation::SpaceJoin) && target == space;
            self.space_preview_apply(&kind, &target, &fields, window, cx);
            if entree {
                self.start_space_entry(space, cx);
            }
            cx.notify();
            return;
        }
        let _ = window;
        let id = self.next_request();
        // Accepter l'invitation (rejoindre l'Espace lui-même, pas un de ses
        // salons) : ses salons communs suivent à la réussite.
        if matches!(kind, Mutation::SpaceJoin) && target == space {
            self.space_entry_after.insert(id, space.clone());
        }
        if let Some(dialog) = &mut self.space_dialog {
            dialog.pending.insert(id, SpaceRequest::Mutation);
            dialog.busy = true;
        }
        self.backend.dispatch(Action::Mutate {
            id,
            kind,
            room: space,
            target,
            fields,
        });
        cx.notify();
    }

    /// Effets locaux des mutations en aperçu : le serveur est absent, mais la
    /// fenêtre doit rester vivante (listes, statuts, fermeture).
    #[cfg(debug_assertions)]
    fn space_preview_apply(
        &mut self,
        kind: &Mutation,
        target: &str,
        fields: &Value,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Accès : la fixture suit le geste comme le ferait la relecture.
        if let Some(dialog) = &mut self.space_dialog {
            if let Some((_, overview)) = dialog.overview.as_mut() {
                match kind {
                    Mutation::RoomJoinRule => overview["regle_acces"] = fields["rule"].clone(),
                    Mutation::DirectoryVisibility => {
                        overview["annuaire"] = fields["visible"].clone()
                    }
                    Mutation::SpaceInvite | Mutation::Kick if fields["knock"] == true => {
                        access::drop_request(overview, "demandes", target);
                    }
                    _ => {}
                }
            }
        }
        match kind {
            Mutation::SpaceLeave | Mutation::Leave => {
                let space = self.space_dialog.as_ref().map(|d| d.space.clone());
                if let Some(space) = space {
                    if self.preferences.active_space.as_deref() == Some(space.as_str()) {
                        // Retour à l'Accueil s'il a des salons, sinon au
                        // premier autre Espace : jamais une liste vide.
                        self.preferences.active_space = None;
                        self.leave_empty_home(Some(space.as_str()));
                        self.sync_admin_scope();
                        self.persist();
                    }
                }
                self.close_space_dialog();
                cx.notify();
                return;
            }
            Mutation::SpaceUnlink => {
                if let Some(dialog) = &mut self.space_dialog {
                    if let Some((espace, rooms)) = dialog.rooms.take() {
                        let mut rooms = rooms;
                        if let Some(liste) = rooms.get_mut("rooms").and_then(Value::as_array_mut) {
                            liste.retain(|room| {
                                room.get("room_id").and_then(Value::as_str) != Some(target)
                            });
                        }
                        dialog.rooms = Some((espace, rooms));
                    }
                }
            }
            Mutation::SpaceRole => {
                let niveau = fields["level"].as_i64().unwrap_or_default();
                if let Some(dialog) = &mut self.space_dialog {
                    if let Some((espace, overview)) = dialog.overview.take() {
                        let mut overview = overview;
                        if let Some(membres) =
                            overview.get_mut("membres").and_then(Value::as_array_mut)
                        {
                            for membre in membres {
                                if membre.get("userId").and_then(Value::as_str) == Some(target) {
                                    membre["powerLevel"] = json!(niveau);
                                }
                            }
                        }
                        dialog.overview = Some((espace, overview));
                    }
                }
            }
            Mutation::SpaceEdit => {
                let nom = fields["name"].as_str().unwrap_or_default().to_owned();
                if let Some(room) = self.rooms.iter_mut().find(|room| room.id == target) {
                    room.name = nom;
                }
            }
            Mutation::SpaceCreateRoom => {
                let nom = fields["name"].as_str().unwrap_or_default().to_owned();
                let id = format!(
                    "!preview-room-{}:sion.test",
                    nom.to_lowercase().replace(' ', "-")
                );
                if let Some(dialog) = &mut self.space_dialog {
                    if let Some((espace, rooms)) = dialog.rooms.take() {
                        let mut rooms = rooms;
                        if let Some(liste) = rooms.get_mut("rooms").and_then(Value::as_array_mut) {
                            liste.push(json!({
                                "room_id": id,
                                "name": nom,
                                "join_rule": if fields["public"].as_bool() == Some(true) { "restricted" } else { "invite" },
                                "children_state": [],
                            }));
                        }
                        dialog.rooms = Some((espace, rooms));
                    }
                }
            }
            _ => {}
        }
        self.space_status(t("spaces.saved").to_owned(), false);
    }

    // ── Rendu ────────────────────────────────────────────────────────────────

    pub(super) fn render_space_dialog(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = &self.space_dialog else {
            return div().into_any_element();
        };
        let p = self.palette;
        let space = dialog.space.clone();
        let tab = dialog.tab;
        let busy = dialog.busy;
        let status = dialog.status.clone();
        let invitations = space_pending_invitations(dialog.cached(&dialog.overview)).len();
        let invitation = self
            .rooms
            .iter()
            .find(|room| room.id == space)
            .map(|room| room.membership == "invite")
            .unwrap_or(false);
        if invitation {
            return self.render_space_invitation(&space, cx);
        }
        let nom = self
            .rooms
            .iter()
            .find(|room| room.id == space)
            .map(|room| room.name.clone())
            .unwrap_or_default();
        let icone = self
            .rooms
            .iter()
            .find(|room| room.id == space)
            .and_then(|room| room.icon.clone());
        let contenu = match tab {
            SpaceTab::General => self.render_space_general(&space, cx),
            SpaceTab::Rooms => self.render_space_rooms(&space, cx),
            SpaceTab::Library => self.render_space_library(&space, cx),
            SpaceTab::Members => self.render_space_members(&space, cx),
            SpaceTab::Conservation => self.render_space_conservation(&space, cx),
            SpaceTab::Access => self.render_space_access(&space, cx),
        };
        let corps = div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(self.render_space_tabs(tab, invitations, cx))
            .child(contenu);
        let mut pied = div()
            .id("space-status")
            .flex_shrink_0()
            .px(px(18.))
            .pb(px(12.))
            .pt(px(2.))
            .text_size(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(self.record_bounds("space-status-line"));
        if busy {
            pied = pied.child(div().text_color(p.muted).child(t("spaces.working")));
        } else if let Some((message, erreur)) = status {
            pied = pied.child(
                div()
                    .text_color(if erreur { p.error } else { p.green })
                    .child(message),
            );
        }
        let dialogue = div()
            .id("space-dialog")
            .w(px(760.))
            .h(px(660.))
            .max_w(relative(0.94))
            .max_h(relative(0.94))
            .rounded(px(18.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .overflow_hidden()
            .flex()
            .flex_col()
            // Le clic et le scroll dans la fenêtre ne doivent pas atteindre la
            // vue derrière.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(self.record_bounds("space-dialog"))
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(18.))
                    .py(px(14.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(px(36.))
                            .rounded(px(10.))
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg({
                                let mut c = p.accent_container;
                                c.a = 0.15;
                                c
                            })
                            .text_color(p.accent)
                            .child(self.bare_tile(icone.as_deref(), &nom, 36., false)),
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
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .text_ellipsis()
                                    .child(if nom.is_empty() {
                                        t("spaces.title").to_owned()
                                    } else {
                                        nom
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.muted)
                                    .text_ellipsis()
                                    .child(space.clone()),
                            ),
                    )
                    .child(
                        div()
                            .id("space-dialog-close")
                            .size(px(32.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(10.))
                            .text_color(p.muted)
                            .hover(|d| d.bg(p.high).text_color(p.accent).cursor_pointer())
                            .child(Icon::new(IconName::X).size(px(16.)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                    this.close_space_dialog();
                                    cx.notify();
                                }),
                            ),
                    ),
            )
            .child(corps)
            .child(pied);
        self.modal_backdrop(
            "space-dialog-scrim",
            gpui::rgba(0x000000aa),
            Some(|this, _, _| this.close_space_dialog()),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .child(dialogue)
        .into_any_element()
    }

    fn render_space_tabs(
        &mut self,
        tab: SpaceTab,
        invitations: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut colonne = div()
            .id("space-tabs")
            // Largeur choisie pour que « Soundboard et memeboard » et
            // « Membres de l'Espace » tiennent sans ellipse ; le contenu garde
            // les 520 px de la fenêtre Tauri (760 − 240).
            .w(px(240.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(10.))
            .border_r_1()
            .border_color(p.border)
            .child(self.record_bounds("space-tabs"));
        for onglet in SpaceTab::ALL {
            let actif = onglet == tab;
            colonne = colonne.child(
                div()
                    .id(SharedString::from(format!("space-tab-{}", onglet.id())))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(9.))
                    .rounded(px(10.))
                    .text_size(px(13.))
                    .text_color(if actif { p.accent } else { p.text })
                    .when(actif, |d| d.bg(p.high))
                    .hover(|d| d.bg(p.high).cursor_pointer())
                    .child(self.record_bounds(&format!("space-tab-{}", onglet.id())))
                    .child(Icon::new(onglet.icon()).size(px(16.)).text_color(if actif {
                        p.accent
                    } else {
                        p.outline
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(onglet.label()),
                    )
                    .when(onglet == SpaceTab::Members && invitations > 0, |d| {
                        d.child(
                            div()
                                .min_w(px(18.))
                                .h(px(18.))
                                .rounded_full()
                                .bg(p.accent)
                                .text_color(p.on_accent)
                                .text_size(px(10.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(invitations.to_string()),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.space_select_tab(onglet, window, cx);
                    })),
            );
        }
        colonne.into_any_element()
    }

    pub(super) fn space_select_tab(
        &mut self,
        tab: SpaceTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let change = self
            .space_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.tab != tab);
        if change {
            self.clear_space_bounds();
        }
        if let Some(dialog) = &mut self.space_dialog {
            if change {
                dialog.newcomer_first = false;
            }
            dialog.tab = tab;
            dialog.status = None;
            dialog.confirm_leave = false;
            dialog.link_menu = false;
        }
        let demande = match tab {
            SpaceTab::Rooms => Some(SpaceRequest::Rooms),
            SpaceTab::Library => Some(SpaceRequest::Library),
            SpaceTab::Conservation => Some(SpaceRequest::Conservation),
            SpaceTab::General | SpaceTab::Members | SpaceTab::Access => {
                Some(SpaceRequest::Overview)
            }
        };
        if let Some(demande) = demande {
            self.space_request(demande);
        }
        if tab == SpaceTab::Members {
            self.space_request(SpaceRequest::Known);
            if let Some(space) = self.space_dialog.as_ref().map(|dialog| dialog.space.clone()) {
                self.asks_open_space(&space, window, cx);
            }
        }
        cx.notify();
    }

    fn space_section(&self, titre: impl Into<SharedString>, ids: &str) -> Stateful<Div> {
        let p = self.palette;
        div()
            .id(SharedString::from(format!("space-section-{ids}")))
            .relative()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(14.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(self.record_bounds(&format!("space-section-{ids}")))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(titre.into()),
            )
    }

    fn space_caption(&self, texte: impl Into<SharedString>) -> AnyElement {
        div()
            .text_size(px(11.))
            .text_color(self.palette.muted)
            .child(texte.into())
            .into_any_element()
    }

    fn space_field<'a>(
        &self,
        id: &str,
        label: &str,
        input: impl Into<super::components::TextEntry<'a>>,
        _multiline: bool,
    ) -> AnyElement {
        let p = self.palette;
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(label.to_owned()),
            )
            .child(input.into().field(p.high, false))
            .child(self.record_bounds(&format!("space-field-{id}")))
            .into_any_element()
    }

    fn space_checkbox(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        coche: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.bare_control(id, action, cx)
            .relative()
            .child(self.record_bounds(id))
            .w_full()
            .justify_start()
            .gap(px(8.))
            .px(px(2.))
            .py(px(4.))
            .text_color(p.text)
            .hover(|d| d.bg(p.high))
            .child(
                div()
                    .size(px(16.))
                    .flex_shrink_0()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(if coche { p.accent } else { p.border })
                    .bg(if coche { p.accent } else { p.surface })
                    .text_color(p.on_accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(coche, |d| d.child(Icon::new(IconName::Check).size(px(12.)))),
            )
            .child(div().text_size(px(12.)).child(label.into()))
    }

    fn space_tab_content(&self, id: &str, body: AnyElement) -> AnyElement {
        // Le cadre est enregistré HORS de la zone défilante : un enfant absolu
        // d'une zone défilante est translaté avec le contenu, et le vérificateur
        // y verrait une origine négative au lieu du haut de la fenêtre.
        let mut zone = div()
            .id(SharedString::from(format!("space-content-{id}")))
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .overflow_y_scroll();
        let cle = format!("space-content-{id}");
        zone = self.with_scrollbar(&cle, ScrollbarAxis::Vertical, zone);
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.record_bounds(&format!("space-content-{id}")))
            .child(zone.child(body))
            .into_any_element()
    }

    fn space_loading(&self) -> AnyElement {
        self.space_tab_content(
            "loading",
            div()
                .p(px(8.))
                .text_size(px(12.))
                .text_color(self.palette.muted)
                .child(t("spaces.working"))
                .into_any_element(),
        )
    }

    // ── Général ──────────────────────────────────────────────────────────────

    fn render_space_general(&mut self, space: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.space_dialog else {
            return div().into_any_element();
        };
        let overview = dialog.cached(&dialog.overview).cloned();
        let Some(overview) = overview else {
            return self.space_loading();
        };
        let gestion = overview["gestion"].as_bool().unwrap_or(false);
        let mut corps = div().flex().flex_col().gap(px(12.));
        if gestion {
            corps = corps
                .child(self.space_field("name", t("spaces.name"), &dialog.name, false))
                .child(self.space_field(
                    "description",
                    t("spaces.description"),
                    &dialog.description,
                    true,
                ))
                .child(self.space_logo_row(space, cx))
                .child(
                    self.filled_button("space-general-save", t("spaces.save"), UiAction::Noop, cx)
                        .child(self.record_bounds("space-general-save"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let Some(dialog) = &this.space_dialog else {
                                return;
                            };
                            let nom = dialog.name.read(cx).value().trim().to_owned();
                            let sujet = dialog.description.read(cx).value().to_owned();
                            if nom.is_empty() {
                                this.space_status(t("spaces.nameRequired").to_owned(), true);
                                cx.notify();
                                return;
                            }
                            this.space_mutate(
                                Mutation::SpaceEdit,
                                String::new(),
                                json!({ "name": nom, "topic": sujet }),
                                window,
                                cx,
                            );
                        })),
                );
        } else {
            let nom = self
                .rooms
                .iter()
                .find(|room| room.id == space)
                .map(|room| room.name.clone())
                .unwrap_or_default();
            let icone = self
                .rooms
                .iter()
                .find(|room| room.id == space)
                .and_then(|room| room.icon.clone());
            let sujet = self
                .rooms
                .iter()
                .find(|room| room.id == space)
                .and_then(|room| room.topic.clone())
                .filter(|sujet| !sujet.trim().is_empty())
                .unwrap_or_else(|| t("spaces.noDescription").to_owned());
            corps = corps.child(
                div()
                    .id("space-identity")
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .p(px(14.))
                    .rounded(px(12.))
                    .bg(p.surface)
                    .child(self.record_bounds("space-identity"))
                    .child(self.bare_tile(icone.as_deref(), &nom, 56., false))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(nom),
                            )
                            .child(div().text_size(px(12.)).text_color(p.muted).child(sujet)),
                    ),
            );
        }
        self.space_tab_content("general", corps.into_any_element())
    }

    fn space_logo_row(&mut self, space: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let nom = self
            .rooms
            .iter()
            .find(|room| room.id == space)
            .map(|room| room.name.clone())
            .unwrap_or_default();
        let icone = self
            .rooms
            .iter()
            .find(|room| room.id == space)
            .and_then(|room| room.icon.clone());
        let change = icone.is_some();
        let espace = space.to_owned();
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(self.record_bounds("space-logo"))
            .child(self.bare_tile(icone.as_deref(), &nom, 44., false))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text)
                            .child(t("spaces.logo")),
                    )
                    .child(
                        self.bare_control("space-logo-pick", UiAction::Noop, cx)
                            .relative()
                            .px(px(10.))
                            .py(px(6.))
                            .gap(px(6.))
                            .text_size(px(12.))
                            .hover(|d| d.bg(p.high))
                            .child(Icon::new(IconName::Image).size(px(14.)))
                            .child(if change {
                                t("spaces.changeLogo")
                            } else {
                                t("spaces.chooseLogo")
                            })
                            .child(self.record_bounds("space-logo-pick"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                #[cfg(not(debug_assertions))]
                                let _ = window;
                                let id = this.next_request();
                                #[cfg(debug_assertions)]
                                if this.preview_mode {
                                    // Même éditeur que le vrai parcours, sur
                                    // l'image déterministe du harnais.
                                    let _ = std::fs::write(
                                        this.backend.directory.join("preview-space-action.json"),
                                        json!({ "action": "avatar", "space": espace }).to_string(),
                                    );
                                    this.open_crop(
                                        crate::image_crop::Target::Space(espace.clone()),
                                        crate::image_crop::fixture(1200, 800),
                                        window,
                                        cx,
                                    );
                                    return;
                                }
                                this.backend.dispatch(Action::SpaceAvatar {
                                    id,
                                    space: espace.clone(),
                                });
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    // ── Salons ───────────────────────────────────────────────────────────────

    fn render_space_rooms(&mut self, space: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.space_dialog else {
            return div().into_any_element();
        };
        let rooms_value = dialog.cached(&dialog.rooms).cloned();
        let gestion = dialog.gestion();
        let Some(rooms_value) = rooms_value else {
            return self.space_loading();
        };
        let espace = space.to_owned();
        let enfants = space_children(Some(&rooms_value), space);
        let mut body = div().flex().flex_col().gap(px(12.));
        body = body.child(
            self.bare_control("space-browse", UiAction::Noop, cx)
                .relative()
                .child(self.record_bounds("space-browse"))
                .px(px(12.))
                .py(px(8.))
                .gap(px(6.))
                .text_size(px(12.))
                .hover(|d| d.bg(p.high))
                .child(Icon::new(IconName::Plus).size(px(14.)))
                .child(t("spaces.browseRooms"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.act(UiAction::SpaceBrowse(espace.clone()), window, cx);
                })),
        );
        let mut liste = div()
            .id("space-rooms-list")
            .relative()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(self.record_bounds("space-rooms-list"));
        for (index, enfant) in enfants.iter().enumerate() {
            let rejoint = self
                .rooms
                .iter()
                .any(|room| room.id == enfant.room_id && room.membership != "invite");
            let via = enfant.via.clone();
            let id = enfant.room_id.clone();
            let mut ligne = div()
                .id(SharedString::from(format!("space-room-{index}")))
                .relative()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(10.))
                .py(px(8.))
                .rounded(px(10.))
                .bg(p.high)
                .child(self.record_bounds(&format!("space-room-{index}")))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.text)
                                .text_ellipsis()
                                .child(enfant.name.clone()),
                        )
                        .child(div().text_size(px(10.)).text_color(p.muted).child(t(
                            if enfant.join_rule == "invite" {
                                "spaces.private"
                            } else {
                                "spaces.common"
                            },
                        ))),
                );
            if !rejoint {
                let via = via.clone();
                let cible = id.clone();
                ligne = ligne.child(
                    self.control(
                        SharedString::from(format!("space-room-join-{index}")),
                        UiAction::Noop,
                        cx,
                    )
                    .px(px(10.))
                    .py(px(5.))
                    .text_size(px(11.))
                    .child(self.record_bounds(&format!("space-room-join-{index}")))
                    .child(t("spaces.join"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.space_mutate(
                            Mutation::SpaceJoin,
                            cible.clone(),
                            json!({ "via": via }),
                            window,
                            cx,
                        );
                    })),
                );
            }
            if gestion {
                let cible = id.clone();
                ligne = ligne.child(
                    self.control(
                        SharedString::from(format!("space-room-unlink-{index}")),
                        UiAction::Noop,
                        cx,
                    )
                    .px(px(10.))
                    .py(px(5.))
                    .text_size(px(11.))
                    .child(self.record_bounds(&format!("space-room-unlink-{index}")))
                    .child(t("spaces.unlink"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.space_mutate(
                            Mutation::SpaceUnlink,
                            cible.clone(),
                            Value::Null,
                            window,
                            cx,
                        );
                    })),
                );
            }
            liste = liste.child(ligne);
        }
        body = body.child(liste);
        if enfants.is_empty() {
            body = body.child(self.space_caption(t("spaces.noRooms")));
        }
        if gestion {
            body = body.child(self.space_new_room_section(space, cx));
            body = body.child(self.space_existing_room_section(space, cx));
        }
        self.space_tab_content("rooms", body.into_any_element())
    }

    fn space_new_room_section(&mut self, _space: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = &self.space_dialog else {
            return div().into_any_element();
        };
        let (vocal, commun, chiffre) =
            (dialog.room_voice, dialog.room_common, dialog.room_encrypted);
        let mut section = self
            .space_section(t("spaces.newRoom"), "new-room")
            .child(self.space_field("room-name", t("spaces.roomName"), &dialog.room_name, false))
            .child(self.space_checkbox(
                "space-room-voice",
                t("spaces.voice"),
                vocal,
                UiAction::SpaceRoomFlag("voice"),
                cx,
            ))
            .child(self.space_checkbox(
                "space-room-common",
                t("spaces.commonRoom"),
                commun,
                UiAction::SpaceRoomFlag("common"),
                cx,
            ))
            .child(self.space_checkbox(
                "space-room-encrypted",
                t("spaces.encryptedRoom"),
                chiffre,
                UiAction::SpaceRoomFlag("encrypted"),
                cx,
            ));
        if chiffre {
            section = section.child(self.space_caption(t("spaces.encryptedRoomHelp")));
        }
        section
            .child(
                self.filled_button("space-room-create", t("spaces.newRoom"), UiAction::Noop, cx)
                    .child(self.record_bounds("space-room-create"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let Some(dialog) = &this.space_dialog else {
                            return;
                        };
                        let nom = dialog.room_name.read(cx).value().trim().to_owned();
                        if nom.is_empty() {
                            this.space_status(t("spaces.nameRequired").to_owned(), true);
                            cx.notify();
                            return;
                        }
                        this.space_mutate(
                            Mutation::SpaceCreateRoom,
                            String::new(),
                            json!({
                                "name": nom,
                                "voice": dialog.room_voice,
                                "public": dialog.room_common,
                                "encrypted": dialog.room_encrypted,
                            }),
                            window,
                            cx,
                        );
                    })),
            )
            .into_any_element()
    }

    fn space_existing_room_section(&mut self, space: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.space_dialog else {
            return div().into_any_element();
        };
        let rooms_value = dialog.cached(&dialog.rooms).cloned();
        let choix = dialog.link_choice.clone();
        let ouvert = dialog.link_menu;
        let candidats = space_candidates(&self.rooms, space, rooms_value.as_ref());
        let libelle = choix
            .as_ref()
            .and_then(|id| candidats.iter().find(|(candidat, _)| candidat == id))
            .map(|(_, nom)| nom.clone())
            .unwrap_or_else(|| t("spaces.chooseRoom").to_owned());
        let mut section = self
            .space_section(t("spaces.existingRoom"), "existing-room")
            .child(
                self.bare_control("space-link-menu", UiAction::Noop, cx)
                    .w_full()
                    .justify_between()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(10.))
                    .bg(p.high)
                    .text_size(px(12.))
                    .text_color(if choix.is_some() { p.text } else { p.muted })
                    .hover(|d| d.bg(p.highest).cursor_pointer())
                    .child(self.record_bounds("space-link-menu"))
                    .child(libelle)
                    .child(Icon::new(IconName::ChevronRight).size(px(14.)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(dialog) = &mut this.space_dialog {
                            dialog.link_menu = !dialog.link_menu;
                        }
                        cx.notify();
                    })),
            );
        if ouvert {
            let mut menu = div()
                .id("space-link-options")
                .relative()
                .flex()
                .flex_col()
                .gap(px(1.))
                .max_h(px(180.))
                .overflow_y_scroll()
                .rounded(px(10.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .p(px(4.))
                .child(self.record_scroll_bounds("space-link-options", (4., 4.)));
            for (index, (id, nom)) in candidats.iter().enumerate() {
                let cible = id.clone();
                menu = menu.child(
                    div()
                        .id(SharedString::from(format!("space-link-option-{index}")))
                        .relative()
                        .px(px(9.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .text_size(px(12.))
                        .text_color(p.text)
                        .hover(|d| d.bg(p.high).cursor_pointer())
                        .child(self.record_bounds(&format!("space-link-option-{index}")))
                        .child(nom.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(dialog) = &mut this.space_dialog {
                                dialog.link_choice = Some(cible.clone());
                                dialog.link_menu = false;
                            }
                            cx.notify();
                        })),
                );
            }
            if candidats.is_empty() {
                menu = menu.child(self.space_caption(t("spaces.noRooms")));
            }
            section = section.child(menu);
        }
        section
            .child(
                self.filled_button("space-link", t("spaces.link"), UiAction::Noop, cx)
                    .child(self.record_bounds("space-link"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let Some(dialog) = &this.space_dialog else {
                            return;
                        };
                        let Some(cible) = dialog.link_choice.clone() else {
                            return;
                        };
                        this.space_mutate(Mutation::SpaceLink, cible, Value::Null, window, cx);
                    })),
            )
            .into_any_element()
    }

    // ── Bibliothèque ─────────────────────────────────────────────────────────

    fn render_space_library(&mut self, _space: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.space_dialog else {
            return div().into_any_element();
        };
        let library = dialog.cached(&dialog.library).cloned();
        let liste_active = dialog.library_list;
        let cible = dialog.library_target.clone();
        let bannir = dialog.library_ban;
        let mut body = div().flex().flex_col().gap(px(12.));
        body = body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(t("spaces.library")),
                )
                .child(
                    self.control("space-library-refresh", UiAction::Noop, cx)
                        .px(px(10.))
                        .py(px(6.))
                        .gap(px(6.))
                        .text_size(px(11.))
                        .child(Icon::new(IconName::RefreshCw).size(px(13.)))
                        .child(self.record_bounds("space-library-refresh"))
                        .child(t("spaces.refresh"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.space_forced();
                            this.space_request(SpaceRequest::Library);
                            this.space_request(SpaceRequest::Overview);
                            let _ = window;
                            cx.notify();
                        })),
                ),
        );
        let Some(library) = library else {
            body = body.child(self.space_caption(t("spaces.libraryLoading")));
            return self.space_tab_content("library", body.into_any_element());
        };
        let salon = library["salon"].as_str().map(str::to_owned);
        let disponible = salon.is_some();
        let peut_inviter = library["peutInviter"].as_bool().unwrap_or(false);
        if !disponible {
            body = body.child(self.space_caption(t("spaces.noLibrary")));
            if library["administrateur"].as_bool().unwrap_or(false) {
                body = body.child(
                    self.filled_button(
                        "space-library-create",
                        t("spaces.createLibrary"),
                        UiAction::Noop,
                        cx,
                    )
                    .child(self.record_bounds("space-library-create"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.space_mutate(
                            Mutation::SpaceLibraryCreate,
                            String::new(),
                            Value::Null,
                            window,
                            cx,
                        );
                    })),
                );
            } else {
                body = body.child(self.space_caption(t("spaces.libraryAdminOnly")));
            }
            return self.space_tab_content("library", body.into_any_element());
        }
        body = body.child(self.space_caption(t("spaces.libraryShared")));
        if let Some(salon) = &salon {
            body = body.child(self.space_caption(salon.clone()));
        }
        let mut compteurs = div().flex().gap(px(6.)).flex_wrap();
        for (index, (cle, libelle)) in [
            ("membres", "spaces.libraryMembers"),
            ("invitations", "spaces.libraryPending"),
            ("manquants", "spaces.libraryMissing"),
            ("exclus", "spaces.libraryExcluded"),
        ]
        .into_iter()
        .enumerate()
        {
            let nombre = library[cle].as_array().map(Vec::len).unwrap_or(0);
            let actif = index == liste_active;
            compteurs = compteurs.child(
                self.bare_control(
                    SharedString::from(format!("space-library-list-{index}")),
                    UiAction::Noop,
                    cx,
                )
                .px(px(9.))
                .py(px(6.))
                .gap(px(6.))
                .rounded(px(10.))
                .text_size(px(11.))
                .when(actif, |d| d.bg(p.high).text_color(p.accent))
                .hover(|d| d.bg(p.high).cursor_pointer())
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(nombre.to_string()),
                )
                .child(self.record_bounds(&format!("space-library-list-{index}")))
                .child(t(libelle))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(dialog) = &mut this.space_dialog {
                        dialog.library_list = index;
                        dialog.library_target = None;
                    }
                    cx.notify();
                })),
            );
        }
        body = body.child(compteurs);
        if peut_inviter {
            body = body.child(
                self.control("space-library-sync", UiAction::Noop, cx)
                    .child(self.record_bounds("space-library-sync"))
                    .px(px(10.))
                    .py(px(6.))
                    .text_size(px(11.))
                    .child(t("spaces.syncLibrary"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.space_mutate(
                            Mutation::SpaceLibraryInvite,
                            String::new(),
                            json!({ "user": "" }),
                            window,
                            cx,
                        );
                    })),
            );
        } else {
            body = body.child(self.space_caption(t(
                if library["administrateur"].as_bool().unwrap_or(false) {
                    "spaces.libraryInviteDenied"
                } else {
                    "spaces.libraryAdminOnly"
                },
            )));
        }
        if let Some(cible) = &cible {
            let nom = cible["displayName"].as_str().unwrap_or_default().to_owned();
            let peut_bannir = cible["peutBannir"].as_bool().unwrap_or(false);
            body = body.child(
                self.space_section(
                    t_args("spaces.libraryRemoveConfirm", &[("user", nom)]),
                    "library-confirm",
                )
                .child(self.space_caption(t("spaces.libraryRemoveScope")))
                .child(self.space_field(
                    "library-reason",
                    t("spaces.libraryReason"),
                    &dialog.library_reason,
                    false,
                ))
                .when(peut_bannir, |d| {
                    d.child(self.space_checkbox(
                        "space-library-ban",
                        t("spaces.libraryPreventReturn"),
                        bannir,
                        UiAction::SpaceLibraryBan,
                        cx,
                    ))
                })
                .child(self.space_caption(t(if bannir {
                    "spaces.libraryBanHelp"
                } else {
                    "spaces.libraryKickHelp"
                })))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            self.control("space-library-cancel", UiAction::Noop, cx)
                                .px(px(10.))
                                .py(px(6.))
                                .text_size(px(11.))
                                .child(t("auth.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(dialog) = &mut this.space_dialog {
                                        dialog.library_target = None;
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(
                            self.bare_control("space-library-confirm", UiAction::Noop, cx)
                                .child(self.record_bounds("space-library-confirm"))
                                .px(px(10.))
                                .py(px(6.))
                                .rounded(px(10.))
                                .bg(p.error)
                                .text_color(p.on_accent)
                                .text_size(px(11.))
                                .hover(|d| d.opacity(0.9).cursor_pointer())
                                .child(t(if bannir {
                                    "spaces.libraryBan"
                                } else {
                                    "spaces.libraryRemove"
                                }))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let Some(dialog) = &this.space_dialog else {
                                        return;
                                    };
                                    let Some(utilisateur) =
                                        dialog.library_target.as_ref().and_then(|cible| {
                                            cible["userId"].as_str().map(str::to_owned)
                                        })
                                    else {
                                        return;
                                    };
                                    let bannir = dialog.library_ban;
                                    let raison =
                                        dialog.library_reason.read(cx).value().trim().to_owned();
                                    this.space_mutate(
                                        Mutation::SpaceLibraryModerate,
                                        utilisateur,
                                        json!({
                                            "action": if bannir { "bannir" } else { "expulser" },
                                            "reason": raison,
                                        }),
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                ),
            );
        }
        let cle = ["membres", "invitations", "manquants", "exclus"][liste_active.min(3)];
        let elements = library[cle].as_array().cloned().unwrap_or_default();
        let titre = [
            "spaces.libraryMembers",
            "spaces.libraryPending",
            "spaces.libraryMissing",
            "spaces.libraryExcluded",
        ][liste_active.min(3)];
        body = body.child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text)
                .child(format!("{} ({})", t(titre), elements.len())),
        );
        let mut liste = div()
            .id("space-library-rows")
            .relative()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(self.record_bounds("space-library-rows"));
        for (index, membre) in elements.iter().enumerate() {
            let id = membre["userId"].as_str().unwrap_or_default().to_owned();
            let nom = membre["displayName"].as_str().unwrap_or(&id).to_owned();
            let mut ligne = div()
                .id(SharedString::from(format!("space-library-member-{index}")))
                .relative()
                .flex()
                .items_center()
                .gap(px(9.))
                .px(px(8.))
                .py(px(6.))
                .rounded(px(10.))
                .bg(p.high)
                .child(self.record_bounds(&format!("space-library-member-{index}")))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(12.)).text_ellipsis().child(nom))
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(p.muted)
                                .text_ellipsis()
                                .child(id.clone()),
                        ),
                );
            if cle == "manquants" && peut_inviter {
                let cible = id.clone();
                ligne = ligne.child(
                    self.control(
                        SharedString::from(format!("space-library-invite-{index}")),
                        UiAction::Noop,
                        cx,
                    )
                    .px(px(9.))
                    .py(px(4.))
                    .text_size(px(11.))
                    .child(self.record_bounds(&format!("space-library-invite-{index}")))
                    .child(t("spaces.invite"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.space_mutate(
                            Mutation::SpaceLibraryInvite,
                            String::new(),
                            json!({ "user": cible }),
                            window,
                            cx,
                        );
                    })),
                );
            }
            if cle == "membres"
                && (membre["peutExpulser"].as_bool() == Some(true)
                    || membre["peutBannir"].as_bool() == Some(true))
            {
                let cible = membre.clone();
                ligne = ligne.child(
                    self.control(
                        SharedString::from(format!("space-library-remove-{index}")),
                        UiAction::Noop,
                        cx,
                    )
                    .px(px(9.))
                    .py(px(4.))
                    .text_size(px(11.))
                    .text_color(p.error)
                    .child(self.record_bounds(&format!("space-library-remove-{index}")))
                    .child(t("spaces.libraryRemove"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(dialog) = &mut this.space_dialog {
                            dialog.library_target = Some(cible.clone());
                            dialog.library_ban = cible["peutExpulser"].as_bool() != Some(true);
                        }
                        cx.notify();
                    })),
                );
            }
            if cle == "exclus" && membre["peutRetablir"].as_bool() == Some(true) {
                let cible = id.clone();
                ligne = ligne.child(
                    self.control(
                        SharedString::from(format!("space-library-restore-{index}")),
                        UiAction::Noop,
                        cx,
                    )
                    .px(px(9.))
                    .py(px(4.))
                    .text_size(px(11.))
                    .child(self.record_bounds(&format!("space-library-restore-{index}")))
                    .child(t("spaces.libraryRestore"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.space_mutate(
                            Mutation::SpaceLibraryModerate,
                            cible.clone(),
                            json!({ "action": "retablir" }),
                            window,
                            cx,
                        );
                    })),
                );
            }
            liste = liste.child(ligne);
        }
        if elements.is_empty() {
            body = body.child(self.space_caption(t("spaces.libraryListEmpty")));
        }
        body = body.child(liste);
        self.space_tab_content("library", body.into_any_element())
    }

    // ── Membres ──────────────────────────────────────────────────────────────

    fn render_space_members(&mut self, space: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.space_dialog else {
            return div().into_any_element();
        };
        let overview = dialog.cached(&dialog.overview).cloned();
        let gestion = dialog.gestion();
        let choix = dialog.invite_choice.clone();
        let nouveau_venu_devant = dialog.newcomer_first;
        let Some(overview) = overview else {
            return self.space_loading();
        };
        let membres = overview["membres"].as_array().cloned().unwrap_or_default();
        let invitations = space_pending_invitations(Some(&overview));
        let mut body = div().flex().flex_col().gap(px(12.));
        // « Pas encore de compte ? » est ouvert à tous les membres : un admin
        // du serveur y crée le lien, les autres le demandent aux admins.
        if nouveau_venu_devant {
            body = body.child(self.space_newcomer_section(space, cx));
        }
        body = body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(t("spaces.members")),
                )
                .child(
                    self.control("space-members-refresh", UiAction::Noop, cx)
                        .px(px(10.))
                        .py(px(6.))
                        .gap(px(6.))
                        .text_size(px(11.))
                        .child(Icon::new(IconName::RefreshCw).size(px(13.)))
                        .child(t("spaces.refresh"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.space_forced();
                            this.space_request(SpaceRequest::Overview);
                            cx.notify();
                        })),
                ),
        );
        let mut liste = div()
            .id("space-members-list")
            .relative()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(self.record_bounds("space-members-list"));
        for (index, membre) in membres.iter().enumerate() {
            let id = membre["userId"].as_str().unwrap_or_default().to_owned();
            let nom = membre["displayName"].as_str().unwrap_or(&id).to_owned();
            let avatar = membre["avatarUrl"].as_str().map(str::to_owned);
            let niveau = membre["powerLevel"].as_i64().unwrap_or_default();
            let mut ligne = div()
                .id(SharedString::from(format!("space-member-{index}")))
                .relative()
                .flex()
                .items_center()
                .gap(px(9.))
                .px(px(8.))
                .py(px(6.))
                .rounded(px(10.))
                .bg(p.high)
                .child(self.record_bounds(&format!("space-member-{index}")))
                .child(self.avatar_tile(avatar.as_deref(), &nom, 28., true))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(12.)).text_ellipsis().child(nom))
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(p.muted)
                                .text_ellipsis()
                                .child(id.clone()),
                        ),
                );
            if gestion {
                let mut choix_role = div().flex().gap(px(2.));
                for niveau_choisi in [0i64, 50, 100] {
                    let cle = match niveau_choisi {
                        100 => "spaces.admin",
                        50 => "spaces.moderator",
                        _ => "spaces.member",
                    };
                    let actif = space_role_level(niveau) == niveau_choisi;
                    let cible = id.clone();
                    choix_role = choix_role.child(
                        div()
                            .id(SharedString::from(format!(
                                "space-role-{index}-{niveau_choisi}"
                            )))
                            .relative()
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(8.))
                            .text_size(px(10.))
                            .text_color(if actif { p.on_accent } else { p.muted })
                            .when(actif, |d| d.bg(p.accent))
                            .hover(|d| d.bg(p.highest).cursor_pointer())
                            .child(
                                self.record_bounds(&format!("space-role-{index}-{niveau_choisi}")),
                            )
                            .child(t(cle))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.space_mutate(
                                    Mutation::SpaceRole,
                                    cible.clone(),
                                    json!({ "level": niveau_choisi }),
                                    window,
                                    cx,
                                );
                            })),
                    );
                }
                ligne = ligne.child(choix_role);
            } else {
                ligne = ligne.child(
                    div()
                        .text_size(px(10.))
                        .text_color(p.muted)
                        .child(space_role_label(niveau)),
                );
            }
            liste = liste.child(ligne);
        }
        body = body.child(liste);
        let mut attente = div()
            .id("space-invitations")
            .relative()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(self.record_bounds("space-invitations"))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(t_args(
                        "spaces.pendingInvitations",
                        &[("count", invitations.len().to_string())],
                    )),
            );
        if invitations.is_empty() {
            attente = attente.child(self.space_caption(t("spaces.noPendingInvitations")));
        }
        for (index, (id, nom)) in invitations.iter().enumerate() {
            attente = attente.child(
                div()
                    .id(SharedString::from(format!("space-invitation-{index}")))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(10.))
                    .bg(p.high)
                    .child(self.record_bounds(&format!("space-invitation-{index}")))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(12.)).child(nom.clone()))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(p.muted)
                                    .child(id.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(t("spaces.awaitingAcceptance")),
                    ),
            );
        }
        body = body.child(attente);
        if gestion {
            body = body.child(self.space_invite_section(space, choix, cx));
        }
        if !nouveau_venu_devant {
            body = body.child(self.space_newcomer_section(space, cx));
        }
        self.space_tab_content("members", body.into_any_element())
    }

    fn space_invite_section(
        &mut self,
        _space: &str,
        choix: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(dialog) = &self.space_dialog else {
            return div().into_any_element();
        };
        let directory = dialog.cached(&dialog.directory).cloned();
        let deja: HashSet<String> = dialog
            .cached(&dialog.overview)
            .map(|overview| {
                overview["membres"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .chain(overview["invitations"].as_array().into_iter().flatten())
                    .filter_map(|m| m["userId"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let mut section = self
            .space_section(t("spaces.invite"), "invite")
            .child(self.space_field(
                "invite-search",
                t("spaces.searchMember"),
                &dialog.invite_term,
                false,
            ))
            .child(
                self.control("space-invite-search", UiAction::Noop, cx)
                    .px(px(10.))
                    .py(px(6.))
                    .gap(px(6.))
                    .text_size(px(11.))
                    .child(Icon::new(IconName::Search).size(px(13.)))
                    .child(t("spaces.searchMember"))
                    .on_click(cx.listener(|this, _, _, cx| this.space_invite_search(cx))),
            );
        let saisi = dialog.invite_term.read(cx).value().trim().to_owned();
        // Résultats affichés sans frappe (vérificateur) : le terme est celui
        // de la recherche qui les a produits.
        let terme = if saisi.is_empty() { dialog.directory_term.clone() } else { saisi.clone() };
        let filtre = terme.to_lowercase();
        let moi = self.user_id().to_owned();
        let id_de = |utilisateur: &Value| utilisateur["userId"].as_str().unwrap_or_default().to_owned();
        let exclu = |id: &str| id.is_empty() || id == moi || deja.contains(id);
        let connus: Vec<Value> = dialog
            .known
            .as_ref()
            .and_then(|known| known["utilisateurs"].as_array())
            .into_iter()
            .flatten()
            .filter(|utilisateur| !exclu(&id_de(utilisateur)))
            .filter(|utilisateur| {
                filtre.is_empty()
                    || id_de(utilisateur).to_lowercase().contains(&filtre)
                    || utilisateur["displayName"].as_str().is_some_and(|nom| nom.to_lowercase().contains(&filtre))
            })
            .take(if filtre.is_empty() { 8 } else { 6 })
            .cloned()
            .collect();
        // Une recherche plus ancienne que la frappe ne s'affiche plus.
        let directory = directory.filter(|_| saisi.is_empty() || saisi == dialog.directory_term);
        let mut serveur: Vec<Value> = directory
            .as_ref()
            .and_then(|directory| directory["utilisateurs"].as_array())
            .into_iter()
            .flatten()
            .filter(|utilisateur| {
                let id = id_de(utilisateur);
                !exclu(&id) && !connus.iter().any(|connu| id_de(connu) == id)
            })
            .take(10)
            .cloned()
            .collect();
        // Un identifiant complet invite aussi quelqu'un que l'annuaire ignore.
        if identifiant_complet(&saisi)
            && !exclu(&saisi)
            && !connus.iter().chain(&serveur).any(|utilisateur| id_de(utilisateur) == saisi)
        {
            let pseudo = saisi[1..].split(':').next().unwrap_or_default().to_owned();
            serveur.push(json!({ "userId": saisi, "displayName": pseudo, "avatarUrl": Value::Null }));
        }
        let recherche = dialog.pending.values().any(|kind| *kind == SpaceRequest::Directory);
        if !connus.is_empty() {
            let mut liste = div()
                .id("space-invite-known")
                .relative()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(self.record_bounds("space-invite-known"))
                .child(self.space_caption(t("gpui.spaceKnownPeople")));
            for (index, utilisateur) in connus.iter().enumerate() {
                liste = liste.child(self.space_invite_row(&format!("space-invite-known-{index}"), utilisateur, &choix, cx));
            }
            section = section.child(liste);
        }
        if directory.is_some() || !serveur.is_empty() {
            let mut resultats = div()
                .id("space-invite-results")
                .relative()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(self.record_bounds("space-invite-results"));
            if serveur.is_empty() && connus.is_empty() {
                resultats = resultats.child(self.space_caption(t("spaces.noMemberResults")));
            }
            for (index, utilisateur) in serveur.iter().enumerate() {
                resultats = resultats.child(self.space_invite_row(&format!("space-invite-result-{index}"), utilisateur, &choix, cx));
            }
            section = section.child(resultats);
        } else if recherche {
            section = section.child(self.space_caption(t("spaces.searchingMembers")));
        }
        if let Some((_, nom)) = &choix {
            section = section.child(self.space_caption(nom.clone()));
        }
        section
            .child(
                self.filled_button("space-invite-send", t("spaces.invite"), UiAction::Noop, cx)
                    .child(self.record_bounds("space-invite-send"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let Some(dialog) = &this.space_dialog else {
                            return;
                        };
                        let Some((utilisateur, _)) = dialog.invite_choice.clone() else {
                            return;
                        };
                        this.space_mutate(
                            Mutation::SpaceInvite,
                            utilisateur,
                            Value::Null,
                            window,
                            cx,
                        );
                    })),
            )
            .into_any_element()
    }

    // ── Conservation ─────────────────────────────────────────────────────────

    fn render_space_conservation(&mut self, _space: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.space_dialog else {
            return div().into_any_element();
        };
        let retention = dialog.cached(&dialog.conservation).cloned();
        let preview = dialog
            .cached(&dialog.conservation_preview)
            .cloned()
            .or_else(|| {
                retention
                    .as_ref()
                    .and_then(|v| v.get("conservation_preview"))
                    .cloned()
            });
        let illimite = dialog.conservation_unlimited;
        let Some(retention) = retention else {
            return self.space_loading();
        };
        let retention = retention
            .get("conservation")
            .cloned()
            .unwrap_or(Value::Null);
        let jours = retention["scope"]["effectiveDays"].as_u64();
        let modifiable = retention["scope"]["editable"].as_bool().unwrap_or(false);
        let mut body = div().flex().flex_col().gap(px(10.));
        body = body.child(
            div().text_size(px(12.)).text_color(p.text).child(t_args(
                "gpui.retentionCurrent",
                &[(
                    "duration",
                    jours
                        .map(|jours| t_args("gpui.days", &[("count", jours.to_string())]))
                        .unwrap_or_else(|| t("conservation.unlimited").to_owned()),
                )],
            )),
        );
        if !modifiable {
            body = body.child(self.space_caption(t("conservation.adminOnly")));
        }
        body = body
            .child(self.space_checkbox(
                "space-conservation-unlimited",
                t("conservation.unlimited"),
                illimite,
                UiAction::SpaceConservationUnlimited,
                cx,
            ))
            .child(self.space_field(
                "conservation-days",
                t("conservation.customDays"),
                &dialog.conservation_days,
                false,
            ));
        body = body.child(
            self.filled_button(
                "space-conservation-preview",
                t("gpui.ui.preview_before_applying"),
                UiAction::Noop,
                cx,
            )
            .child(self.record_bounds("space-conservation-preview"))
            .on_click(cx.listener(|this, _, window, cx| {
                let Some(dialog) = &this.space_dialog else {
                    return;
                };
                let illimite = dialog.conservation_unlimited;
                let politique = if illimite {
                    json!({ "mode": "unlimited" })
                } else {
                    let Some(jours) = dialog
                        .conservation_days
                        .read(cx)
                        .value()
                        .trim()
                        .parse::<u64>()
                        .ok()
                        .filter(|jours| (1..=36500).contains(jours))
                    else {
                        this.space_status(
                            t("gpui.ui.choose_a_duration_between_1_and_36_500_days").to_owned(),
                            true,
                        );
                        cx.notify();
                        return;
                    };
                    json!({ "mode": "days", "days": jours })
                };
                let espace = dialog.space.clone();
                this.space_mutate(
                    Mutation::ConservationPreview,
                    String::new(),
                    json!({ "changes": [{ "roomId": espace, "policy": politique }] }),
                    window,
                    cx,
                );
            })),
        );
        if let Some(preview) = preview {
            body = body
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(t("gpui.ui.preview_before_applying")),
                )
                .child(self.space_caption(t_args(
                    "gpui.retentionPreview",
                    &[
                        ("messages", preview["messages"].to_string()),
                        ("files", preview["files"].to_string()),
                        ("protected", preview["protectedFiles"].to_string()),
                    ],
                )))
                .child(self.space_caption(t(
                    "gpui.ui.expired_items_will_be_deleted_by_the_server_this_operation_is_permanen",
                )));
            let revision = preview["revision"].as_str().unwrap_or_default().to_owned();
            let changes = preview["changes"].clone();
            body = body.child(
                self.filled_button(
                    "space-conservation-apply",
                    t("gpui.ui.confirm_and_apply_this_retention"),
                    UiAction::Noop,
                    cx,
                )
                .child(self.record_bounds("space-conservation-apply"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.space_mutate(
                        Mutation::ConservationSave,
                        String::new(),
                        json!({ "changes": changes, "revision": revision }),
                        window,
                        cx,
                    );
                })),
            );
        }
        self.space_tab_content("conservation", body.into_any_element())
    }

    // ── Accès ────────────────────────────────────────────────────────────────

    fn render_space_access(&mut self, space: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.space_dialog else {
            return div().into_any_element();
        };
        let confirmer = dialog.confirm_leave;
        let avec_salons = dialog.leave_with_rooms;
        let mut body = div().flex().flex_col().gap(px(12.));
        // Qui peut entrer, visibilité dans Découvrir et demandes en attente.
        let overview = dialog.overview.as_ref().filter(|(id, _)| id == space).map(|(_, v)| v.clone());
        if let Some(overview) = overview {
            let busy = dialog.busy;
            let gestion = overview["gestion"].as_bool().unwrap_or(false);
            let rule = overview["regle_acces"].as_str().unwrap_or("invite").to_owned();
            let peut_inviter = overview["moi"].as_i64().unwrap_or_default()
                >= overview["niveau_invitation"].as_i64().unwrap_or(50);
            let requests = overview["demandes"].as_array().cloned().unwrap_or_default();
            let mut entree = self
                .space_section(t("gpui.access.spaceJoinTitle"), "join")
                .child(self.space_caption(t("gpui.access.spaceJoinHelp")))
                .child(self.render_space_join_rule(&rule, gestion, busy, cx));
            if let Some(visible) = overview["annuaire"].as_bool() {
                entree = entree.child(self.render_directory_switch(
                    access::AccessHost::Space,
                    visible,
                    gestion,
                    busy,
                    cx,
                ));
            }
            body = body.child(entree);
            if sion_matrix::regle_accepte_demande(&rule) || !requests.is_empty() {
                body = body.child(
                    self.space_section(t("gpui.access.requestsSection"), "knock").child(
                        self.render_access_requests(
                            access::AccessHost::Space,
                            &requests,
                            peut_inviter,
                            busy,
                            cx,
                        ),
                    ),
                );
            }
        }
        let lien = self.space_invite_link(space);
        body = body.child(
            self.space_section(t("spaces.share"), "share")
                .child(self.space_caption(t("spaces.shareHelp")))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.text)
                        .child(lien.clone()),
                )
                .child(
                    self.control("space-copy", UiAction::Noop, cx)
                        .child(self.record_bounds("space-copy"))
                        .px(px(10.))
                        .py(px(6.))
                        .gap(px(6.))
                        .text_size(px(11.))
                        .child(Icon::new(IconName::Copy).size(px(13.)))
                        .child(t("spaces.copy"))
                        .on_click(cx.listener({
                            let space = space.to_owned();
                            move |this, _, window, cx| {
                                this.act(UiAction::CopyInvite(space.clone()), window, cx);
                            }
                        })),
                ),
        );
        if confirmer {
            let espace = space.to_owned();
            let plan = space_departure_plan(&self.rooms, space);
            let selection = dialog.leave_selection.clone();
            let selection: Vec<String> = if avec_salons {
                plan.iter()
                    .filter(|ligne| {
                        selection.contains(&ligne.id)
                            || (ligne.id != space && ligne.shared_with.is_empty())
                    })
                    .map(|ligne| ligne.id.clone())
                    .collect()
            } else {
                Vec::new()
            };
            let mut confirmation = self
                .space_section(t("spaces.leaveConfirm"), "leave")
                .child(self.space_checkbox(
                    "space-leave-with-rooms",
                    t("spaces.leaveWithRooms"),
                    avec_salons,
                    UiAction::SpaceLeaveMode(true),
                    cx,
                ))
                .child(self.space_caption(t("spaces.leaveWithRoomsHelp")))
                .child(self.space_checkbox(
                    "space-leave-only",
                    t("spaces.leaveOnly"),
                    !avec_salons,
                    UiAction::SpaceLeaveMode(false),
                    cx,
                ))
                .child(self.space_caption(t("spaces.leaveOnlyHelp")));
            if avec_salons {
                confirmation = confirmation.child(self.space_caption(t_args(
                    "spaces.leaveSelected",
                    &[("count", selection.len().to_string())],
                )));
                if plan.is_empty() {
                    confirmation = confirmation.child(self.space_caption(t("spaces.leaveNoRooms")));
                }
                for (index, ligne) in plan.iter().enumerate() {
                    if ligne.id == space {
                        continue;
                    }
                    let coche = selection.contains(&ligne.id);
                    let id = ligne.id.clone();
                    let mut libelle = ligne.name.clone();
                    if ligne.is_soundboard {
                        libelle.push_str(&format!(" · {}", t("spaces.leaveLibrary")));
                    }
                    if ligne.is_space {
                        libelle.push_str(&format!(" · {}", t("spaces.subspaces")));
                    }
                    if !ligne.shared_with.is_empty() {
                        libelle.push_str(&format!(
                            " · {}",
                            t_args(
                                "spaces.leaveShared",
                                &[("spaces", ligne.shared_with.join(", "))],
                            )
                        ));
                    }
                    confirmation = confirmation.child(
                        self.bare_control(
                            SharedString::from(format!("space-leave-room-{index}")),
                            UiAction::Noop,
                            cx,
                        )
                        .w_full()
                        .justify_start()
                        .gap(px(8.))
                        .py(px(3.))
                        .text_size(px(11.))
                        .hover(|d| d.bg(p.high))
                        .child(
                            div()
                                .size(px(14.))
                                .rounded(px(3.))
                                .border_1()
                                .border_color(if coche { p.accent } else { p.border })
                                .bg(if coche { p.accent } else { p.surface })
                                .when(coche, |d| d.child(Icon::new(IconName::Check).size(px(10.)))),
                        )
                        .child(libelle)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(dialog) = &mut this.space_dialog {
                                if !dialog.leave_selection.remove(&id) {
                                    dialog.leave_selection.insert(id.clone());
                                }
                            }
                            cx.notify();
                        })),
                    );
                }
                confirmation = confirmation.child(self.space_caption(t("spaces.leaveKeepDMs")));
            }
            confirmation = confirmation.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        self.control("space-leave-cancel", UiAction::Noop, cx)
                            .px(px(10.))
                            .py(px(6.))
                            .text_size(px(11.))
                            .child(t("auth.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(dialog) = &mut this.space_dialog {
                                    dialog.confirm_leave = false;
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        self.bare_control("space-leave-confirm", UiAction::Noop, cx)
                            .child(self.record_bounds("space-leave-confirm"))
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(10.))
                            .bg(p.error)
                            .text_color(p.on_accent)
                            .text_size(px(11.))
                            .hover(|d| d.opacity(0.9).cursor_pointer())
                            .child(t("spaces.leave"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let (avec_salons, selection) = match &this.space_dialog {
                                    Some(dialog) => {
                                        (dialog.leave_with_rooms, dialog.leave_selection.clone())
                                    }
                                    None => return,
                                };
                                let plan = space_departure_plan(&this.rooms, &espace);
                                let rooms: Vec<String> = if avec_salons {
                                    plan.iter()
                                        .filter(|ligne| {
                                            ligne.id != espace
                                                && (selection.contains(&ligne.id)
                                                    || ligne.shared_with.is_empty())
                                        })
                                        .map(|ligne| ligne.id.clone())
                                        .collect()
                                } else {
                                    Vec::new()
                                };
                                this.space_mutate(
                                    Mutation::SpaceLeave,
                                    String::new(),
                                    json!({ "rooms": rooms }),
                                    window,
                                    cx,
                                );
                            })),
                    ),
            );
            body = body.child(confirmation);
        } else {
            body = body.child(
                self.space_section(t("spaces.leave"), "leave-start")
                    .child(self.space_caption(t("spaces.leaveHelp")))
                    .child(
                        self.bare_control("space-leave", UiAction::Noop, cx)
                            .child(self.record_bounds("space-leave"))
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(10.))
                            .bg(p.error)
                            .text_color(p.on_accent)
                            .text_size(px(11.))
                            .hover(|d| d.opacity(0.9).cursor_pointer())
                            .child(t("spaces.leave"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(dialog) = &mut this.space_dialog {
                                    dialog.confirm_leave = true;
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        self.space_tab_content("access", body.into_any_element())
    }

    /// Lien d'invitation de l'espace, comme `lienEspace` du client Tauri.
    pub(super) fn space_invite_link(&self, space: &str) -> String {
        let room = self.rooms.iter().find(|room| room.id == space);
        let serveurs = space_servers(&self.user_id(), room);
        space_link(space, &serveurs)
    }

    // ── Vue invitation ───────────────────────────────────────────────────────

    /// Invitation à un Espace : une carte compacte (logo, nom, auteur de
    /// l'invitation, description) plutôt que la fenêtre de réglages de
    /// 760 × 660, qui restait vide sous une ligne et deux boutons.
    fn render_space_invitation(&mut self, space: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let (nom, icone, sujet, auteur, serveurs) = {
            let salon = self.rooms.iter().find(|room| room.id == space);
            (
                salon
                    .map(|room| room.name.clone())
                    .filter(|nom| !nom.is_empty())
                    .unwrap_or_else(|| t("spaces.title").to_owned()),
                salon.and_then(|room| room.icon.clone()),
                salon
                    .and_then(|room| room.topic.clone())
                    .filter(|sujet| !sujet.trim().is_empty()),
                salon.and_then(|room| room.invited_by.clone()),
                space_servers(&self.user_id(), salon),
            )
        };
        let (busy, status) = self
            .space_dialog
            .as_ref()
            .map(|dialog| (dialog.busy, dialog.status.clone()))
            .unwrap_or((false, None));
        let message = match auteur {
            Some(auteur) => t_args("gpui.spaceInvitedBy", &[("name", auteur)]),
            None => t("spaces.invitation").to_owned(),
        };

        // Logo : l'image de l'Espace, sinon son initiale sur l'accent.
        let mut teinte = p.accent_container;
        teinte.a = 0.15;
        let mut logo = div()
            .relative()
            .size(px(72.))
            .flex_shrink_0()
            .rounded(px(20.))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(teinte)
            .text_color(p.accent)
            .text_size(px(28.))
            .font_weight(FontWeight::SEMIBOLD);
        let image = icone.as_deref().and_then(|url| self.images.get(url).cloned());
        if let Some(url) = icone.as_deref() {
            logo = logo.child(self.watch_image(url, 256));
        }
        logo = match image {
            Some(image) => logo.child(
                img(image)
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .rounded(px(20.)),
            ),
            None => logo.child(
                nom.chars()
                    .next()
                    .map(|c| c.to_uppercase().collect::<String>())
                    .unwrap_or_default(),
            ),
        };

        let mut accepter = self.dialog_button(
            "space-accept",
            t("spaces.accept"),
            UiAction::Noop,
            DialogButton::Primary,
            !busy,
            cx,
        );
        let mut refuser = self.dialog_button(
            "space-decline",
            t("spaces.decline"),
            UiAction::Noop,
            DialogButton::Secondary,
            !busy,
            cx,
        );
        if !busy {
            let cible = space.to_owned();
            accepter = accepter.on_click(cx.listener(move |this, _, window, cx| {
                this.space_mutate(
                    Mutation::SpaceJoin,
                    cible.clone(),
                    json!({ "via": serveurs }),
                    window,
                    cx,
                );
            }));
            // Refuser = quitter l'invitation, sans toucher aux salons.
            refuser = refuser.on_click(cx.listener(|this, _, window, cx| {
                this.space_mutate(
                    Mutation::SpaceLeave,
                    String::new(),
                    json!({ "rooms": [] }),
                    window,
                    cx,
                );
            }));
        }

        let etat = if busy {
            Some((t("spaces.working").to_owned(), p.muted))
        } else {
            status.map(|(message, erreur)| (message, if erreur { p.error } else { p.green }))
        };

        let carte = div()
            .id("space-dialog")
            .relative()
            .w(px(400.))
            .max_w(relative(0.94))
            .max_h(relative(0.94))
            .rounded(px(18.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .overflow_hidden()
            // Le clic et le scroll dans la carte ne doivent pas atteindre la
            // vue derrière.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(self.record_bounds("space-dialog"))
            .child(
                div()
                    .id("space-invitation")
                    .relative()
                    .flex()
                    .flex_col()
                    .items_center()
                    .px(px(28.))
                    .pt(px(36.))
                    .pb(px(24.))
                    .child(self.record_bounds("space-invitation"))
                    .child(logo)
                    .child(
                        div()
                            .mt(px(16.))
                            .w_full()
                            .text_center()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .line_clamp(2)
                            .child(nom),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .w_full()
                            .text_center()
                            .text_size(px(13.))
                            .text_color(p.muted)
                            .child(message),
                    )
                    .when_some(sujet, |d, sujet| {
                        d.child(
                            div()
                                .mt(px(16.))
                                .w_full()
                                .px(px(14.))
                                .py(px(10.))
                                .rounded(px(12.))
                                .bg(p.high)
                                .text_center()
                                .text_size(px(12.))
                                .text_color(p.text)
                                .line_clamp(4)
                                .child(self.record_bounds("space-invitation-topic"))
                                .child(sujet),
                        )
                    })
                    .child(
                        div()
                            .mt(px(24.))
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(accepter.w_full())
                            .child(refuser.w_full()),
                    )
                    .when_some(etat, |d, (message, couleur)| {
                        d.child(
                            div()
                                .id("space-status")
                                .mt(px(12.))
                                .w_full()
                                .text_center()
                                .text_size(px(12.))
                                .text_color(couleur)
                                .child(self.record_bounds("space-status-line"))
                                .child(message),
                        )
                    }),
            )
            .child(
                div()
                    .id("space-dialog-close")
                    .absolute()
                    .top(px(10.))
                    .right(px(10.))
                    .size(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.))
                    .text_color(p.muted)
                    .hover(|d| d.bg(p.high).text_color(p.accent).cursor_pointer())
                    .child(self.record_bounds("space-dialog-close"))
                    .child(Icon::new(IconName::X).size(px(16.)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, _, cx| {
                            this.close_space_dialog();
                            cx.notify();
                        }),
                    ),
            );
        self.modal_backdrop(
            "space-dialog-scrim",
            gpui::rgba(0x000000aa),
            Some(|this, _, _| this.close_space_dialog()),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .child(carte)
        .into_any_element()
    }
}

// ── Aperçu de développement ─────────────────────────────────────────────────

/// Droits de la fixture : l'identifiant choisit le profil pour que le scénario
/// `parity-spaces` montre admin, sans droits et invitation côte à côte.
#[cfg(debug_assertions)]
fn space_fixture_role(espace: &str) -> &'static str {
    if espace.contains("invite") {
        "invite"
    } else if espace.contains("member") {
        "member"
    } else {
        "admin"
    }
}

#[cfg(debug_assertions)]
pub(super) fn space_fixture(espace: &str) -> Value {
    let role = space_fixture_role(espace);
    let (moi, gestion, invitations) = match role {
        "invite" => (0, false, serde_json::json!([])),
        "member" => (0, false, serde_json::json!([])),
        _ => (
            100,
            true,
            json!([
                {"userId": "@ines:sion.test", "displayName": "Inès"},
                {"userId": "@theo:sion.test", "displayName": "Théo"},
            ]),
        ),
    };
    let bibliotheque = if role == "admin" {
        json!("!preview-board:sion.test")
    } else {
        Value::Null
    };
    json!({
        "space": espace,
        "moi": moi,
        "niveau_etat": 50,
        "niveau_invitation": 50,
        "gestion": gestion,
        "regle_acces": if role == "invite" { "invite" } else { "restricted" },
        // Une demande d'accès à traiter et l'Espace hors de l'annuaire.
        "demandes": if role == "admin" {
            json!([{"userId": "@paul:sion.test", "displayName": "Paul", "reason": "C'est Léa qui m'envoie"}])
        } else {
            json!([])
        },
        "annuaire": false,
        "bibliotheque": bibliotheque,
        "membres": [
            {"userId": "@apercu:sion.test", "displayName": "Aperçu", "avatarUrl": Value::Null, "powerLevel": moi},
            {"userId": "@camille:sion.test", "displayName": "Camille", "avatarUrl": Value::Null, "powerLevel": 50},
            {"userId": "@alex:sion.test", "displayName": "Alex", "avatarUrl": Value::Null, "powerLevel": 0},
        ],
        "invitations": invitations,
    })
}

#[cfg(debug_assertions)]
pub(super) fn space_rooms_fixture(espace: &str) -> Value {
    let commun = json!({
        "type": "m.space.child",
        "state_key": "!preview-1:sion.test",
        "content": {"via": ["sion.test"], "suggested": true},
    });
    let prive = json!({
        "type": "m.space.child",
        "state_key": "!preview-private:sion.test",
        "content": {"via": ["sion.test"], "suggested": false},
    });
    let absent = json!({
        "type": "m.space.child",
        "state_key": "!preview-absent:sion.test",
        "content": {"via": ["autre.test"], "suggested": true},
    });
    json!({
        "rooms": [
            {
                "room_id": espace,
                "name": "La communauté",
                "room_type": "m.space",
                "children_state": [commun, prive, absent],
            },
            {
                "room_id": "!preview-1:sion.test",
                "name": "Annonces",
                "join_rule": "restricted",
                "allowed_room_ids": [espace],
                "children_state": [],
            },
            {
                "room_id": "!preview-private:sion.test",
                "name": "Coulisses",
                "join_rule": "invite",
                "children_state": [],
            },
            {
                "room_id": "!preview-absent:sion.test",
                "name": "Atelier",
                "join_rule": "public",
                "children_state": [],
            },
            {
                "room_id": "!preview-sub:sion.test",
                "name": "Sous-espace",
                "room_type": "m.space",
                "children_state": [],
            },
        ],
    })
}

#[cfg(debug_assertions)]
pub(super) fn space_library_fixture(espace: &str) -> Value {
    if space_fixture_role(espace) != "admin" {
        return json!({
            "salon": Value::Null,
            "administrateur": false,
            "peutInviter": false,
            "membres": [],
            "invitations": [],
            "manquants": [],
            "exclus": [],
        });
    }
    json!({
        "salon": "!preview-board:sion.test",
        "administrateur": true,
        "peutInviter": true,
        "membres": [
            {"userId": "@apercu:sion.test", "displayName": "Aperçu", "powerLevel": 100, "peutExpulser": false, "peutBannir": false},
            {"userId": "@camille:sion.test", "displayName": "Camille", "powerLevel": 50, "peutExpulser": true, "peutBannir": true},
            // Une bibliothèque réelle déborde : sans cela le vérificateur
            // attendait une barre sur du contenu qui tenait (le défilement
            // « infini » la faisait apparaître).
            {"userId": "@membre01:sion.test", "displayName": "Membre 01", "powerLevel": 0, "peutExpulser": true, "peutBannir": false},
            {"userId": "@membre02:sion.test", "displayName": "Membre 02", "powerLevel": 0, "peutExpulser": true, "peutBannir": false},
            {"userId": "@membre03:sion.test", "displayName": "Membre 03", "powerLevel": 0, "peutExpulser": true, "peutBannir": false},
            {"userId": "@membre04:sion.test", "displayName": "Membre 04", "powerLevel": 0, "peutExpulser": true, "peutBannir": false},
            {"userId": "@membre05:sion.test", "displayName": "Membre 05", "powerLevel": 0, "peutExpulser": true, "peutBannir": false},
            {"userId": "@membre06:sion.test", "displayName": "Membre 06", "powerLevel": 0, "peutExpulser": true, "peutBannir": false},
            {"userId": "@membre07:sion.test", "displayName": "Membre 07", "powerLevel": 0, "peutExpulser": true, "peutBannir": false},
            {"userId": "@membre08:sion.test", "displayName": "Membre 08", "powerLevel": 0, "peutExpulser": true, "peutBannir": false},
            {"userId": "@membre09:sion.test", "displayName": "Membre 09", "powerLevel": 0, "peutExpulser": true, "peutBannir": false},
            {"userId": "@membre10:sion.test", "displayName": "Membre 10", "powerLevel": 0, "peutExpulser": true, "peutBannir": false},
        ],
        "invitations": [],
        "manquants": [
            {"userId": "@alex:sion.test", "displayName": "Alex", "powerLevel": 0},
        ],
        "exclus": [
            {"userId": "@bruno:sion.test", "displayName": "Bruno", "powerLevel": 0, "banni": true, "peutRetablir": true},
        ],
    })
}

/// Durée de la pulsation des invitations : trois battements.
const INVITE_PULSE: Duration = Duration::from_millis(3 * super::desktop::INVITE_BEAT.as_millis() as u64);

/// Invitations à un Espace jamais annoncées, reçues Sion ouvert ou fermé.
/// Une invitation qui répond à ma demande d'accès s'accepte d'office : elle
/// ne s'annonce pas.
pub(super) fn unannounced_space_invitations(rooms: &[Salon], demandes: &[String], annoncees: &[String]) -> Vec<Salon> {
    rooms
        .iter()
        .filter(|room| room.is_space && room.membership == "invite")
        .filter(|room| !demandes.contains(&room.id) && !annoncees.contains(&room.id))
        .cloned()
        .collect()
}

/// `@pseudo:serveur`, sans espace : invitable tel quel (`^@[^\s:]+:[^\s]+$`
/// côté Tauri).
fn identifiant_complet(texte: &str) -> bool {
    !texte.contains(char::is_whitespace)
        && texte
            .strip_prefix('@')
            .and_then(|reste| reste.split_once(':'))
            .is_some_and(|(pseudo, serveur)| !pseudo.is_empty() && !serveur.is_empty())
}

#[cfg(debug_assertions)]
fn space_known_fixture() -> Value {
    json!({ "utilisateurs": [
        { "userId": "@camille:sion.test", "displayName": "Camille", "avatarUrl": Value::Null },
        { "userId": "@yanis:sion.test", "displayName": "Yanis", "avatarUrl": Value::Null },
    ] })
}

#[cfg(debug_assertions)]
pub(super) fn space_conservation_fixture() -> Value {
    json!({
        "conservation": {
            "scope": {"effectiveDays": 30, "editable": true, "unlimited": false},
            "messages": 0,
            "files": 0,
            "protectedFiles": 0,
        },
    })
}

// ── Tests des fonctions pures ──────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::{
        SpaceTab, identifiant_complet, space_action_name, unannounced_space_invitations, space_candidates, space_children, space_departure_plan,
        space_link, space_pending_invitations, space_percent_encode, space_role_label,
        space_role_level, space_servers,
    };
    use crate::backend::Mutation;
    use serde_json::json;
    use sion_matrix::{Salon, UtilisateurVocal};

    #[test]
    fn chaque_invitation_est_annoncee_une_fois() {
        let mut invitation = salon("!club", "Club", true);
        invitation.membership = "invite".into();
        let espace = salon("!equipe", "Équipe", true);
        let annoncees = |rooms: &[Salon], demandes: &[String], deja: &[String]| {
            unannounced_space_invitations(rooms, demandes, deja).into_iter().map(|s| s.id).collect::<Vec<_>>()
        };
        let rooms = [espace.clone(), invitation.clone()];
        // Reçue Sion fermé ou ouvert : annoncée tant qu'elle ne l'a pas été.
        assert_eq!(annoncees(&rooms, &[], &[]), vec!["!club".to_owned()]);
        assert!(annoncees(&rooms, &[], &["!club".to_owned()]).is_empty());
        // Réponse à ma demande d'accès : acceptée d'office, sans annonce.
        assert!(annoncees(&rooms, &["!club".to_owned()], &[]).is_empty());
        // Une invitation à un salon n'est pas celle d'un Espace.
        let mut salon_invite = salon("!salon", "Salon", false);
        salon_invite.membership = "invite".into();
        assert!(annoncees(&[espace, salon_invite], &[], &[]).is_empty());
    }

    #[test]
    fn un_identifiant_complet_s_invite_tel_quel() {
        for valide in ["@alice:sionchat.fr", "@a:localhost:8448"] {
            assert!(identifiant_complet(valide), "{valide}");
        }
        for invalide in ["alice", "@alice", "@:sionchat.fr", "@alice:", "@al ice:sionchat.fr", "alice:sionchat.fr"] {
            assert!(!identifiant_complet(invalide), "{invalide}");
        }
    }

    fn salon(id: &str, nom: &str, is_space: bool) -> Salon {
        Salon {
            id: id.into(),
            name: nom.into(),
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
            is_space,
            space_children: vec![],
            common_room_ids: vec![],
            membership: "join".into(),
            board_room_id: None,
            is_transcript: false,
            transcript_parent: None,
            knock_requests: 0,
            invited_by: None,
        }
    }

    #[test]
    fn le_lien_d_invitation_reprend_le_format_du_client_tauri() {
        assert_eq!(
            space_link("!espace:sion.test", &["sion.test".into()]),
            "https://join.sionchat.fr/#/!espace%3Asion.test?via=sion.test"
        );
        assert_eq!(
            space_link("!espace:sion.test", &["a.test".into(), "b.test".into()]),
            "https://join.sionchat.fr/#/!espace%3Asion.test?via=a.test&via=b.test"
        );
        assert_eq!(
            space_link("!espace:sion.test", &[]),
            "https://join.sionchat.fr/#/!espace%3Asion.test"
        );
        // Le lien partagé se relit comme une adresse à rejoindre.
        assert_eq!(
            crate::backend::adresse_espace(&space_link("!espace:sion.test", &["a.test".into()]))
                .unwrap()
                .adresse,
            "!espace:sion.test"
        );
        assert_eq!(space_percent_encode("a-b_c.d!e~f"), "a-b_c.d!e~f");
        assert_eq!(space_percent_encode("#/é"), "%23%2F%C3%A9");
    }

    #[test]
    fn les_serveurs_du_lien_viennent_du_compte_puis_du_vocal() {
        let mut room = salon("!v:sion.test", "Vocal", false);
        room.voice_users = vec![
            UtilisateurVocal {
                id: "@a:autre.test".into(),
                name: "A".into(),
                role: "member",
                avatar_url: None,
                speaking: false,
                muted: false,
                deafened: false,
                devices: vec![],
                mobile_only: false,
            },
            UtilisateurVocal {
                id: "@b:sion.test".into(),
                name: "B".into(),
                role: "member",
                avatar_url: None,
                speaking: false,
                muted: false,
                deafened: false,
                devices: vec![],
                mobile_only: false,
            },
        ];
        assert_eq!(
            space_servers("@moi:sion.test", Some(&room)),
            vec!["sion.test".to_owned(), "autre.test".to_owned()]
        );
        assert_eq!(space_servers("", None), Vec::<String>::new());
    }

    #[test]
    fn les_enfants_de_l_espace_suivent_children_state_sans_les_sous_espaces() {
        let hierarchie = json!({
            "rooms": [
                {"room_id": "!espace:sion.test", "children_state": [
                    {"type": "m.space.child", "state_key": "!a:sion.test", "content": {"via": ["sion.test"]}},
                    {"type": "m.space.child", "state_key": "!sous:sion.test", "content": {"via": ["sion.test"]}},
                ]},
                {"room_id": "!a:sion.test", "name": "A", "join_rule": "public"},
                {"room_id": "!sous:sion.test", "name": "Sous", "room_type": "m.space"},
                {"room_id": "!orphelin:sion.test", "name": "Orphelin"},
            ],
        });
        let enfants = space_children(Some(&hierarchie), "!espace:sion.test");
        assert_eq!(enfants.len(), 1);
        assert_eq!(enfants[0].room_id, "!a:sion.test");
        assert_eq!(enfants[0].join_rule, "public");
        assert_eq!(enfants[0].via, vec!["sion.test".to_owned()]);
        assert!(space_children(None, "!espace:sion.test").is_empty());
    }

    #[test]
    fn les_salons_candidats_excluent_enfants_mp_et_bibliotheques() {
        let mut rejoignable = salon("!libre:sion.test", "Libre", false);
        rejoignable.membership = "join".into();
        let mut mp = salon("!mp:sion.test", "MP", false);
        mp.is_dm = true;
        let mut board = salon("!board:sion.test", "Board", false);
        board.is_soundboard = true;
        let mut enfant = salon("!enfant:sion.test", "Enfant", false);
        enfant.membership = "join".into();
        let rooms = vec![
            rejoignable,
            mp,
            board,
            enfant,
            salon("!espace:sion.test", "Espace", true),
        ];
        let hierarchie = json!({
            "rooms": [
                {"room_id": "!espace:sion.test", "children_state": [
                    {"type": "m.space.child", "state_key": "!enfant:sion.test", "content": {"via": ["sion.test"]}},
                ]},
                {"room_id": "!enfant:sion.test", "name": "Enfant", "join_rule": "public"},
            ],
        });
        let candidats = space_candidates(&rooms, "!espace:sion.test", Some(&hierarchie));
        assert_eq!(
            candidats,
            vec![("!libre:sion.test".to_owned(), "Libre".to_owned())]
        );
    }

    #[test]
    fn les_roles_sont_regroupes_en_trois_paliers() {
        assert_eq!(space_role_level(0), 0);
        assert_eq!(space_role_level(49), 0);
        assert_eq!(space_role_level(50), 50);
        assert_eq!(space_role_level(99), 50);
        assert_eq!(space_role_level(100), 100);
        assert_eq!(space_role_level(i64::MAX), 100);
        assert_eq!(space_role_label(0), crate::i18n::t("spaces.member"));
        assert_eq!(space_role_label(50), crate::i18n::t("spaces.moderator"));
        assert_eq!(space_role_label(100), crate::i18n::t("spaces.admin"));
    }

    #[test]
    fn les_invitations_en_attente_sont_lues_sans_doublon() {
        let overview = json!({
            "invitations": [
                {"userId": "@ines:sion.test", "displayName": "Inès"},
                {"userId": "@theo:sion.test"},
            ],
        });
        assert_eq!(
            space_pending_invitations(Some(&overview)),
            vec![
                ("@ines:sion.test".to_owned(), "Inès".to_owned()),
                ("@theo:sion.test".to_owned(), "@theo:sion.test".to_owned()),
            ]
        );
        assert!(space_pending_invitations(None).is_empty());
    }

    #[test]
    fn le_plan_de_depart_garde_les_salons_partages_par_defaut() {
        let mut espace = salon("!espace:sion.test", "Espace", true);
        espace.space_children = vec!["!commun:sion.test".into(), "!partage:sion.test".into()];
        let mut autre = salon("!autre:sion.test", "Autre", true);
        autre.space_children = vec!["!partage:sion.test".into()];
        let commun = salon("!commun:sion.test", "Commun", false);
        let partage = salon("!partage:sion.test", "Partagé", false);
        let rooms = vec![espace, autre, commun, partage];
        let plan = space_departure_plan(&rooms, "!espace:sion.test");
        assert_eq!(plan.len(), 3);
        assert_eq!(plan[0].id, "!espace:sion.test");
        let partage = plan
            .iter()
            .find(|ligne| ligne.id == "!partage:sion.test")
            .unwrap();
        assert_eq!(partage.shared_with, vec!["Autre".to_owned()]);
        let commun = plan
            .iter()
            .find(|ligne| ligne.id == "!commun:sion.test")
            .unwrap();
        assert!(commun.shared_with.is_empty());
    }

    #[test]
    fn les_onglets_reprennent_les_cles_du_client_tauri() {
        assert_eq!(SpaceTab::parse("rooms"), SpaceTab::Rooms);
        assert_eq!(SpaceTab::parse("inconnu"), SpaceTab::General);
        assert_eq!(SpaceTab::General.label(), crate::i18n::t("spaces.general"));
        assert_eq!(
            SpaceTab::Conservation.label(),
            crate::i18n::t("conservation.title")
        );
        assert_eq!(SpaceTab::Access.id(), "access");
    }

    #[test]
    fn chaque_mutation_d_espace_a_un_nom_d_action_stable() {
        assert_eq!(space_action_name(&Mutation::SpaceJoin), "join");
        assert_eq!(space_action_name(&Mutation::SpaceUnlink), "unlink");
        assert_eq!(space_action_name(&Mutation::SpaceLink), "link");
        assert_eq!(space_action_name(&Mutation::SpaceCreateRoom), "create-room");
        assert_eq!(space_action_name(&Mutation::SpaceRole), "role");
        assert_eq!(space_action_name(&Mutation::SpaceInvite), "invite");
        assert_eq!(space_action_name(&Mutation::SpaceEdit), "edit");
        assert_eq!(
            space_action_name(&Mutation::SpaceLibraryCreate),
            "library-create"
        );
        assert_eq!(
            space_action_name(&Mutation::SpaceLibraryInvite),
            "library-invite"
        );
        assert_eq!(
            space_action_name(&Mutation::SpaceLibraryModerate),
            "library-moderate"
        );
        assert_eq!(space_action_name(&Mutation::SpaceLeave), "leave");
    }
}
