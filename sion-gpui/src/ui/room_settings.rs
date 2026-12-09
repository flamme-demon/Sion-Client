//! Menu contextuel d'un salon et fenêtre « Paramètres du salon ».
//!
//! Le menu reprend celui des espaces : clic droit sur une ligne de salon (rail
//! large ou compact) ou sur l'onglet des conversations privées. La fenêtre
//! reprend l'anatomie de « Gérer l'Espace » : onglets à gauche, contenu
//! défilant, ligne de statut en bas, contrôles conditionnés aux droits réels
//! du salon (`m.room.power_levels`), jamais un bouton qui échouera au serveur
//! sans le dire.
//!
//! Rien n'appelle le réseau depuis l'exécuteur GPUI : chaque lecture et chaque
//! écriture passe par `Action::Query` / `Action::Mutate`, et toute donnée reçue
//! est rangée avec l'identifiant du salon qui l'a demandée.

use super::*;

// ── Menu contextuel ─────────────────────────────────────────────────────────

/// Entrées du menu d'un salon. Les séparateurs se déduisent de l'ordre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RoomMenuEntry {
    MarkRead,
    Settings,
    Invite,
    CopyLink,
    Conservation,
    Leave,
    CleanDms,
}

/// Entrées du menu d'un salon, dans l'ordre du client Tauri complété par ce
/// que l'utilisateur a demandé (paramètres et invitation au clic droit).
///
/// `can_manage` vaut `None` quand les détails du salon n'ont pas encore été
/// chargés : on propose alors « Paramètres du salon », la fenêtre dira
/// elle-même si le compte n'a que la lecture.
pub(super) fn room_menu_entries(
    is_dm: bool,
    can_manage: Option<bool>,
    can_invite: bool,
) -> Vec<RoomMenuEntry> {
    let mut entries = vec![RoomMenuEntry::MarkRead, RoomMenuEntry::Settings];
    if !is_dm && can_invite {
        entries.push(RoomMenuEntry::Invite);
    }
    entries.push(RoomMenuEntry::CopyLink);
    if !is_dm && can_manage != Some(false) {
        entries.push(RoomMenuEntry::Conservation);
    }
    entries.push(RoomMenuEntry::Leave);
    entries
}

/// Menu de l'onglet « Conversations privées » : une seule action, la règle de
/// nettoyage du client Tauri (`NavigationEspaces.tsx`).
pub(super) fn dm_tab_menu_entries() -> Vec<RoomMenuEntry> {
    vec![RoomMenuEntry::CleanDms]
}

impl RoomMenuEntry {
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::MarkRead => "read",
            Self::Settings => "settings",
            Self::Invite => "invite",
            Self::CopyLink => "copy",
            Self::Conservation => "conservation",
            Self::Leave => "leave",
            Self::CleanDms => "clean-dms",
        }
    }
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::MarkRead => t("gpui.roomMenuRead"),
            Self::Settings => t("channels.settings"),
            Self::Invite => t("channels.invite"),
            Self::CopyLink => t("spaces.copy"),
            Self::Conservation => t("conservation.title"),
            Self::Leave => t("channels.leave"),
            Self::CleanDms => t("gpui.roomMenuCleanDms"),
        }
    }
    pub(super) fn icon(self) -> IconName {
        match self {
            Self::MarkRead => IconName::Check,
            Self::Settings => IconName::Settings,
            Self::Invite => IconName::Users,
            Self::CopyLink => IconName::Link,
            Self::Conservation => IconName::History,
            Self::Leave => IconName::LogOut,
            Self::CleanDms => IconName::Trash,
        }
    }
    pub(super) fn danger(self) -> bool {
        matches!(self, Self::Leave)
    }
}

// ── Onglets ─────────────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RoomTab {
    General,
    Access,
    Roles,
    Members,
    Conservation,
    Advanced,
}

impl RoomTab {
    pub(super) const ALL: [RoomTab; 6] = [
        Self::General,
        Self::Access,
        Self::Roles,
        Self::Members,
        Self::Conservation,
        Self::Advanced,
    ];

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Access => "access",
            Self::Roles => "roles",
            Self::Members => "members",
            Self::Conservation => "conservation",
            Self::Advanced => "advanced",
        }
    }

    pub(super) fn parse(id: &str) -> Self {
        match id {
            "access" => Self::Access,
            "roles" => Self::Roles,
            "members" => Self::Members,
            "conservation" => Self::Conservation,
            "advanced" => Self::Advanced,
            _ => Self::General,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::General => t("spaces.general"),
            Self::Access => t("spaces.access"),
            Self::Roles => t("gpui.roomTabRoles"),
            Self::Members => t("members.title"),
            Self::Conservation => t("conservation.title"),
            Self::Advanced => t("gpui.roomTabAdvanced"),
        }
    }

    pub(super) fn icon(self) -> IconName {
        match self {
            Self::General => IconName::Settings,
            Self::Access => IconName::Link,
            Self::Roles => IconName::Shield,
            Self::Members => IconName::Users,
            Self::Conservation => IconName::History,
            Self::Advanced => IconName::Wrench,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum RoomRequest {
    Overview,
    Conservation,
    Directory,
    /// La mutation porte son payload : au succès, la fenêtre applique la
    /// valeur envoyée avant que le magasin local n'ait vu passer la synchro.
    Mutation {
        kind: Mutation,
        target: String,
        fields: Value,
    },
}

/// Chemin d'un champ dans l'aperçu d'un salon. Une liste de segments plutôt
/// qu'une chaîne à points : les types d'événements en contiennent
/// (`powerLevels.events.m.room.name`).
pub(super) type RoomFieldPath = Vec<String>;

fn room_path(segments: &[&str]) -> RoomFieldPath {
    segments
        .iter()
        .map(|segment| (*segment).to_owned())
        .collect()
}

/// État de la fenêtre. Chaque cache porte l'identifiant du salon.
pub(super) struct RoomDialog {
    pub room: String,
    pub tab: RoomTab,
    pub busy: bool,
    /// Contrôle dont l'action est en cours : il affiche « … ».
    pub busy_control: Option<String>,
    /// Ligne de statut : (message, erreur).
    pub status: Option<(String, bool)>,
    pub overview: Option<(String, Value)>,
    /// Valeurs envoyées qu'une relecture n'a pas encore confirmées : le
    /// magasin local de matrix-sdk ne voit l'état qu'à la synchro suivante,
    /// donc une relecture immédiate renvoie l'ancienne valeur.
    pub overrides: Vec<(RoomFieldPath, Value)>,
    /// Nombre de lectures d'aperçu reçues (le vérificateur s'en sert pour
    /// prouver qu'une relecture a bien eu lieu).
    pub overview_reads: u32,
    pub conservation: Option<(String, Value)>,
    pub conservation_preview: Option<(String, Value)>,
    pub directory: Option<(String, Value)>,
    pub directory_term: String,
    pub pending: HashMap<u64, RoomRequest>,
    pub name: Entity<InputState>,
    pub description: Entity<TextareaState>,
    pub invite_term: Entity<InputState>,
    pub invite_choice: Option<(String, String)>,
    pub confirm_leave: bool,
    pub encryption_prompt: bool,
    pub conservation_unlimited: bool,
    pub conservation_days: Entity<InputState>,
    /// Valeurs chargées du nom et du sujet : le bouton Enregistrer ne
    /// s'active que lorsque la saisie s'en écarte.
    pub loaded_name: String,
    pub loaded_topic: String,
    /// Partie locale de l'alias publié, éditable.
    pub alias: Entity<InputState>,
    pub alias_loaded: bool,
    pub last_sync_refresh: Option<Instant>,
}

impl RoomDialog {
    fn new(
        room: String,
        tab: RoomTab,
        name: String,
        topic: String,
        window: &mut Window,
        cx: &mut Context<SionApp>,
    ) -> Self {
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(name.clone())
                .placeholder(t("channels.editName"))
        });
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .default_value(topic.clone())
                .placeholder(t("channels.editTopic"))
                .auto_grow(3, 7)
        });
        let invite_term =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("spaces.searchMember")));
        let conservation_days = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("30")
                .placeholder(t("conservation.customDays"))
        });
        let alias = cx.new(|cx| InputState::new(window, cx).placeholder(t("gpui.roomAliasLocal")));
        Self {
            room,
            tab,
            busy: false,
            busy_control: None,
            status: None,
            overview: None,
            overrides: Vec::new(),
            overview_reads: 0,
            conservation: None,
            conservation_preview: None,
            directory: None,
            directory_term: String::new(),
            pending: HashMap::new(),
            name: name_input,
            description,
            invite_term,
            invite_choice: None,
            confirm_leave: false,
            encryption_prompt: false,
            conservation_unlimited: false,
            conservation_days,
            loaded_name: name.trim().to_owned(),
            loaded_topic: topic,
            alias,
            alias_loaded: false,
            last_sync_refresh: None,
        }
    }

    pub(super) fn cached<'a>(&'a self, cache: &'a Option<(String, Value)>) -> Option<&'a Value> {
        cache
            .as_ref()
            .filter(|(room, _)| room == &self.room)
            .map(|(_, value)| value)
    }
}

/// Nom stable d'une mutation de salon, pour le journal d'aperçu.
#[cfg(debug_assertions)]
pub(super) fn room_action_name(kind: &Mutation) -> &'static str {
    match kind {
        Mutation::RoomEdit => "edit",
        Mutation::RoomJoinRule => "join-rule",
        Mutation::RoomHistory => "history",
        Mutation::RoomPowerLevels => "power",
        Mutation::RoomEncryption => "encryption",
        Mutation::RoomAlias => "alias",
        Mutation::Invite => "invite",
        Mutation::Kick => "kick",
        Mutation::DirectoryVisibility => "directory",
        Mutation::Unban => "unban",
        Mutation::Leave => "leave",
        Mutation::ConservationPreview => "conservation-preview",
        Mutation::ConservationSave => "conservation-save",
        _ => spaces::space_action_name(kind),
    }
}

// ── Aides pures, testées sans interface ─────────────────────────────────────

/// Seuils de `m.room.power_levels`, avec les valeurs par défaut de Matrix.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct RoomPower {
    pub users_default: i64,
    pub events_default: i64,
    pub state_default: i64,
    pub invite: i64,
    pub kick: i64,
    pub ban: i64,
    pub redact: i64,
    pub events: BTreeMap<String, i64>,
}

impl RoomPower {
    /// Seuil d'un type d'événement : `events` d'abord, puis `state_default`.
    pub(super) fn event(&self, key: &str) -> i64 {
        self.events.get(key).copied().unwrap_or(self.state_default)
    }
}

pub(super) fn room_power(value: &Value) -> RoomPower {
    let content = &value["powerLevels"];
    let number =
        |key: &str, fallback: i64| content.get(key).and_then(Value::as_i64).unwrap_or(fallback);
    RoomPower {
        users_default: number("users_default", 0),
        events_default: number("events_default", 0),
        state_default: number("state_default", 50),
        invite: number("invite", 0),
        kick: number("kick", 50),
        ban: number("ban", 50),
        redact: number("redact", 50),
        events: content
            .get("events")
            .and_then(Value::as_object)
            .map(|events| {
                events
                    .iter()
                    .filter_map(|(key, level)| Some((key.clone(), level.as_i64()?)))
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// Ce que le compte peut faire dans ce salon, contrôle par contrôle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RoomRights {
    pub edit: bool,
    pub access: bool,
    pub history: bool,
    pub roles: bool,
    pub invite: bool,
    pub ban: bool,
    pub encryption: bool,
    /// Adresse publiée (`m.room.canonical_alias`).
    pub alias: bool,
}

pub(super) fn room_rights(moi: i64, power: &RoomPower) -> RoomRights {
    RoomRights {
        edit: moi >= power.event("m.room.name"),
        access: moi >= power.event("m.room.join_rules"),
        history: moi >= power.event("m.room.history_visibility"),
        roles: moi >= power.event("m.room.power_levels"),
        invite: moi >= power.invite,
        ban: moi >= power.ban,
        encryption: moi >= power.event("m.room.encryption"),
        alias: moi >= power.event("m.room.canonical_alias"),
    }
}

/// Garde-fous d'un changement de niveau. Le serveur refuserait de toute façon ;
/// les dire avant l'envoi évite un aller-retour et une erreur opaque.
pub(super) fn level_guard(
    moi: i64,
    current: i64,
    wanted: i64,
    target_is_me: bool,
) -> Result<(), &'static str> {
    if target_is_me {
        return Err("gpui.roomLevelSelf");
    }
    if !matches!(wanted, 0 | 50 | 100) {
        return Err("gpui.roomLevelChoices");
    }
    if moi != i64::MAX {
        if current >= moi {
            return Err("gpui.roomLevelPeer");
        }
        if wanted >= moi {
            return Err("gpui.roomLevelAboveOwn");
        }
    }
    Ok(())
}

/// Rôle affiché pour un niveau. Les paliers sont ceux de Sion (0/50/100),
/// comme dans le client Tauri ; un niveau intermédiaire reste « Membre ».
pub(super) fn room_role_key(level: i64) -> &'static str {
    if level >= 100 {
        "spaces.admin"
    } else if level >= 50 {
        "spaces.moderator"
    } else {
        "spaces.member"
    }
}

/// Lien d'invitation du salon (page Sion), même encodage que celui des espaces.
pub(super) fn room_link(room: &str, servers: &[String]) -> String {
    spaces::space_link(room, servers)
}

/// Domaine du salon (`!opaque:sionchat.fr`), celui où vit l'alias.
pub(super) fn room_domain(room: &str) -> Option<&str> {
    room.split_once(':')
        .map(|(_, domain)| domain)
        .filter(|domain| !domain.is_empty())
}

/// Partie locale d'un alias (`#général:sion.test` → `général`).
pub(super) fn room_alias_local(alias: &str) -> &str {
    alias
        .strip_prefix('#')
        .and_then(|alias| alias.split_once(':'))
        .map(|(local, _)| local)
        .unwrap_or("")
}

/// Alias complet à partir de la partie locale saisie, sur le domaine du
/// salon. Refuse le vide, les espaces et un second deux-points.
pub(super) fn room_alias_full(local: &str, room: &str) -> Result<String, &'static str> {
    let local = local.trim().trim_start_matches('#');
    if local.is_empty()
        || local
            .chars()
            .any(|caractere| caractere.is_whitespace() || matches!(caractere, ':' | '/' | '\\'))
    {
        return Err("gpui.roomAliasInvalid");
    }
    let Some(domain) = room_domain(room) else {
        return Err("gpui.roomAliasInvalid");
    };
    Ok(format!("#{local}:{domain}"))
}

/// Membre visé par un changement de niveau : le payload peut le porter
/// (`user`) ou le passer en cible (`target`), comme `RoomMemberRole`.
fn room_member_target(target: &str, fields: &Value) -> Option<String> {
    fields["user"]
        .as_str()
        .filter(|user| !user.is_empty())
        .map(str::to_owned)
        .or_else(|| (!target.is_empty() && fields["key"].is_null()).then(|| target.to_owned()))
}

/// Champs de l'aperçu qu'une mutation doit laisser affichés même si la
/// relecture arrive avant la synchro qui les confirme.
pub(super) fn room_overrides(
    kind: &Mutation,
    target: &str,
    fields: &Value,
) -> Vec<(RoomFieldPath, Value)> {
    match kind {
        Mutation::RoomEdit => vec![
            (room_path(&["name"]), fields["name"].clone()),
            (room_path(&["topic"]), fields["topic"].clone()),
        ],
        Mutation::RoomJoinRule => vec![
            (room_path(&["joinRule"]), fields["rule"].clone()),
            (room_path(&["allow"]), fields["allow"].clone()),
        ],
        Mutation::DirectoryVisibility => vec![(room_path(&["directory"]), fields["visible"].clone())],
        Mutation::RoomHistory => vec![(room_path(&["historyVisibility"]), fields["value"].clone())],
        Mutation::RoomPowerLevels => {
            if let Some(key) = fields["key"].as_str() {
                let level = fields["level"].clone();
                match key.split_once('.') {
                    Some(("events", event)) => vec![(
                        vec![
                            "powerLevels".to_owned(),
                            "events".to_owned(),
                            event.to_owned(),
                        ],
                        level,
                    )],
                    _ => vec![(vec!["powerLevels".to_owned(), key.to_owned()], level)],
                }
            } else if let Some(user) = room_member_target(target, fields) {
                vec![(
                    vec!["powerLevels".to_owned(), "users".to_owned(), user],
                    fields["level"].clone(),
                )]
            } else {
                Vec::new()
            }
        }
        Mutation::RoomEncryption => {
            vec![(room_path(&["encryption"]), json!("m.megolm.v1.aes-sha2"))]
        }
        Mutation::RoomAlias => {
            let _ = target;
            vec![(room_path(&["alias"]), fields["alias"].clone())]
        }
        _ => Vec::new(),
    }
}

fn room_field<'a>(value: &'a Value, path: &[String]) -> Option<&'a Value> {
    let mut current = value;
    for segment in path {
        current = current.get(segment)?;
    }
    Some(current)
}

fn room_set_field(value: &mut Value, path: &[String], wanted: Value) {
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut current = value;
    for segment in parents {
        if !current.is_object() {
            *current = json!({});
        }
        current = current
            .as_object_mut()
            .expect("objet posé ci-dessus")
            .entry(segment.clone())
            .or_insert_with(|| json!({}));
    }
    if let Some(object) = current.as_object_mut() {
        object.insert(last.clone(), wanted);
    }
}

/// Applique les valeurs envoyées sur un aperçu fraîchement relu : une valeur
/// identique confirme l'envoi (l'override tombe), une valeur différente est
/// remplacée par celle qui vient d'être écrite. Sans cela, la relecture qui
/// précède la synchro réaffichait l'ancienne sélection.
pub(super) fn room_apply_overrides(
    overview: &mut Value,
    overrides: &mut Vec<(RoomFieldPath, Value)>,
) {
    overrides.retain(|(path, wanted)| {
        if room_field(overview, path) == Some(wanted) {
            return false;
        }
        room_set_field(overview, path, wanted.clone());
        true
    });
}

/// Effets d'une mutation sur l'aperçu, liste et niveau de membre comprises.
pub(super) fn room_optimistic(overview: &mut Value, kind: &Mutation, target: &str, fields: &Value) {
    let mut overrides = room_overrides(kind, target, fields);
    room_apply_overrides(overview, &mut overrides);
    match kind {
        Mutation::RoomPowerLevels => {
            if let Some(user) = room_member_target(target, fields) {
                let level = fields["level"].as_i64().unwrap_or_default();
                if let Some(members) = overview.get_mut("membres").and_then(Value::as_array_mut) {
                    for member in members {
                        if member["userId"].as_str() == Some(user.as_str()) {
                            member["powerLevel"] = json!(level);
                        }
                    }
                }
            }
        }
        Mutation::Invite => {
            if let Some(invitations) = overview
                .get_mut("invitations")
                .and_then(Value::as_array_mut)
            {
                if !invitations
                    .iter()
                    .any(|entry| entry["userId"].as_str() == Some(target))
                {
                    invitations.push(json!({ "userId": target, "displayName": target }));
                }
            }
        }
        Mutation::Unban => {
            if let Some(banned) = overview.get_mut("bannis").and_then(Value::as_array_mut) {
                banned.retain(|entry| entry["userId"].as_str() != Some(target));
            }
        }
        _ => {}
    }
    // Demande acceptée (invitation) ou refusée (expulsion) : elle quitte la
    // liste sans attendre la synchro.
    if matches!(kind, Mutation::Invite | Mutation::Kick) && fields["knock"] == true {
        access::drop_request(overview, "demandes", target);
    }
}

/// Un contrôle modifiable est inerte pendant une opération.
pub(super) fn room_control_enabled(allowed: bool, busy: bool) -> bool {
    allowed && !busy
}

/// Libellé d'un contrôle : « … » quand son action est celle en cours.
pub(super) fn room_busy_label(busy_control: Option<&str>, control: &str, label: &str) -> String {
    if busy_control == Some(control) {
        "…".to_owned()
    } else {
        label.to_owned()
    }
}

/// Enregistrer ne s'active que si le nom ou le sujet diffère des valeurs
/// chargées, et jamais pendant un envoi.
pub(super) fn room_save_enabled(
    name: &str,
    topic: &str,
    loaded_name: &str,
    loaded_topic: &str,
    busy: bool,
) -> bool {
    !busy && (name.trim() != loaded_name.trim() || topic != loaded_topic)
}

// ── Ouverture / fermeture ───────────────────────────────────────────────────

impl SionApp {
    /// Clic droit sur une ligne de salon (ou sur l'onglet MP avec `@dm`).
    pub(super) fn open_room_menu(
        &mut self,
        room: String,
        position: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.space_menu = None;
        self.room_menu = Some((room, position));
        cx.notify();
    }

    pub(super) fn close_room_menu(&mut self) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.module_bounds
                .borrow_mut()
                .retain(|key, _| !key.starts_with("room-menu"));
        }
        self.room_menu = None;
    }

    pub(super) fn open_room_dialog(
        &mut self,
        room: String,
        tab: RoomTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_room_bounds();
        let (name, topic) = self
            .rooms
            .iter()
            .find(|salon| salon.id == room)
            .map(|salon| (salon.name.clone(), salon.topic.clone().unwrap_or_default()))
            .unwrap_or_default();
        self.room_menu = None;
        self.clean_dms = None;
        let dialog = RoomDialog::new(room, tab, name, topic, window, cx);
        // Le bouton Enregistrer suit la saisie : sans ces abonnements, le
        // champ changeait sans redessiner la fenêtre et le bouton restait
        // gris (ou actif) jusqu'au prochain événement.
        self.room_subscriptions.clear();
        self.room_subscriptions
            .push(cx.subscribe(&dialog.name, |_, _, _: &InputEvent, cx| cx.notify()));
        self.room_subscriptions
            .push(cx.subscribe(&dialog.description, |_, _, _: &InputEvent, cx| cx.notify()));
        self.room_subscriptions
            .push(cx.subscribe(&dialog.alias, |_, _, _: &InputEvent, cx| cx.notify()));
        self.room_dialog = Some(dialog);
        self.room_request(RoomRequest::Overview, window, cx);
        cx.notify();
    }

    pub(super) fn close_room_dialog(&mut self, window: &mut Window, cx: &mut App) {
        self.clear_room_bounds();
        self.room_dialog = None;
        self.room_subscriptions.clear();
        // Les champs détruisaient avec eux le focus : Échap et les raccourcis
        // de la fenêtre restaient muets après la fermeture.
        self.focus.focus(window, cx);
    }

    /// Purge la trace des rectangles de la fenêtre : sans cela, un contrôle
    /// disparu garderait ses bornes et le vérificateur croirait le voir.
    fn clear_room_bounds(&self) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.module_bounds.borrow_mut().retain(|key, _| {
                !key.starts_with("roomdlg-") && key != "room-avatar" && key != "room-avatar-badge"
            });
            self.remove_preview_room_dialog();
        }
    }

    /// Purge les caches de conservation (seule lecture qui n'est pas couverte
    /// par les overrides).
    fn room_forced(&mut self) {
        if let Some(dialog) = &mut self.room_dialog {
            dialog.conservation = None;
            dialog.conservation_preview = None;
        }
    }

    pub(super) fn room_request(
        &mut self,
        kind: RoomRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.room_request_with(kind, false, window, cx);
    }

    /// `force` relit sans se fier au cache : c'est la relecture qui suit une
    /// mutation et celle qui répond à une synchro.
    fn room_request_with(
        &mut self,
        kind: RoomRequest,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(not(debug_assertions))]
        let _ = (window, cx);
        let Some(dialog) = &self.room_dialog else {
            return;
        };
        let room = dialog.room.clone();
        let deja = match &kind {
            RoomRequest::Overview => dialog.cached(&dialog.overview).is_some(),
            RoomRequest::Conservation => dialog.cached(&dialog.conservation).is_some(),
            // Le bouton vide `directory` avant de chercher : seul un terme
            // déjà répondu reste en cache.
            RoomRequest::Directory => dialog.cached(&dialog.directory).is_some(),
            RoomRequest::Mutation { .. } => true,
        };
        if deja && !force {
            return;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let value = match &kind {
                RoomRequest::Overview => room_settings_fixture(&room),
                RoomRequest::Conservation => room_conservation_fixture(&room),
                RoomRequest::Directory | RoomRequest::Mutation { .. } => Value::Null,
            };
            if let Some(dialog) = &mut self.room_dialog {
                match kind {
                    RoomRequest::Overview => {
                        let mut value = value;
                        room_apply_overrides(&mut value, &mut dialog.overrides);
                        dialog.overview_reads += 1;
                        dialog.overview = Some((room, value));
                        let alias = dialog
                            .overview
                            .as_ref()
                            .map(|(_, value)| {
                                room_alias_local(value["alias"].as_str().unwrap_or_default())
                                    .to_owned()
                            })
                            .unwrap_or_default();
                        if !dialog.alias_loaded {
                            dialog.alias_loaded = true;
                            dialog
                                .alias
                                .update(cx, |input, cx| input.set_value(alias, window, cx));
                        }
                    }
                    RoomRequest::Conservation => dialog.conservation = Some((room, value)),
                    _ => {}
                }
            }
            return;
        }
        let id = self.next_request();
        let query = match &kind {
            RoomRequest::Overview => Query::RoomSettings,
            RoomRequest::Conservation => Query::Conservation,
            RoomRequest::Directory => Query::Directory,
            RoomRequest::Mutation { .. } => return,
        };
        let term = self
            .room_dialog
            .as_ref()
            .map(|dialog| dialog.directory_term.clone())
            .unwrap_or_default();
        if let Some(dialog) = &mut self.room_dialog {
            dialog.pending.insert(id, kind);
            dialog.busy = true;
        }
        self.backend.dispatch(Action::Query {
            id,
            kind: query,
            room,
            term,
        });
    }

    /// Rafraîchit la fenêtre après une synchro : c'est le moment où le
    /// magasin local voit enfin l'état envoyé. Sans nouvel aperçu, la valeur
    /// optimiste resterait affichée sans jamais être confirmée.
    pub(super) fn room_sync_refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &mut self.room_dialog else {
            return;
        };
        if dialog.overrides.is_empty() || !dialog.pending.is_empty() {
            return;
        }
        let pret = dialog
            .last_sync_refresh
            .is_none_or(|instant| instant.elapsed() >= Duration::from_secs(2));
        if !pret {
            return;
        }
        dialog.last_sync_refresh = Some(Instant::now());
        self.room_request_with(RoomRequest::Overview, true, window, cx);
    }

    /// Réponse attendue par la fenêtre (ou par le nettoyage des MP).
    pub(super) fn room_event(
        &mut self,
        event: &Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (id, data, error) = match event {
            Event::Completed { id, data } => (*id, Some(data.clone()), None),
            Event::Failed {
                id: Some(id),
                message,
            } => (*id, None, Some(message.clone())),
            _ => return false,
        };
        if self.clean_dms_request == Some(id) {
            self.clean_dms_request = None;
            match (data, error) {
                (Some(data), _) => {
                    let rooms = data.as_array().cloned().unwrap_or_default();
                    self.clean_dms = Some(rooms);
                }
                (None, Some(message)) => self.notice = Some((message.into(), Instant::now())),
                _ => {}
            }
            return true;
        }
        let Some(request) = self
            .room_dialog
            .as_mut()
            .and_then(|dialog| dialog.pending.remove(&id))
        else {
            return false;
        };
        let room = match &self.room_dialog {
            Some(dialog) => dialog.room.clone(),
            None => return false,
        };
        if let Some(dialog) = &mut self.room_dialog {
            match &request {
                RoomRequest::Overview => {
                    if let Some(data) = &data {
                        let mut data = data.clone();
                        // La relecture qui précède la synchro renvoie
                        // l'ancienne valeur : les overrides gardent celle qui
                        // vient d'être envoyée jusqu'à confirmation.
                        room_apply_overrides(&mut data, &mut dialog.overrides);
                        dialog.overview_reads += 1;
                        if !dialog.alias_loaded {
                            dialog.alias_loaded = true;
                            let alias =
                                room_alias_local(data["alias"].as_str().unwrap_or_default())
                                    .to_owned();
                            dialog
                                .alias
                                .update(cx, |input, cx| input.set_value(alias, window, cx));
                        }
                        dialog.overview = Some((room.clone(), data));
                    }
                }
                RoomRequest::Conservation => {
                    if let Some(data) = &data {
                        dialog.conservation = Some((room.clone(), data.clone()));
                    }
                }
                RoomRequest::Directory => {
                    if let Some(data) = &data {
                        dialog.directory = Some((room.clone(), data.clone()));
                    }
                }
                RoomRequest::Mutation { .. } => {}
            }
            if let Some(message) = &error {
                dialog.status = Some((message.clone(), true));
            }
            dialog.busy = !dialog.pending.is_empty();
            if !dialog.busy {
                dialog.busy_control = None;
            }
        }
        if let RoomRequest::Mutation {
            kind,
            target,
            fields,
        } = request
        {
            if error.is_none() {
                let left = data
                    .as_ref()
                    .and_then(|data| data.get("left"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if matches!(kind, Mutation::Leave) && left {
                    self.close_room_dialog(window, cx);
                    return true;
                }
                self.room_mutation_success(&kind, &target, &fields);
                self.room_status(t("spaces.saved").to_owned(), false);
                let tab = self
                    .room_dialog
                    .as_ref()
                    .map(|dialog| dialog.tab)
                    .unwrap_or(RoomTab::General);
                self.room_request_with(RoomRequest::Overview, true, window, cx);
                if tab == RoomTab::Conservation {
                    self.room_forced();
                    self.room_request_with(RoomRequest::Conservation, true, window, cx);
                }
            }
        }
        true
    }

    /// Au succès d'une mutation : garde la valeur envoyée sur l'aperçu et la
    /// rejouera tant que la relecture ne l'a pas confirmée.
    fn room_mutation_success(&mut self, kind: &Mutation, target: &str, fields: &Value) {
        let Some(dialog) = &mut self.room_dialog else {
            return;
        };
        for (path, value) in room_overrides(kind, target, fields) {
            if let Some(existing) = dialog
                .overrides
                .iter_mut()
                .find(|(known, _)| *known == path)
            {
                existing.1 = value;
            } else {
                dialog.overrides.push((path, value));
            }
        }
        if let Some((_, overview)) = dialog.overview.as_mut() {
            room_optimistic(overview, kind, target, fields);
            // Demande traitée : la liste filtrée tient jusqu'à ce que la
            // relecture la confirme (la synchro peut avoir du retard).
            if matches!(kind, Mutation::Invite | Mutation::Kick) && fields["knock"] == true {
                let path = room_path(&["demandes"]);
                let value = overview["demandes"].clone();
                dialog.overrides.retain(|(known, _)| *known != path);
                dialog.overrides.push((path, value));
            }
        }
        if matches!(kind, Mutation::RoomEdit) {
            let name = fields["name"]
                .as_str()
                .unwrap_or_default()
                .trim()
                .to_owned();
            let topic = fields["topic"].as_str().unwrap_or_default().to_owned();
            dialog.loaded_name = name.clone();
            dialog.loaded_topic = topic.clone();
            let room = dialog.room.clone();
            if let Some(salon) = self.rooms.iter_mut().find(|salon| salon.id == room) {
                salon.name = name;
                salon.topic = Some(topic);
            }
        }
    }

    pub(super) fn room_status(&mut self, message: String, error: bool) {
        if let Some(dialog) = &mut self.room_dialog {
            dialog.status = Some((message, error));
        }
    }

    /// Mutation de salon : `room` est toujours celui de la fenêtre.
    /// `control` est l'identifiant du contrôle cliqué : il affiche « … »
    /// pendant l'opération.
    pub(super) fn room_mutate(
        &mut self,
        kind: Mutation,
        target: String,
        fields: Value,
        control: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = &self.room_dialog else {
            return;
        };
        if !dialog.pending.is_empty() {
            return;
        }
        let room = dialog.room.clone();
        if let Some(dialog) = &mut self.room_dialog {
            dialog.status = None;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let payload = json!({
                "action": room_action_name(&kind),
                "room": room,
                "target": target,
                "fields": fields,
            });
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.backend.directory.join("preview-room-actions.jsonl"))
            {
                use std::io::Write as _;
                let _ = writeln!(file, "{payload}");
            }
            self.room_mutation_success(&kind, &target, &fields);
            self.room_preview_apply(&kind, &target, &fields, window, cx);
            // Le serveur n'est pas là, mais la relecture qui suit une mutation
            // existe : on la simule pour que l'aperçu garde la valeur envoyée
            // quand la fixture renvoie encore l'ancienne.
            if self.room_dialog.is_some() {
                self.room_request_with(RoomRequest::Overview, true, window, cx);
            }
            cx.notify();
            return;
        }
        let _ = window;
        let id = self.next_request();
        if let Some(dialog) = &mut self.room_dialog {
            dialog.pending.insert(
                id,
                RoomRequest::Mutation {
                    kind: kind.clone(),
                    target: target.clone(),
                    fields: fields.clone(),
                },
            );
            dialog.busy = true;
            dialog.busy_control = Some(control.to_owned());
        }
        self.backend.dispatch(Action::Mutate {
            id,
            kind,
            room,
            target,
            fields,
        });
        cx.notify();
    }

    /// Effets locaux en aperçu : pas de serveur, mais la fenêtre reste vivante.
    /// Les champs de l'aperçu sont déjà appliqués par
    /// `room_mutation_success` ; il ne reste ici que les états de formulaire.
    #[cfg(debug_assertions)]
    fn room_preview_apply(
        &mut self,
        kind: &Mutation,
        _target: &str,
        _fields: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match kind {
            Mutation::Leave => {
                let room = self.room_dialog.as_ref().map(|dialog| dialog.room.clone());
                if let Some(room) = room {
                    self.rooms.retain(|salon| salon.id != room);
                    if self.preferences.active_room.as_deref() == Some(room.as_str()) {
                        self.preferences.active_room = None;
                    }
                }
                self.close_room_dialog(window, cx);
                cx.notify();
                return;
            }
            Mutation::Invite => {
                if let Some(dialog) = &mut self.room_dialog {
                    dialog.invite_choice = None;
                }
            }
            Mutation::RoomEncryption => {
                if let Some(dialog) = &mut self.room_dialog {
                    dialog.encryption_prompt = false;
                }
            }
            _ => {}
        }
        self.room_status(t("spaces.saved").to_owned(), false);
    }

    /// Écrit (ou efface) l'état de la fenêtre pour le vérificateur.
    #[cfg(debug_assertions)]
    fn remove_preview_room_dialog(&self) {
        let _ = std::fs::remove_file(self.backend.directory.join("preview-room-dialog.json"));
    }
}

// ── Rendu : menu contextuel ─────────────────────────────────────────────────

impl SionApp {
    pub(super) fn render_room_menu(
        &mut self,
        anchor: &str,
        position: gpui::Point<Pixels>,
        fenetre: gpui::Size<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let dm_tab = anchor == "@dm";
        let room = self.rooms.iter().find(|salon| salon.id == anchor).cloned();
        let is_dm = room.as_ref().map(|salon| salon.is_dm).unwrap_or(false);
        let can_manage = self
            .details
            .get(anchor)
            .map(|details| details.moi >= details.niveau_etat);
        let can_invite = self
            .details
            .get(anchor)
            .map(|details| details.moi >= details.niveau_invitation)
            .unwrap_or(false);
        let entries = if dm_tab {
            dm_tab_menu_entries()
        } else {
            room_menu_entries(is_dm, can_manage, can_invite)
        };
        let separators = usize::from(entries.iter().any(|entry| *entry == RoomMenuEntry::Leave));
        let height = px(12. + entries.len() as f32 * 34. + separators as f32 * 9.);
        // Près d'un bord bas ou droit, le menu sortait de la fenêtre.
        let x = position
            .x
            .min(fenetre.width - px(240.) - px(8.))
            .max(px(8.));
        let y = position.y.min(fenetre.height - height - px(8.)).max(px(8.));
        let mut menu = div()
            .id("room-menu")
            .absolute()
            .left(x)
            .top(y)
            .w(px(240.))
            .p(px(6.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap(px(2.))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(self.record_bounds("room-menu"));
        let identifiant = anchor.to_owned();
        for entry in entries {
            if entry == RoomMenuEntry::Leave {
                menu = menu.child(
                    div()
                        .id("room-menu-separator")
                        .h(px(1.))
                        .mx(px(6.))
                        .my(px(4.))
                        .bg(p.border),
                );
            }
            let action: UiAction = match entry {
                RoomMenuEntry::MarkRead => UiAction::MarkRoomRead(identifiant.clone()),
                RoomMenuEntry::Settings => {
                    UiAction::RoomDialog(identifiant.clone(), "general".into())
                }
                RoomMenuEntry::Invite => {
                    UiAction::RoomDialog(identifiant.clone(), "members".into())
                }
                RoomMenuEntry::CopyLink => UiAction::RoomCopyLink(room_link(
                    &identifiant,
                    &spaces::space_servers(
                        &self.user_id(),
                        self.rooms.iter().find(|salon| salon.id == identifiant),
                    ),
                )),
                RoomMenuEntry::Conservation => {
                    UiAction::RoomDialog(identifiant.clone(), "conservation".into())
                }
                RoomMenuEntry::Leave => UiAction::RoomLeavePrompt(identifiant.clone()),
                RoomMenuEntry::CleanDms => UiAction::CleanDms,
            };
            let cle = format!("room-menu-{}", entry.id());
            let couleur = if entry.danger() { p.error } else { p.text };
            menu = menu.child(
                div()
                    .id(SharedString::from(cle.clone()))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .text_size(px(13.))
                    .text_color(couleur)
                    .hover(|d| d.bg(p.high).cursor_pointer())
                    .child(self.record_bounds(&cle))
                    .child(
                        Icon::new(entry.icon())
                            .size(px(16.))
                            .text_color(if entry.danger() { p.error } else { p.outline }),
                    )
                    .child(entry.label())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            this.close_room_menu();
                            this.act(action.clone(), window, cx);
                            cx.notify();
                        }),
                    ),
            );
        }
        // Un fond transparent ferme le menu au clic ailleurs : sans lui, un
        // menu sans entrée choisie restait posé au-dessus de la fenêtre.
        // Parité Tauri (`MenuMessage.tsx`) : une molette hors du menu ferme le
        // menu et laisse le chat défiler dessous (pas de stop_propagation).
        div()
            .id("room-menu-layer")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.close_room_menu();
                    cx.notify();
                }),
            )
            .on_scroll(cx.listener(|this, _: &ScrollEvent, _, cx| {
                this.close_room_menu();
                cx.notify();
            }))
            .child(menu)
            .into_any_element()
    }

    /// Bandeau de confirmation du nettoyage des MP vides.
    pub(super) fn render_clean_dms(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let rooms = self.clean_dms.clone().unwrap_or_default();
        let mut liste = div()
            .id("clean-dms-list")
            .relative()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(self.record_bounds("clean-dms-list"));
        for (index, room) in rooms.iter().take(8).enumerate() {
            let nom = room["name"]
                .as_str()
                .filter(|nom| !nom.is_empty())
                .unwrap_or_else(|| room["room"].as_str().unwrap_or_default())
                .to_owned();
            liste = liste.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.text)
                    .text_ellipsis()
                    .child(nom),
            );
            let _ = index;
        }
        if rooms.len() > 8 {
            liste = liste.child(
                div()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(format!("+{}", rooms.len() - 8)),
            );
        }
        let carte = div()
            .id("clean-dms")
            .relative()
            .w(px(420.))
            .max_w(relative(0.92))
            .p(px(20.))
            .rounded(px(18.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .flex()
            .flex_col()
            .gap(px(12.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.record_bounds("clean-dms"))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(t_args(
                        "gpui.roomCleanDmsConfirm",
                        &[("count", rooms.len().to_string())],
                    )),
            )
            .child(self.caption(t("gpui.roomCleanDmsHelp")))
            .child(liste)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        self.control("clean-dms-cancel", UiAction::CleanDmsCancel, cx)
                            .px(px(14.))
                            .py(px(8.))
                            .text_size(px(12.))
                            .child(t("auth.cancel")),
                    )
                    .child(
                        self.filled_button(
                            "clean-dms-confirm",
                            t("channels.leaveAction"),
                            UiAction::CleanDmsConfirm,
                            cx,
                        )
                        .child(self.record_bounds("clean-dms-confirm")),
                    ),
            );
        self.modal_backdrop(
            "clean-dms-scrim",
            gpui::rgba(0x000000aa),
            Some(|this, _, _| {
                this.clean_dms = None;
                this.clean_dms_request = None;
                this.forget_preview_bounds("clean-dms");
            }),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .child(carte)
        .into_any_element()
    }
}

// ── Rendu : fenêtre des paramètres ──────────────────────────────────────────

impl SionApp {
    pub(super) fn render_room_dialog(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = &self.room_dialog else {
            return div().into_any_element();
        };
        let p = self.palette;
        let room = dialog.room.clone();
        let tab = dialog.tab;
        let busy = dialog.busy;
        let status = dialog.status.clone();
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let pending = dialog.pending.len();
            let busy_control = dialog.busy_control.clone();
            let (history, join_rule, alias) = dialog
                .cached(&dialog.overview)
                .map(|overview| {
                    (
                        overview["historyVisibility"]
                            .as_str()
                            .unwrap_or("shared")
                            .to_owned(),
                        overview["joinRule"].as_str().unwrap_or("invite").to_owned(),
                        overview["alias"].as_str().unwrap_or_default().to_owned(),
                    )
                })
                .unwrap_or_default();
            let (directory, requests) = dialog
                .cached(&dialog.overview)
                .map(|overview| {
                    (
                        overview["directory"].clone(),
                        overview["demandes"].as_array().map_or(0, Vec::len),
                    )
                })
                .unwrap_or_default();
            let overview_reads = dialog.overview_reads;
            let save_enabled = room_save_enabled(
                &dialog.name.read(cx).value(),
                &dialog.description.read(cx).value(),
                &dialog.loaded_name,
                &dialog.loaded_topic,
                dialog.busy,
            );
            let _ = crate::config::private_write(
                &self.backend.directory.join("preview-room-dialog.json"),
                json!({
                    "room": room,
                    "tab": tab.id(),
                    "busy": busy,
                    "pending": pending,
                    "status": status,
                    "busy_control": busy_control,
                    "history": history,
                    "join_rule": join_rule,
                    "alias": alias,
                    "directory": directory,
                    "requests": requests,
                    "save_enabled": save_enabled,
                    "overview_reads": overview_reads,
                })
                .to_string()
                .as_bytes(),
            );
        }
        // Le logo de l'en-tête ne s'édite qu'avec le droit de renommer.
        let can_edit = dialog
            .cached(&dialog.overview)
            .map(|overview| {
                room_rights(
                    overview["moi"].as_i64().unwrap_or_default(),
                    &room_power(overview),
                )
                .edit
            })
            .or_else(|| {
                self.details
                    .get(&room)
                    .map(|details| details.moi >= details.niveau_etat)
            })
            .unwrap_or(false);
        let salon = self.rooms.iter().find(|salon| salon.id == room).cloned();
        let name = salon
            .as_ref()
            .map(|salon| salon.name.clone())
            .unwrap_or_default();
        let icon = salon.as_ref().and_then(|salon| salon.icon.clone());
        let is_dm = salon.as_ref().map(|salon| salon.is_dm).unwrap_or(false);
        let mut corps = div().flex().flex_1().min_h_0();
        if !is_dm {
            corps = corps.child(self.render_room_tabs(room.clone(), tab, cx));
        }
        let content = if is_dm {
            self.render_dm_info(&room, cx)
        } else {
            match tab {
                RoomTab::General => self.render_room_general(&room, cx),
                RoomTab::Access => self.render_room_access(&room, cx),
                RoomTab::Roles => self.render_room_roles(&room, cx),
                RoomTab::Members => self.render_room_members(&room, cx),
                RoomTab::Conservation => self.render_room_conservation(&room, cx),
                RoomTab::Advanced => self.render_room_advanced(&room, cx),
            }
        };
        // Pendant une opération, tout le contenu modifiable est grisé et un
        // voile absorbe les clics ; les onglets et la croix restent hors du
        // voile, donc utilisables.
        let content = if busy {
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .opacity(0.55)
                .child(content)
                .child(
                    div()
                        .id("roomdlg-busy-shield")
                        .absolute()
                        .inset_0()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(self.record_bounds("roomdlg-busy-shield")),
                )
                .into_any_element()
        } else {
            content
        };
        corps = corps.child(content);
        let mut footer = div()
            .id("roomdlg-status")
            .flex_shrink_0()
            .px(px(18.))
            .pb(px(12.))
            .pt(px(2.))
            .text_size(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(self.record_bounds("roomdlg-status-line"));
        if busy {
            footer = footer.child(div().text_color(p.muted).child(t("spaces.working")));
        } else if let Some((message, error)) = status {
            footer = footer.child(
                div()
                    .text_color(if error { p.error } else { p.green })
                    .child(message),
            );
        }
        let dialogue = div()
            .id("room-dialog")
            .relative()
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
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(self.record_bounds("roomdlg-dialog"))
            .child(
                div()
                    .id("roomdlg-header")
                    .relative()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(18.))
                    .py(px(14.))
                    .child(self.record_bounds("roomdlg-header"))
                    .child(self.room_header_avatar(&room, &name, icon.as_deref(), can_edit, cx))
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
                                    .child(if name.is_empty() {
                                        t("channels.settings").to_owned()
                                    } else {
                                        name
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.muted)
                                    .text_ellipsis()
                                    .child(room.clone()),
                            ),
                    )
                    .child(
                        div()
                            .id("roomdlg-close")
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
                                cx.listener(|this, _: &MouseDownEvent, window, cx| {
                                    this.close_room_dialog(window, cx);
                                    cx.notify();
                                }),
                            ),
                    ),
            )
            .child(corps)
            .child(footer);
        self.modal_backdrop(
            "room-dialog-scrim",
            gpui::rgba(0x000000aa),
            Some(|this, window, cx| this.close_room_dialog(window, cx)),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .child(dialogue)
        .into_any_element()
    }

    fn render_room_tabs(
        &mut self,
        room: String,
        tab: RoomTab,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut column = div()
            .id("roomdlg-tabs")
            .w(px(240.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(10.))
            .border_r_1()
            .border_color(p.border)
            .child(self.record_bounds("roomdlg-tabs"));
        for onglet in RoomTab::ALL {
            let actif = onglet == tab;
            column = column.child(
                div()
                    .id(SharedString::from(format!("roomdlg-tab-{}", onglet.id())))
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
                    .child(self.record_bounds(&format!("roomdlg-tab-{}", onglet.id())))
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
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.room_select_tab(onglet, window, cx);
                    })),
            );
        }
        let _ = room;
        column.into_any_element()
    }

    pub(super) fn room_select_tab(
        &mut self,
        tab: RoomTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let change = self
            .room_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.tab != tab);
        if change {
            self.clear_room_bounds();
        }
        if let Some(dialog) = &mut self.room_dialog {
            dialog.tab = tab;
            dialog.status = None;
            dialog.confirm_leave = false;
            dialog.encryption_prompt = false;
        }
        match tab {
            RoomTab::Conservation => self.room_request(RoomRequest::Conservation, window, cx),
            _ => self.room_request(RoomRequest::Overview, window, cx),
        }
        cx.notify();
    }

    /// Logo de l'en-tête : cliquable avec le droit de gérer le salon, badge
    /// crayon et infobulle ; simple vignette sinon (aucun clic, aucun badge).
    fn room_header_avatar(
        &mut self,
        room: &str,
        name: &str,
        icon: Option<&str>,
        can_edit: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let fond = {
            let mut c = p.accent_container;
            c.a = 0.15;
            c
        };
        let mut cadre = div().relative().flex_shrink_0().size(px(36.));
        let tuile: AnyElement = if can_edit {
            self.bare_control("room-avatar", UiAction::RoomAvatar(room.to_owned()), cx)
                .relative()
                .size(px(36.))
                .rounded(px(10.))
                .overflow_hidden()
                .bg(fond)
                .text_color(p.accent)
                .child(self.bare_tile(icon, name, 36., false))
                .child(self.record_bounds("room-avatar"))
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new(t("gpui.roomChangeLogo"))
                        .build(window, cx)
                })
                .into_any_element()
        } else {
            div()
                .relative()
                .size(px(36.))
                .rounded(px(10.))
                .overflow_hidden()
                .bg(fond)
                .text_color(p.accent)
                .flex()
                .items_center()
                .justify_center()
                .child(self.bare_tile(icon, name, 36., false))
                .child(self.record_bounds("room-avatar"))
                .into_any_element()
        };
        cadre = cadre.child(tuile);
        if can_edit {
            cadre = cadre.child(
                div()
                    .id("room-avatar-badge")
                    .absolute()
                    .bottom(px(-3.))
                    .right(px(-3.))
                    .size(px(14.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .text_color(p.muted)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Pencil).size(px(9.)))
                    .child(self.record_bounds("room-avatar-badge")),
            );
        }
        cadre.into_any_element()
    }

    /// Bouton principal : plein et cliquable quand l'action est possible,
    /// grisé et inerte sinon (rien n'a changé, ou une opération est en cours).
    fn room_primary(
        &self,
        id: &str,
        label: impl Into<SharedString>,
        enabled: bool,
    ) -> Stateful<Div> {
        let p = self.palette;
        let survol = Hsla {
            l: (p.accent.l - 0.08).max(0.),
            ..p.accent
        };
        let bouton = div()
            .id(SharedString::from(id.to_owned()))
            .relative()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .px(px(14.))
            .py(px(8.))
            .min_h(px(36.))
            .rounded(px(10.))
            .text_size(px(13.))
            .child(label.into());
        if enabled {
            bouton
                .text_color(p.on_accent)
                .bg(p.accent)
                .cursor_pointer()
                .hover(move |style| style.bg(survol))
        } else {
            bouton.text_color(p.muted).bg(p.high)
        }
    }

    fn room_section(&self, title: impl Into<SharedString>, ids: &str) -> Stateful<Div> {
        let p = self.palette;
        div()
            .id(SharedString::from(format!("roomdlg-section-{ids}")))
            .relative()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(14.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .child(self.record_bounds(&format!("roomdlg-section-{ids}")))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(title.into()),
            )
    }

    fn room_caption(&self, text: impl Into<SharedString>) -> AnyElement {
        div()
            .text_size(px(11.))
            .text_color(self.palette.muted)
            .child(text.into())
            .into_any_element()
    }

    fn room_field<'a>(
        &self,
        id: &str,
        label: &str,
        input: impl Into<super::components::TextEntry<'a>>,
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
            .child(input.into().field(
                p.high,
                self.room_dialog.as_ref().is_some_and(|dialog| dialog.busy),
            ))
            .child(self.record_bounds(&format!("roomdlg-field-{id}")))
            .into_any_element()
    }

    /// Pilule de choix (règle d'accès, historique, seuils) : une seule active.
    fn room_choice(
        &self,
        id: String,
        label: impl Into<SharedString>,
        active: bool,
        enabled: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let mut choice = self
            .bare_control(SharedString::from(id.clone()), action, cx)
            .relative()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(8.))
            .text_size(px(11.))
            .text_color(if active { p.on_accent } else { p.muted })
            .bg(if active { p.accent } else { p.high })
            .child(self.record_bounds(&id))
            .child(label.into());
        if enabled {
            choice = choice.hover(|d| d.cursor_pointer().opacity(0.9));
        } else {
            choice = choice.opacity(0.4);
        }
        choice
    }

    fn room_tab_content(&self, id: &str, body: AnyElement) -> AnyElement {
        let mut zone = div()
            .id(SharedString::from(format!("roomdlg-content-{id}")))
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .overflow_y_scroll();
        let key = format!("roomdlg-content-{id}");
        zone = self.with_scrollbar(&key, ScrollbarAxis::Vertical, zone);
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(self.record_bounds(&format!("roomdlg-content-{id}")))
            .child(zone.child(body))
            .into_any_element()
    }

    fn room_loading(&self) -> AnyElement {
        self.room_tab_content(
            "loading",
            div()
                .p(px(8.))
                .text_size(px(12.))
                .text_color(self.palette.muted)
                .child(t("gpui.roomLoading"))
                .into_any_element(),
        )
    }

    fn room_identity(&mut self, room: &str, overview: &Value) -> AnyElement {
        let p = self.palette;
        let name = overview["name"]
            .as_str()
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                self.rooms
                    .iter()
                    .find(|salon| salon.id == room)
                    .map(|salon| salon.name.clone())
            })
            .unwrap_or_default();
        let topic = overview["topic"]
            .as_str()
            .filter(|topic| !topic.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| t("spaces.noDescription").to_owned());
        let icon = self
            .rooms
            .iter()
            .find(|salon| salon.id == room)
            .and_then(|salon| salon.icon.clone());
        div()
            .id("roomdlg-identity")
            .relative()
            .flex()
            .items_center()
            .gap(px(14.))
            .p(px(14.))
            .rounded(px(12.))
            .bg(p.surface)
            .child(self.record_bounds("roomdlg-identity"))
            .child(self.bare_tile(icon.as_deref(), &name, 56., false))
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
                            .child(name),
                    )
                    .child(div().text_size(px(12.)).text_color(p.muted).child(topic)),
            )
            .into_any_element()
    }

    fn room_id_row(&self, room: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        div()
            .relative()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.))
                    .text_color(p.text)
                    .text_ellipsis()
                    .child(room.to_owned()),
            )
            .child(
                self.control("roomdlg-copy-id", UiAction::Copy(room.to_owned()), cx)
                    .relative()
                    .px(px(8.))
                    .py(px(4.))
                    .gap(px(5.))
                    .text_size(px(11.))
                    .child(self.record_bounds("roomdlg-copy-id"))
                    .child(Icon::new(IconName::Copy).size(px(12.)))
                    .child(t("gpui.roomCopyId")),
            )
            .into_any_element()
    }

    // ── Général ─────────────────────────────────────────────────────────────

    fn render_room_general(&mut self, room: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.room_dialog else {
            return div().into_any_element();
        };
        let overview = dialog.cached(&dialog.overview).cloned();
        let Some(overview) = overview else {
            return self.room_loading();
        };
        let rights = room_rights(
            overview["moi"].as_i64().unwrap_or_default(),
            &room_power(&overview),
        );
        let mut body = div().flex().flex_col().gap(px(12.));
        if rights.edit {
            let save_enabled = room_save_enabled(
                &dialog.name.read(cx).value(),
                &dialog.description.read(cx).value(),
                &dialog.loaded_name,
                &dialog.loaded_topic,
                dialog.busy,
            );
            let libelle = room_busy_label(
                dialog.busy_control.as_deref(),
                "roomdlg-save",
                t("gpui.roomSaveNameTopic"),
            );
            let mut enregistrer = self
                .room_primary("roomdlg-save", libelle, save_enabled)
                .child(self.record_bounds("roomdlg-save"));
            if save_enabled {
                enregistrer = enregistrer.on_click(cx.listener(|this, _, window, cx| {
                    let Some(dialog) = &this.room_dialog else {
                        return;
                    };
                    let name = dialog.name.read(cx).value().trim().to_owned();
                    let topic = dialog.description.read(cx).value().to_owned();
                    if name.is_empty() {
                        this.room_status(t("gpui.roomNameRequired").to_owned(), true);
                        cx.notify();
                        return;
                    }
                    this.room_mutate(
                        Mutation::RoomEdit,
                        String::new(),
                        json!({ "name": name, "topic": topic }),
                        "roomdlg-save",
                        window,
                        cx,
                    );
                }));
            }
            body = body
                .child(self.room_section(t("spaces.general"), "general"))
                .child(self.room_field("name", t("channels.editName"), &dialog.name))
                .child(self.room_field("topic", t("channels.editTopic"), &dialog.description))
                .child(enregistrer);
        } else {
            body = body
                .child(self.room_identity(room, &overview))
                .child(self.room_caption(t("gpui.roomReadOnly")));
        }
        let voice = overview["roomType"].as_str() == Some("m.voice_channel")
            || self
                .rooms
                .iter()
                .find(|salon| salon.id == room)
                .is_some_and(|salon| salon.has_voice);
        body = body.child(
            self.room_section(t("gpui.roomType"), "type")
                .child(div().text_size(px(12.)).text_color(p.text).child(if voice {
                    t("channels.typeVoice")
                } else {
                    t("channels.typeText")
                }))
                .child(
                    div()
                        .relative()
                        .child(self.record_bounds("roomdlg-type-help"))
                        .child(self.room_caption(t("gpui.roomTypeFixed"))),
                ),
        );
        body = body.child(
            self.room_section(t("gpui.roomIdLabel"), "id")
                .child(self.room_id_row(room, cx)),
        );
        self.room_tab_content("general", body.into_any_element())
    }

    // ── Accès ───────────────────────────────────────────────────────────────

    fn render_room_access(&mut self, room: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.room_dialog else {
            return div().into_any_element();
        };
        let overview = dialog.cached(&dialog.overview).cloned();
        let Some(overview) = overview else {
            return self.room_loading();
        };
        let power = room_power(&overview);
        let rights = room_rights(overview["moi"].as_i64().unwrap_or_default(), &power);
        let busy = dialog.busy;
        let rule = overview["joinRule"].as_str().unwrap_or("invite").to_owned();
        let history = overview["historyVisibility"]
            .as_str()
            .unwrap_or("shared")
            .to_owned();
        let alias = overview["alias"].as_str().unwrap_or_default().to_owned();
        let parent_space = self
            .rooms
            .iter()
            .find(|salon| salon.is_space && salon.space_children.iter().any(|child| child == room))
            .map(|salon| salon.id.clone());
        let join_label = match rule.as_str() {
            "public" => t("channels.accessPublic"),
            "restricted" => t("gpui.roomAccessRestricted"),
            "knock" => t("gpui.access.ruleKnock"),
            "knock_restricted" => t("gpui.access.ruleKnockRestricted"),
            _ => t("channels.accessInvite"),
        };
        let version = overview["roomVersion"].as_str().unwrap_or_default().to_owned();
        let requests = overview["demandes"].as_array().cloned().unwrap_or_default();
        let directory = overview["directory"].as_bool();
        let mut join_section = self
            .room_section(t("gpui.roomJoinRule"), "join")
            .child(self.room_caption(t("gpui.roomJoinHelp")));
        if rights.access {
            let mut join = div().flex().flex_wrap().items_center().gap(px(4.));
            for (id, label, allowed) in [
                ("public", t("channels.accessPublic"), true),
                (
                    "restricted",
                    t("gpui.roomAccessRestricted"),
                    parent_space.is_some(),
                ),
                ("invite", t("channels.accessInvite"), true),
                // Sur demande : chacun peut demander, un modérateur accepte.
                (
                    "knock",
                    t("gpui.access.ruleKnock"),
                    access::room_version_allows(&version, "knock"),
                ),
                (
                    "knock_restricted",
                    t("gpui.access.ruleKnockRestricted"),
                    parent_space.is_some()
                        && access::room_version_allows(&version, "knock_restricted"),
                ),
            ] {
                let enabled = room_control_enabled(allowed, busy);
                let control = format!("roomdlg-join-{id}");
                join = join.child(self.room_choice(
                    control.clone(),
                    room_busy_label(dialog.busy_control.as_deref(), &control, label),
                    rule == id,
                    enabled,
                    if enabled {
                        UiAction::RoomAccessChoice(id)
                    } else {
                        UiAction::Noop
                    },
                    cx,
                ));
            }
            join_section = join_section.child(join);
            if parent_space.is_none() {
                join_section = join_section.child(self.room_caption(t("gpui.roomNoSpace")));
            }
            if !access::room_version_allows(&version, "knock") {
                join_section = join_section.child(self.room_caption(t("gpui.access.versionTooOld")));
            }
        } else {
            join_section = join_section
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.text)
                        .child(join_label),
                )
                .child(self.room_caption(t("gpui.roomReadOnly")));
        }
        let mut history_section = self
            .room_section(t("gpui.roomHistoryLabel"), "history")
            .child(self.room_caption(t("gpui.roomHistoryHelp")));
        let history_label = match history.as_str() {
            "invited" => t("gpui.roomHistoryInvited"),
            "joined" => t("gpui.roomHistoryJoined"),
            _ => t("gpui.roomHistoryShared"),
        };
        if rights.history {
            let mut history_row = div().flex().flex_wrap().items_center().gap(px(4.));
            for (id, label) in [
                ("shared", t("gpui.roomHistoryShared")),
                ("invited", t("gpui.roomHistoryInvited")),
                ("joined", t("gpui.roomHistoryJoined")),
            ] {
                let control = format!("roomdlg-history-{id}");
                history_row = history_row.child(self.room_choice(
                    control.clone(),
                    room_busy_label(dialog.busy_control.as_deref(), &control, label),
                    history == id,
                    room_control_enabled(true, busy),
                    UiAction::RoomHistoryChoice(id),
                    cx,
                ));
            }
            history_section = history_section.child(history_row);
        } else {
            history_section = history_section
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.text)
                        .child(history_label),
                )
                .child(self.room_caption(t("gpui.roomReadOnly")));
        }
        if let Some(visible) = directory {
            join_section = join_section.child(self.render_directory_switch(
                access::AccessHost::Room,
                visible,
                rights.access,
                busy,
                cx,
            ));
        }
        let mut body = div().flex().flex_col().gap(px(12.)).child(join_section);
        // Demandes d'accès : affichées dès que la règle les permet, ou s'il
        // en reste d'une règle précédente.
        if sion_matrix::regle_accepte_demande(&rule) || !requests.is_empty() {
            body = body.child(
                self.room_section(t("gpui.access.requestsSection"), "knock").child(
                    self.render_access_requests(
                        access::AccessHost::Room,
                        &requests,
                        rights.invite && rights.ban,
                        busy,
                        cx,
                    ),
                ),
            );
        }
        body = body.child(history_section);
        let link = self.room_invite_link(room);
        let adresse = if alias.is_empty() {
            t("gpui.roomNoAddress").to_owned()
        } else {
            alias.clone()
        };
        let mut address_section = self
            .room_section(t("gpui.roomAddress"), "address")
            .child(self.room_caption(t("gpui.roomAliasHelp")))
            .child(div().text_size(px(12.)).text_color(p.text).child(adresse));
        if rights.alias {
            let busy_control = dialog.busy_control.as_deref();
            let libelle_publier = room_busy_label(
                busy_control,
                "roomdlg-alias-publish",
                t("gpui.roomAliasPublish"),
            );
            let libelle_retirer = room_busy_label(
                busy_control,
                "roomdlg-alias-remove",
                t("gpui.roomAliasRemove"),
            );
            let domaine = room_domain(room).unwrap_or_default().to_owned();
            address_section = address_section
                .child(
                    div()
                        .relative()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(self.record_bounds("roomdlg-alias-field"))
                        .child(div().text_size(px(12.)).text_color(p.muted).child("#"))
                        .child(
                            Input::new(&dialog.alias)
                                .w(px(220.))
                                .min_w_0()
                                .rounded(px(10.))
                                .bg(p.high)
                                .py(px(5.))
                                .disabled(busy),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(format!(":{domaine}")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            self.room_primary(
                                "roomdlg-alias-publish",
                                libelle_publier,
                                room_control_enabled(true, busy),
                            )
                            .child(self.record_bounds("roomdlg-alias-publish"))
                            .when(!busy, |bouton| {
                                bouton.on_click(cx.listener(|this, _, window, cx| {
                                    let Some(dialog) = &this.room_dialog else {
                                        return;
                                    };
                                    let local = dialog.alias.read(cx).value().trim().to_owned();
                                    let room = dialog.room.clone();
                                    match room_alias_full(&local, &room) {
                                        Ok(alias) => this.room_mutate(
                                            Mutation::RoomAlias,
                                            String::new(),
                                            json!({ "alias": alias }),
                                            "roomdlg-alias-publish",
                                            window,
                                            cx,
                                        ),
                                        Err(key) => {
                                            this.room_status(t(key).to_owned(), true);
                                            cx.notify();
                                        }
                                    }
                                }))
                            }),
                        )
                        .child(
                            self.bare_control(
                                "roomdlg-alias-remove",
                                if room_control_enabled(!alias.is_empty(), busy) {
                                    UiAction::RoomAliasRemove
                                } else {
                                    UiAction::Noop
                                },
                                cx,
                            )
                            .relative()
                            .px(px(12.))
                            .py(px(8.))
                            .text_size(px(12.))
                            .child(self.record_bounds("roomdlg-alias-remove"))
                            .child(libelle_retirer)
                            .when(room_control_enabled(!alias.is_empty(), busy), |bouton| {
                                bouton.hover(|d| d.bg(p.high).cursor_pointer())
                            })
                            .when(!room_control_enabled(!alias.is_empty(), busy), |bouton| {
                                bouton.opacity(0.4)
                            }),
                        ),
                );
        } else {
            address_section = address_section.child(self.room_caption(t("gpui.roomReadOnly")));
        }
        body = body.child(address_section);
        body = body.child(
            self.room_section(t("gpui.roomInviteLink"), "link")
                .child(div().text_size(px(11.)).text_color(p.text).child(link))
                .child(
                    self.control(
                        "roomdlg-copy-link",
                        UiAction::RoomCopyLink(self.room_invite_link(room)),
                        cx,
                    )
                    .relative()
                    .px(px(10.))
                    .py(px(6.))
                    .gap(px(6.))
                    .text_size(px(11.))
                    .child(self.record_bounds("roomdlg-copy-link"))
                    .child(Icon::new(IconName::Copy).size(px(13.)))
                    .child(t("spaces.copy")),
                ),
        );
        self.room_tab_content("access", body.into_any_element())
    }

    /// Lien d'invitation du salon, avec les serveurs de routage du compte et du
    /// vocal — le même que celui copié par « Copier le lien ».
    pub(super) fn room_invite_link(&self, room: &str) -> String {
        let salon = self.rooms.iter().find(|salon| salon.id == room);
        let servers = spaces::space_servers(&self.user_id(), salon);
        room_link(room, &servers)
    }
}

// ── Rôles et permissions ────────────────────────────────────────────────────

impl SionApp {
    /// Seuil courant d'une clé de `m.room.power_levels` (`events.<type>` incluse).
    fn room_threshold_value(power: &RoomPower, key: &str) -> i64 {
        match key {
            "events_default" => power.events_default,
            "state_default" => power.state_default,
            "invite" => power.invite,
            "kick" => power.kick,
            "ban" => power.ban,
            "redact" => power.redact,
            other => match other.split_once('.') {
                Some(("events", event)) => power.event(event),
                _ => power.users_default,
            },
        }
    }

    fn render_room_roles(&mut self, _room: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(dialog) = &self.room_dialog else {
            return div().into_any_element();
        };
        let overview = dialog.cached(&dialog.overview).cloned();
        let Some(overview) = overview else {
            return self.room_loading();
        };
        let power = room_power(&overview);
        let moi = overview["moi"].as_i64().unwrap_or_default();
        let me = overview["me"].as_str().unwrap_or_default().to_owned();
        let rights = room_rights(moi, &power);
        let busy_control = dialog.busy_control.clone();
        let editable = room_control_enabled(rights.roles, dialog.busy);
        let mut body = div().flex().flex_col().gap(px(12.));
        let mut thresholds = self.room_section(t("gpui.roomThresholds"), "thresholds");
        if !rights.roles {
            thresholds = thresholds.child(self.room_caption(t("gpui.roomReadOnly")));
        }
        for (key, label) in if editable {
            vec![
                ("events_default", t("gpui.roomThresholdSend")),
                ("invite", t("gpui.roomThresholdInvite")),
                ("kick", t("gpui.roomThresholdKick")),
                ("ban", t("gpui.roomThresholdBan")),
                ("state_default", t("gpui.roomThresholdEdit")),
                ("events.m.room.power_levels", t("gpui.roomThresholdPower")),
                ("events.m.room.pinned_events", t("gpui.roomThresholdPin")),
            ]
        } else {
            Vec::new()
        } {
            let current = Self::room_threshold_value(&power, key);
            let mut row = div()
                .id(SharedString::from(format!("roomdlg-threshold-row-{key}")))
                .relative()
                .flex()
                .items_center()
                .gap(px(8.))
                .py(px(3.))
                .child(self.record_bounds(&format!("roomdlg-threshold-row-{key}")))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(self.palette.text)
                        .child(label),
                );
            for level in [0i64, 50, 100] {
                let id = format!("roomdlg-threshold-{key}-{level}");
                let active = current == level
                    || (level == 50 && current >= 50 && current < 100)
                    || (level == 0 && current < 50)
                    || (level == 100 && current >= 100);
                let niveau = level.to_string();
                let libelle = room_busy_label(dialog.busy_control.as_deref(), &id, &niveau);
                row = row.child(self.room_choice(
                    id,
                    libelle,
                    active,
                    editable,
                    if editable {
                        UiAction::RoomThreshold(key, level)
                    } else {
                        UiAction::Noop
                    },
                    cx,
                ));
            }
            thresholds = thresholds.child(row);
        }
        body = body.child(thresholds);

        let mut members = self.room_section(t("gpui.roomMemberLevels"), "levels");
        for (index, member) in overview["membres"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let id = member["userId"].as_str().unwrap_or_default().to_owned();
            let name = member["displayName"].as_str().unwrap_or(&id).to_owned();
            let avatar = member["avatarUrl"].as_str().map(str::to_owned);
            let level = member["powerLevel"].as_i64().unwrap_or_default();
            let is_me = id == me;
            let mut row = div()
                .id(SharedString::from(format!("roomdlg-level-{index}")))
                .relative()
                .flex()
                .items_center()
                .gap(px(9.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(10.))
                .bg(self.palette.high)
                .child(self.record_bounds(&format!("roomdlg-level-{index}")))
                .child(self.avatar_tile(avatar.as_deref(), &name, 26., true))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(12.)).text_ellipsis().child(name))
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(self.palette.muted)
                                .text_ellipsis()
                                .child(id.clone()),
                        ),
                );
            if is_me {
                row = row.child(self.room_caption(t("gpui.roomRoleSelf")));
            } else if rights.roles {
                let mut choices = div().flex().gap(px(2.));
                for level_choice in [0i64, 50, 100] {
                    let active = room_role_key(level) == room_role_key(level_choice);
                    let target = id.clone();
                    let control = format!("roomdlg-role-{index}-{level_choice}");
                    let libelle = room_busy_label(
                        busy_control.as_deref(),
                        &control,
                        t(room_role_key(level_choice)),
                    );
                    let mut pastille =
                        self.room_choice(control, libelle, active, editable, UiAction::Noop, cx);
                    if editable {
                        pastille = pastille.on_click(cx.listener(move |this, _, window, cx| {
                            this.act(
                                UiAction::RoomMemberRole(target.clone(), level_choice),
                                window,
                                cx,
                            );
                        }));
                    }
                    choices = choices.child(pastille);
                }
                row = row.child(choices);
            } else {
                row = row.child(
                    div()
                        .text_size(px(10.))
                        .text_color(self.palette.muted)
                        .child(t(room_role_key(level))),
                );
            }
            members = members.child(row);
        }
        body = body.child(members);
        self.room_tab_content("roles", body.into_any_element())
    }
}

// ── Membres et bannis ───────────────────────────────────────────────────────

impl SionApp {
    fn render_room_members(&mut self, _room: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.room_dialog else {
            return div().into_any_element();
        };
        let overview = dialog.cached(&dialog.overview).cloned();
        let Some(overview) = overview else {
            return self.room_loading();
        };
        let power = room_power(&overview);
        let rights = room_rights(overview["moi"].as_i64().unwrap_or_default(), &power);
        let busy = dialog.busy;
        let choice = dialog.invite_choice.clone();
        let mut body = div().flex().flex_col().gap(px(12.));

        let mut members = self.room_section(t("members.title"), "members");
        for (index, member) in overview["membres"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let id = member["userId"].as_str().unwrap_or_default().to_owned();
            let name = member["displayName"].as_str().unwrap_or(&id).to_owned();
            let avatar = member["avatarUrl"].as_str().map(str::to_owned);
            let level = member["powerLevel"].as_i64().unwrap_or_default();
            members = members.child(
                div()
                    .id(SharedString::from(format!("roomdlg-member-{index}")))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(10.))
                    .bg(p.high)
                    .child(self.record_bounds(&format!("roomdlg-member-{index}")))
                    .child(self.avatar_tile(avatar.as_deref(), &name, 26., true))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(12.)).text_ellipsis().child(name))
                            .child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(p.muted)
                                    .text_ellipsis()
                                    .child(id),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .child(t(room_role_key(level))),
                    ),
            );
        }
        body = body.child(members);

        let invitations = overview["invitations"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut pending = self.room_section(
            t_args(
                "spaces.pendingInvitations",
                &[("count", invitations.len().to_string())],
            ),
            "invitations",
        );
        if invitations.is_empty() {
            pending = pending.child(self.room_caption(t("spaces.noPendingInvitations")));
        }
        for (index, invitation) in invitations.iter().enumerate() {
            let id = invitation["userId"].as_str().unwrap_or_default();
            let name = invitation["displayName"].as_str().unwrap_or(id);
            pending = pending.child(
                div()
                    .id(SharedString::from(format!("roomdlg-invitation-{index}")))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(self.record_bounds(&format!("roomdlg-invitation-{index}")))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .child(name.to_owned()),
                    )
                    .child(self.room_caption(t("spaces.awaitingAcceptance"))),
            );
        }
        body = body.child(pending);

        let banned = overview["bannis"].as_array().cloned().unwrap_or_default();
        let mut bans = self.room_section(t("gpui.roomBanned"), "bans");
        if banned.is_empty() {
            bans = bans.child(self.room_caption(t("gpui.roomNoBanned")));
        }
        for (index, entry) in banned.iter().enumerate() {
            let id = entry["userId"].as_str().unwrap_or_default().to_owned();
            let name = entry["displayName"].as_str().unwrap_or(&id).to_owned();
            let reason = entry["reason"].as_str().unwrap_or_default().to_owned();
            let mut row = div()
                .id(SharedString::from(format!("roomdlg-ban-{index}")))
                .relative()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(5.))
                .rounded(px(10.))
                .bg(p.high)
                .child(self.record_bounds(&format!("roomdlg-ban-{index}")))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_size(px(12.)).text_ellipsis().child(name))
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(p.muted)
                                .text_ellipsis()
                                .child(if reason.is_empty() {
                                    id.clone()
                                } else {
                                    reason
                                }),
                        ),
                );
            if room_control_enabled(rights.ban, busy) {
                let target = id.clone();
                row = row.child(
                    self.control(
                        SharedString::from(format!("roomdlg-unban-{index}")),
                        UiAction::Noop,
                        cx,
                    )
                    .relative()
                    .px(px(8.))
                    .py(px(4.))
                    .text_size(px(10.))
                    .child(self.record_bounds(&format!("roomdlg-unban-{index}")))
                    .child(t("gpui.roomUnban"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.room_mutate(
                            Mutation::Unban,
                            target.clone(),
                            Value::Null,
                            &format!("roomdlg-unban-{index}"),
                            window,
                            cx,
                        );
                    })),
                );
            }
            bans = bans.child(row);
        }
        if !rights.ban {
            bans = bans.child(self.room_caption(t("gpui.roomReadOnly")));
        }
        body = body.child(bans);

        if rights.invite {
            body = body.child(self.room_invite_section(choice, busy, cx));
        } else {
            body = body.child(
                self.room_section(t("gpui.roomInvitePeople"), "invite-denied")
                    .child(self.room_caption(t("gpui.roomReadOnly"))),
            );
        }
        self.room_tab_content("members", body.into_any_element())
    }

    fn room_invite_section(
        &mut self,
        choice: Option<(String, String)>,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.room_dialog else {
            return div().into_any_element();
        };
        let directory = dialog.cached(&dialog.directory).cloned();
        let already: HashSet<String> = dialog
            .cached(&dialog.overview)
            .map(|overview| {
                overview["membres"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .chain(overview["invitations"].as_array().into_iter().flatten())
                    .filter_map(|member| member["userId"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let mut section = self
            .room_section(t("gpui.roomInvitePeople"), "invite")
            .child(self.room_field(
                "invite-search",
                t("spaces.searchMember"),
                &dialog.invite_term,
            ))
            .child(
                self.control("roomdlg-invite-search", UiAction::Noop, cx)
                    .px(px(10.))
                    .py(px(6.))
                    .gap(px(6.))
                    .text_size(px(11.))
                    .child(Icon::new(IconName::Search).size(px(13.)))
                    .child(t("spaces.searchMember"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let term = this
                            .room_dialog
                            .as_ref()
                            .map(|dialog| dialog.invite_term.read(cx).value().trim().to_owned())
                            .unwrap_or_default();
                        if term.chars().count() < 2 {
                            return;
                        }
                        if let Some(dialog) = &mut this.room_dialog {
                            dialog.directory = None;
                            dialog.directory_term = term;
                        }
                        this.room_request(RoomRequest::Directory, window, cx);
                        cx.notify();
                    })),
            );
        if let Some(directory) = &directory {
            let users = directory["utilisateurs"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let mut results = div()
                .id("roomdlg-invite-results")
                .relative()
                .flex()
                .flex_col()
                .gap(px(1.))
                .child(self.record_bounds("roomdlg-invite-results"));
            if users.is_empty() {
                results = results.child(self.room_caption(t("spaces.noMemberResults")));
            }
            for (index, user) in users.iter().enumerate().take(10) {
                let id = user["userId"].as_str().unwrap_or_default().to_owned();
                if already.contains(&id) {
                    continue;
                }
                let name = user["displayName"].as_str().unwrap_or(&id).to_owned();
                let avatar = user["avatarUrl"].as_str().map(str::to_owned);
                let chosen = choice.as_ref().is_some_and(|(chosen, _)| chosen == &id);
                let target = (id.clone(), name.clone());
                results = results.child(
                    div()
                        .id(SharedString::from(format!("roomdlg-invite-result-{index}")))
                        .relative()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(9.))
                        .when(chosen, |d| d.bg(p.high))
                        .hover(|d| d.bg(p.high).cursor_pointer())
                        .child(self.record_bounds(&format!("roomdlg-invite-result-{index}")))
                        .child(self.avatar_tile(avatar.as_deref(), &name, 24., true))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().text_size(px(11.)).child(name))
                                .child(div().text_size(px(9.)).text_color(p.muted).child(id)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(dialog) = &mut this.room_dialog {
                                dialog.invite_choice = Some(target.clone());
                            }
                            cx.notify();
                        })),
                );
            }
            section = section.child(results);
        }
        if let Some((_, name)) = &choice {
            section = section.child(
                div()
                    .id("roomdlg-invite-choice")
                    .relative()
                    .child(self.record_bounds("roomdlg-invite-choice"))
                    .child(self.room_caption(name.clone())),
            );
        }
        let libelle = room_busy_label(
            self.room_dialog
                .as_ref()
                .and_then(|dialog| dialog.busy_control.as_deref()),
            "roomdlg-invite-send",
            t("gpui.roomInviteSend"),
        );
        let mut envoyer = self
            .room_primary(
                "roomdlg-invite-send",
                libelle,
                room_control_enabled(choice.is_some(), busy),
            )
            .child(self.record_bounds("roomdlg-invite-send"));
        if room_control_enabled(choice.is_some(), busy) {
            envoyer = envoyer.on_click(cx.listener(|this, _, window, cx| {
                let Some(dialog) = &this.room_dialog else {
                    return;
                };
                let Some((user, _)) = dialog.invite_choice.clone() else {
                    return;
                };
                this.room_mutate(
                    Mutation::Invite,
                    user,
                    Value::Null,
                    "roomdlg-invite-send",
                    window,
                    cx,
                );
            }));
        }
        section.child(envoyer).into_any_element()
    }
}

// ── Conservation ────────────────────────────────────────────────────────────

impl SionApp {
    fn render_room_conservation(&mut self, room: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.room_dialog else {
            return div().into_any_element();
        };
        let retention = dialog.cached(&dialog.conservation).cloned();
        let preview = dialog
            .cached(&dialog.conservation_preview)
            .cloned()
            .or_else(|| {
                retention
                    .as_ref()
                    .and_then(|value| value.get("conservation_preview"))
                    .cloned()
            });
        let unlimited = dialog.conservation_unlimited;
        let busy = dialog.busy;
        let Some(retention) = retention else {
            return self.room_loading();
        };
        let retention = retention
            .get("conservation")
            .cloned()
            .unwrap_or(Value::Null);
        let days = retention["scope"]["effectiveDays"].as_u64();
        let editable = retention["scope"]["editable"].as_bool().unwrap_or(false);
        let mut body = div().flex().flex_col().gap(px(10.)).child(
            div().text_size(px(12.)).text_color(p.text).child(t_args(
                "gpui.retentionCurrent",
                &[(
                    "duration",
                    days.map(|days| t_args("gpui.days", &[("count", days.to_string())]))
                        .unwrap_or_else(|| t("conservation.unlimited").to_owned()),
                )],
            )),
        );
        if !editable {
            body = body.child(self.room_caption(t("conservation.adminOnly")));
        } else {
            let peut = room_control_enabled(editable, busy);
            let checkbox = self
                .bare_control(
                    "roomdlg-conservation-unlimited",
                    if peut {
                        UiAction::RoomConservationUnlimited
                    } else {
                        UiAction::Noop
                    },
                    cx,
                )
                .relative()
                .w_full()
                .justify_start()
                .gap(px(8.))
                .px(px(2.))
                .py(px(4.))
                .text_size(px(12.))
                .text_color(p.text)
                .hover(|d| d.bg(p.high))
                .child(self.record_bounds("roomdlg-conservation-unlimited"))
                .child(
                    div()
                        .size(px(16.))
                        .flex_shrink_0()
                        .rounded(px(4.))
                        .border_1()
                        .border_color(if unlimited { p.accent } else { p.border })
                        .bg(if unlimited { p.accent } else { p.surface })
                        .text_color(p.on_accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(unlimited, |d| {
                            d.child(Icon::new(IconName::Check).size(px(12.)))
                        }),
                )
                .child(t("conservation.unlimited"))
                .when(!peut, |d| d.opacity(0.5));
            body = body
                .child(checkbox)
                .child(self.room_field(
                    "conservation-days",
                    t("conservation.customDays"),
                    &dialog.conservation_days,
                ))
                .child({
                    let libelle = room_busy_label(
                        dialog.busy_control.as_deref(),
                        "roomdlg-conservation-preview",
                        t("gpui.ui.preview_before_applying"),
                    );
                    self.room_primary(
                        "roomdlg-conservation-preview",
                        libelle,
                        room_control_enabled(true, busy),
                    )
                    .child(self.record_bounds("roomdlg-conservation-preview"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let Some(dialog) = &this.room_dialog else {
                            return;
                        };
                        let unlimited = dialog.conservation_unlimited;
                        let policy = if unlimited {
                            json!({ "mode": "unlimited" })
                        } else {
                            let Some(days) = dialog
                                .conservation_days
                                .read(cx)
                                .value()
                                .trim()
                                .parse::<u64>()
                                .ok()
                                .filter(|days| (1..=36500).contains(days))
                            else {
                                this.room_status(t("conservation.invalidPolicy").to_owned(), true);
                                cx.notify();
                                return;
                            };
                            json!({ "mode": "days", "days": days })
                        };
                        let room = dialog.room.clone();
                        this.room_mutate(
                            Mutation::ConservationPreview,
                            String::new(),
                            json!({ "changes": [{ "roomId": room, "policy": policy }] }),
                            "roomdlg-conservation-preview",
                            window,
                            cx,
                        );
                    }))
                });
            if let Some(preview) = preview {
                body = body
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(t("gpui.ui.preview_before_applying")),
                )
                .child(self.room_caption(t_args(
                    "gpui.retentionPreview",
                    &[
                        ("messages", preview["messages"].to_string()),
                        ("files", preview["files"].to_string()),
                        ("protected", preview["protectedFiles"].to_string()),
                    ],
                )))
                .child(self.room_caption(
                    t("gpui.ui.expired_items_will_be_deleted_by_the_server_this_operation_is_permanen"),
                ));
                let revision = preview["revision"].as_str().unwrap_or_default().to_owned();
                let changes = preview["changes"].clone();
                let libelle = room_busy_label(
                    dialog.busy_control.as_deref(),
                    "roomdlg-conservation-apply",
                    t("gpui.ui.confirm_and_apply_this_retention"),
                );
                body = body.child(
                    self.room_primary(
                        "roomdlg-conservation-apply",
                        libelle,
                        room_control_enabled(true, busy),
                    )
                    .child(self.record_bounds("roomdlg-conservation-apply"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.room_mutate(
                            Mutation::ConservationSave,
                            String::new(),
                            json!({ "changes": changes, "revision": revision }),
                            "roomdlg-conservation-apply",
                            window,
                            cx,
                        );
                    })),
                );
            }
        }
        let _ = room;
        self.room_tab_content("conservation", body.into_any_element())
    }
}

// ── Avancé ──────────────────────────────────────────────────────────────────

impl SionApp {
    fn render_room_advanced(&mut self, room: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.room_dialog else {
            return div().into_any_element();
        };
        let overview = dialog.cached(&dialog.overview).cloned();
        let Some(overview) = overview else {
            return self.room_loading();
        };
        let power = room_power(&overview);
        let rights = room_rights(overview["moi"].as_i64().unwrap_or_default(), &power);
        let encryption = overview["encryption"].as_str().map(str::to_owned);
        let prompt = dialog.encryption_prompt;
        let confirm_leave = dialog.confirm_leave;
        let mut body = div().flex().flex_col().gap(px(12.));

        let mut security = self
            .room_section(t("gpui.roomEncryption"), "encryption")
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.text)
                    .child(match &encryption {
                        Some(algorithm) => format!("{} · {algorithm}", t("gpui.roomEncrypted")),
                        None => t("gpui.roomNotEncrypted").to_owned(),
                    }),
            );
        if encryption.is_none() && rights.encryption {
            if prompt {
                security = security
                    .child(self.room_caption(t("gpui.roomEncryptionWarning")))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                self.control("roomdlg-encryption-cancel", UiAction::Noop, cx)
                                    .px(px(10.))
                                    .py(px(6.))
                                    .text_size(px(11.))
                                    .child(t("auth.cancel"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.act(UiAction::RoomEncryptionPrompt(false), window, cx);
                                    })),
                            )
                            .child(
                                self.danger_control(
                                    "roomdlg-encryption-confirm",
                                    UiAction::RoomEncryptionConfirm,
                                    cx,
                                )
                                .relative()
                                .px(px(10.))
                                .py(px(6.))
                                .rounded(px(8.))
                                .text_size(px(11.))
                                .child(self.record_bounds("roomdlg-encryption-confirm"))
                                .child(room_busy_label(
                                    dialog.busy_control.as_deref(),
                                    "roomdlg-encryption-confirm",
                                    t("gpui.roomEnableEncryption"),
                                )),
                            ),
                    );
            } else {
                security = security.child(
                    self.control(
                        "roomdlg-encryption-enable",
                        UiAction::RoomEncryptionPrompt(true),
                        cx,
                    )
                    .relative()
                    .px(px(10.))
                    .py(px(6.))
                    .text_size(px(11.))
                    .child(self.record_bounds("roomdlg-encryption-enable"))
                    .child(t("gpui.roomEnableEncryption")),
                );
            }
        } else if encryption.is_none() {
            security = security.child(self.room_caption(t("gpui.roomReadOnly")));
        }
        body = body.child(security);

        let version = overview["roomVersion"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        body = body.child(
            self.room_section(t("gpui.roomVersion"), "version").child(
                div()
                    .text_size(px(12.))
                    .text_color(p.text)
                    .child(if version.is_empty() {
                        "—".to_owned()
                    } else {
                        version
                    }),
            ),
        );

        let mut versions = self.room_section(t("gpui.roomClientVersions"), "versions");
        let entries = overview["versions"].as_array().cloned().unwrap_or_default();
        if entries.is_empty() {
            versions = versions.child(self.room_caption(t("gpui.roomNoVersions")));
        }
        for (index, entry) in entries.iter().enumerate() {
            versions = versions.child(
                div()
                    .id(SharedString::from(format!("roomdlg-version-{index}")))
                    .relative()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(self.record_bounds(&format!("roomdlg-version-{index}")))
                    .child(format!(
                        "{} · {} · {}",
                        entry["userId"].as_str().unwrap_or_default(),
                        entry["version"].as_str().unwrap_or_default(),
                        entry["os"].as_str().unwrap_or_default()
                    )),
            );
        }
        body = body.child(versions);

        let name = self
            .rooms
            .iter()
            .find(|salon| salon.id == room)
            .map(|salon| salon.name.clone())
            .unwrap_or_default();
        let voice = self
            .rooms
            .iter()
            .find(|salon| salon.id == room)
            .is_some_and(|salon| salon.has_voice);
        let mut leave = self.room_section(t("channels.leave"), "leave");
        if confirm_leave {
            leave = leave.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.text)
                    .child(t_args("channels.leaveConfirm", &[("name", name)])),
            );
            if voice {
                leave = leave.child(self.room_caption(t("channels.leaveVoiceHelp")));
            }
            leave = leave.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        self.control(
                            "roomdlg-leave-cancel",
                            UiAction::RoomLeaveConfirm(false),
                            cx,
                        )
                        .px(px(10.))
                        .py(px(6.))
                        .text_size(px(11.))
                        .child(t("auth.cancel")),
                    )
                    .child(
                        self.danger_control("roomdlg-leave-confirm", UiAction::Noop, cx)
                            .relative()
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(8.))
                            .text_size(px(11.))
                            .child(self.record_bounds("roomdlg-leave-confirm"))
                            .child(room_busy_label(
                                dialog.busy_control.as_deref(),
                                "roomdlg-leave-confirm",
                                t("channels.leaveAction"),
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.leave_current_room(window, cx);
                            })),
                    ),
            );
        } else {
            leave = leave
                .child(self.room_caption(t("gpui.roomLeaveHelp")))
                .child(
                    self.danger_control("roomdlg-leave", UiAction::RoomLeaveConfirm(true), cx)
                        .relative()
                        .px(px(10.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .text_size(px(11.))
                        .child(self.record_bounds("roomdlg-leave"))
                        .child(t("channels.leaveAction")),
                );
        }
        body = body.child(leave);
        self.room_tab_content("advanced", body.into_any_element())
    }

    /// Quitte le salon ouvert dans la fenêtre, en déconnectant d'abord son
    /// appel vocal comme le fait le client Tauri.
    pub(super) fn leave_current_room(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = &self.room_dialog else {
            return;
        };
        let room = dialog.room.clone();
        #[cfg(feature = "native-voice")]
        let connected = self.voice.room.as_deref() == Some(room.as_str());
        #[cfg(not(feature = "native-voice"))]
        let connected = false;
        if connected {
            self.act(UiAction::LeaveVoice, window, cx);
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let payload = json!({ "action": "leave", "room": room });
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.backend.directory.join("preview-room-actions.jsonl"))
            {
                use std::io::Write as _;
                let _ = writeln!(file, "{payload}");
            }
            self.rooms.retain(|salon| salon.id != room);
            if self.preferences.active_room.as_deref() == Some(room.as_str()) {
                self.preferences.active_room = None;
            }
            self.close_room_dialog(window, cx);
            cx.notify();
            return;
        }
        let is_dm = self
            .rooms
            .iter()
            .find(|salon| salon.id == room)
            .is_some_and(|salon| salon.is_dm);
        self.room_mutate(
            Mutation::Leave,
            String::new(),
            Value::Null,
            if is_dm {
                "roomdlg-dm-leave-confirm"
            } else {
                "roomdlg-leave-confirm"
            },
            window,
            cx,
        );
    }

    // ── Informations d'un MP ────────────────────────────────────────────────

    fn render_dm_info(&mut self, room: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(dialog) = &self.room_dialog else {
            return div().into_any_element();
        };
        let overview = dialog.cached(&dialog.overview).cloned();
        let Some(overview) = overview else {
            return self.room_loading();
        };
        let confirm = dialog.confirm_leave;
        let busy_control = dialog.busy_control.clone();
        let name = self
            .rooms
            .iter()
            .find(|salon| salon.id == room)
            .map(|salon| salon.name.clone())
            .unwrap_or_default();
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.room_identity(room, &overview))
            .child(self.room_caption(t("gpui.roomReadOnly")));
        let link = self.room_invite_link(room);
        body = body.child(
            self.room_section(t("members.title"), "dm-members").child(
                div().text_size(px(12.)).text_color(p.text).child(t_args(
                    "members.count",
                    &[(
                        "count",
                        overview["membres"]
                            .as_array()
                            .map(Vec::len)
                            .unwrap_or(0)
                            .to_string(),
                    )],
                )),
            ),
        );
        body = body.child(
            self.room_section(t("gpui.roomIdLabel"), "dm-id")
                .child(self.room_id_row(room, cx))
                .child(
                    self.control("roomdlg-dm-copy", UiAction::RoomCopyLink(link), cx)
                        .relative()
                        .px(px(10.))
                        .py(px(6.))
                        .gap(px(6.))
                        .text_size(px(11.))
                        .child(self.record_bounds("roomdlg-dm-copy"))
                        .child(Icon::new(IconName::Copy).size(px(13.)))
                        .child(t("spaces.copy")),
                ),
        );
        let mut leave = self.room_section(t("channels.leaveConversation"), "dm-leave");
        if confirm {
            leave = leave
                .child(div().text_size(px(12.)).text_color(p.text).child(t_args(
                    "channels.leaveConversationConfirm",
                    &[("name", name)],
                )))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            self.control(
                                "roomdlg-dm-leave-cancel",
                                UiAction::RoomLeaveConfirm(false),
                                cx,
                            )
                            .px(px(10.))
                            .py(px(6.))
                            .text_size(px(11.))
                            .child(t("auth.cancel")),
                        )
                        .child(
                            self.danger_control("roomdlg-dm-leave-confirm", UiAction::Noop, cx)
                                .relative()
                                .px(px(10.))
                                .py(px(6.))
                                .rounded(px(8.))
                                .text_size(px(11.))
                                .child(self.record_bounds("roomdlg-dm-leave-confirm"))
                                .child(room_busy_label(
                                    busy_control.as_deref(),
                                    "roomdlg-dm-leave-confirm",
                                    t("channels.leaveAction"),
                                ))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.leave_current_room(window, cx);
                                })),
                        ),
                );
        } else {
            leave = leave.child(
                self.danger_control("roomdlg-dm-leave", UiAction::RoomLeaveConfirm(true), cx)
                    .relative()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .text_size(px(11.))
                    .child(self.record_bounds("roomdlg-dm-leave"))
                    .child(t("channels.leaveAction")),
            );
        }
        body = body.child(leave);
        self.room_tab_content("dm", body.into_any_element())
    }
}

// ── Nettoyage des conversations privées vides ──────────────────────────────

impl SionApp {
    /// Demande la liste des MP vides, puis affiche la confirmation.
    pub(super) fn open_clean_dms(&mut self, cx: &mut Context<Self>) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Même règle que le chemin réel : l'aperçu lit les membres du
            // salon dans `details`, donc une conversation où quelqu'un est
            // encore présent n'est jamais proposée.
            let me = self.user_id().to_owned();
            let rooms: Vec<Value> = self
                .rooms
                .iter()
                .filter(|salon| {
                    crate::backend::clean_dm_rule(
                        salon.is_dm,
                        salon.is_space,
                        salon.is_soundboard,
                        &salon.membership,
                        salon.voice_users.len(),
                        self.details
                            .get(&salon.id)
                            .map(|details| details.membres.as_slice()),
                        &me,
                    )
                })
                .map(|salon| json!({ "room": salon.id, "name": salon.name }))
                .collect();
            if rooms.is_empty() {
                self.notice = Some((t("gpui.roomCleanDmsNone").into(), Instant::now()));
            } else {
                self.clean_dms = Some(rooms);
            }
            cx.notify();
            return;
        }
        let id = self.next_request();
        self.clean_dms_request = Some(id);
        self.backend.dispatch(Action::Query {
            id,
            kind: Query::CleanDms,
            room: String::new(),
            term: String::new(),
        });
        cx.notify();
    }

    /// Quitte chaque conversation listée. En aperçu, l'effet local tient lieu
    /// de serveur et le payload est écrit pour le vérificateur.
    pub(super) fn confirm_clean_dms(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(rooms) = self.clean_dms.clone() else {
            return;
        };
        let ids: Vec<String> = rooms
            .iter()
            .filter_map(|room| room["room"].as_str().map(str::to_owned))
            .collect();
        if ids.is_empty() {
            self.clean_dms = None;
            cx.notify();
            return;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.backend.directory.join("preview-room-actions.jsonl"))
            {
                use std::io::Write as _;
                let _ = writeln!(file, "{}", json!({ "action": "clean-dms", "rooms": ids }));
            }
            self.rooms.retain(|salon| !ids.contains(&salon.id));
            if self
                .preferences
                .active_room
                .as_ref()
                .is_some_and(|active| ids.contains(active))
            {
                self.preferences.active_room = None;
            }
            self.clean_dms = None;
            self.forget_preview_bounds("clean-dms");
            for id in &ids {
                self.forget_preview_bounds(&format!("channel-row-{id}"));
                self.forget_preview_bounds(&format!("compact-room-{id}"));
            }
            self.notice = Some((
                t_args("gpui.roomCleanDmsDone", &[("count", ids.len().to_string())]).into(),
                Instant::now(),
            ));
            cx.notify();
            return;
        }
        for room in ids {
            let id = self.next_request();
            self.backend.dispatch(Action::Mutate {
                id,
                kind: Mutation::Leave,
                room,
                target: String::new(),
                fields: Value::Null,
            });
        }
        self.clean_dms = None;
        self.forget_preview_bounds("clean-dms");
        self.notice = Some((
            t_args(
                "gpui.roomCleanDmsDone",
                &[("count", rooms.len().to_string())],
            )
            .into(),
            Instant::now(),
        ));
        cx.notify();
    }
}

// ── Lectures pour les gestionnaires d'actions ───────────────────────────────

impl SionApp {
    /// Droits du salon ouvert dans la fenêtre, relus à l'instant du clic.
    pub(super) fn room_current_rights(&self) -> Option<(String, i64, RoomRights)> {
        let dialog = self.room_dialog.as_ref()?;
        let overview = dialog.cached(&dialog.overview)?;
        let moi = overview["moi"].as_i64().unwrap_or_default();
        Some((
            dialog.room.clone(),
            moi,
            room_rights(moi, &room_power(overview)),
        ))
    }

    /// Espace parent du salon (premier rattachement), pour l'accès restreint.
    pub(super) fn room_parent_space(&self, room: &str) -> Option<String> {
        self.rooms
            .iter()
            .find(|salon| salon.is_space && salon.space_children.iter().any(|child| child == room))
            .map(|salon| salon.id.clone())
    }

    /// Niveau actuel d'un membre du salon (pour les garde-fous).
    pub(super) fn room_member_level(&self, user: &str) -> Option<i64> {
        let dialog = self.room_dialog.as_ref()?;
        let overview = dialog.cached(&dialog.overview)?;
        overview["membres"]
            .as_array()?
            .iter()
            .find(|member| member["userId"].as_str() == Some(user))
            .and_then(|member| member["powerLevel"].as_i64())
    }

    /// Rang d'un membre dans la liste (pour viser ses boutons de rôle).
    pub(super) fn room_member_index(&self, user: &str) -> Option<usize> {
        let dialog = self.room_dialog.as_ref()?;
        let overview = dialog.cached(&dialog.overview)?;
        overview["membres"]
            .as_array()?
            .iter()
            .position(|member| member["userId"].as_str() == Some(user))
    }
}

// ── Fixtures d'aperçu ───────────────────────────────────────────────────────

/// Ce que `Query::RoomSettings` renverrait pour ce salon, sans serveur.
/// Le salon `!preview-room-member` n'accorde aucun droit : la fenêtre doit s'y
/// réduire à la lecture, contrôles absents.
#[cfg(debug_assertions)]
pub(super) fn room_settings_fixture(room: &str) -> Value {
    let dm = room == "!preview-dm:sion.test";
    let (
        moi,
        name,
        topic,
        join_rule,
        history,
        alias,
        encryption,
        members,
        banned,
        invited,
        version,
    ) = if dm {
        (
            0i64,
            "Conversation privée",
            "",
            "invite",
            "shared",
            "",
            Value::Null,
            vec![
                json!({"userId": "@apercu:sion.test", "displayName": "Aperçu", "avatarUrl": Value::Null, "powerLevel": 0, "presence": "online"}),
                json!({"userId": "@camille:sion.test", "displayName": "Camille", "avatarUrl": Value::Null, "powerLevel": 0, "presence": "online"}),
            ],
            vec![],
            vec![],
            "10",
        )
    } else if room == "!preview-room-member:sion.test" {
        (
            0i64,
            "Salon sans droits",
            "Lecture seule pour ce compte",
            "invite",
            "shared",
            "",
            Value::Null,
            vec![
                json!({"userId": "@camille:sion.test", "displayName": "Camille", "avatarUrl": Value::Null, "powerLevel": 100, "presence": "online"}),
                json!({"userId": "@apercu:sion.test", "displayName": "Aperçu", "avatarUrl": Value::Null, "powerLevel": 0, "presence": "online"}),
            ],
            vec![],
            vec![],
            "10",
        )
    } else {
        (
            100i64,
            "Général",
            "Bienvenue dans notre espace de discussion",
            "invite",
            "shared",
            "#general:sion.test",
            Value::Null,
            vec![
                json!({"userId": "@camille:sion.test", "displayName": "Camille", "avatarUrl": Value::Null, "powerLevel": 100, "presence": "online"}),
                json!({"userId": "@alex:sion.test", "displayName": "Alex", "avatarUrl": Value::Null, "powerLevel": 50, "presence": "online"}),
                json!({"userId": "@apercu:sion.test", "displayName": "Aperçu", "avatarUrl": Value::Null, "powerLevel": 0, "presence": "online"}),
                json!({"userId": "@lou:sion.test", "displayName": "Lou", "avatarUrl": Value::Null, "powerLevel": 0, "presence": "unavailable"}),
                json!({"userId": "@sam:sion.test", "displayName": "Sam", "avatarUrl": Value::Null, "powerLevel": 0, "presence": "offline"}),
            ],
            vec![
                json!({"userId": "@troll:sion.test", "displayName": "Troll", "reason": "Spam répété"}),
                json!({"userId": "@robot:sion.test", "displayName": "Robot", "reason": ""}),
            ],
            vec![json!({"userId": "@invite:sion.test", "displayName": "Invité"})],
            "10",
        )
    };
    json!({
        "name": name,
        "topic": topic,
        "me": "@apercu:sion.test",
        "moi": moi,
        "niveauEtat": 50,
        "niveauInvitation": 50,
        "niveauSuppression": 50,
        "peutEcrire": true,
        "regleAcces": join_rule,
        "membres": members,
        "bannis": banned,
        "invitations": invited,
        // Une demande d'accès à traiter, visible des modérateurs seulement.
        "demandes": if moi >= 50 {
            json!([{"userId": "@paul:sion.test", "displayName": "Paul", "reason": "Salut, c'est Paul du Discord"}])
        } else {
            json!([])
        },
        "directory": false,
        "joinRule": join_rule,
        "allow": if join_rule == "restricted" {
            json!([{"type": "m.room_membership", "room_id": "!preview-space:sion.test"}])
        } else {
            Value::Null
        },
        "historyVisibility": history,
        "alias": alias,
        "encryption": encryption,
        "roomVersion": version,
        "roomType": if room == "!preview-3:sion.test" { "m.voice_channel" } else { "" },
        "powerLevels": {
            "users_default": 0,
            "events_default": 0,
            "state_default": 50,
            "invite": 50,
            "kick": 50,
            "ban": 50,
            "redact": 50,
            "events": {
                "m.room.name": 50,
                "m.room.join_rules": 50,
                "m.room.history_visibility": 50,
                "m.room.power_levels": 100,
                "m.room.pinned_events": 50
            }
        },
        "versions": [
            {"userId": "@apercu:sion.test", "version": "2.0.3", "os": "linux", "ts": 1793952000000i64},
            {"userId": "@camille:sion.test", "version": "2.0.2", "os": "android", "ts": 1793951000000i64}
        ]
    })
}

#[cfg(debug_assertions)]
pub(super) fn room_conservation_fixture(room: &str) -> Value {
    json!({
        "conservation": {
            "scope": {
                "effectiveDays": 30,
                "editable": room != "!preview-room-member:sion.test",
                "unlimited": false
            },
            "messages": 42,
            "files": 7,
            "protectedFiles": 3,
        },
    })
}

// ── Tests des fonctions pures ──────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::{
        RoomMenuEntry, level_guard, room_alias_full, room_alias_local,
        room_apply_overrides, room_busy_label, room_control_enabled, room_domain, room_link,
        room_menu_entries, room_optimistic, room_overrides, room_power, room_rights, room_role_key,
        room_save_enabled,
    };
    use crate::backend::{Mutation, clean_dm_rule};
    use serde_json::json;
    use sion_matrix::MembreSalon;

    fn member(id: &str) -> MembreSalon {
        MembreSalon {
            user_id: id.into(),
            display_name: id.into(),
            avatar_url: None,
            power_level: 0,
            presence: None,
        }
    }

    #[test]
    fn le_menu_propose_parametres_invitation_et_depart_selon_les_droits() {
        // Gestionnaire d'un salon : toutes les entrées, dans l'ordre du menu.
        let entries = room_menu_entries(false, Some(true), true);
        assert_eq!(
            entries,
            vec![
                RoomMenuEntry::MarkRead,
                RoomMenuEntry::Settings,
                RoomMenuEntry::Invite,
                RoomMenuEntry::CopyLink,
                RoomMenuEntry::Conservation,
                RoomMenuEntry::Leave,
            ]
        );
        // Compte sans droits : pas d'invitation ni de conservation, mais les
        // informations restent accessibles (la fenêtre s'ouvre en lecture).
        let entries = room_menu_entries(false, Some(false), false);
        assert_eq!(
            entries,
            vec![
                RoomMenuEntry::MarkRead,
                RoomMenuEntry::Settings,
                RoomMenuEntry::CopyLink,
                RoomMenuEntry::Leave,
            ]
        );
        // Détails pas encore chargés : on propose les paramètres, la fenêtre
        // décidera des droits ; la conservation reste offerte (elle ne dépend
        // pas des droits du salon).
        let entries = room_menu_entries(false, None, false);
        assert!(entries.contains(&RoomMenuEntry::Conservation));
    }

    #[test]
    fn un_mp_ne_propose_pas_la_gestion_du_salon() {
        let entries = room_menu_entries(true, Some(true), true);
        assert!(!entries.contains(&RoomMenuEntry::Invite));
        assert!(!entries.contains(&RoomMenuEntry::Conservation));
        assert_eq!(entries.last(), Some(&RoomMenuEntry::Leave));
    }

    #[test]
    fn l_onglet_des_mp_ne_propose_que_le_nettoyage() {
        assert_eq!(super::dm_tab_menu_entries(), vec![RoomMenuEntry::CleanDms]);
    }

    #[test]
    fn les_droits_par_controle_suivent_les_seuils_de_puissance() {
        let overview = json!({
            "moi": 50,
            "powerLevels": {
                "state_default": 50,
                "invite": 0,
                "ban": 50,
                "events": {
                    "m.room.name": 50,
                    "m.room.join_rules": 50,
                    "m.room.history_visibility": 100,
                    "m.room.power_levels": 100,
                    "m.room.encryption": 100
                }
            }
        });
        let power = room_power(&overview);
        let rights = room_rights(50, &power);
        assert!(rights.edit);
        assert!(rights.access);
        // La visibilité de l'historique exige 100 dans ce salon.
        assert!(!rights.history);
        assert!(!rights.roles);
        assert!(rights.invite);
        assert!(rights.ban);
        assert!(!rights.encryption);
        // L'adresse publiée suit `state_default` (50) : ce compte y a droit.
        assert!(rights.alias);

        // Sans droit : aucun contrôle d'administration.
        let rights = room_rights(
            0,
            &room_power(&json!({
                "powerLevels": {"state_default": 50, "invite": 50, "ban": 50}
            })),
        );
        assert!(!rights.edit && !rights.access && !rights.invite && !rights.ban);

        // Créateur (infini) : tout est permis, même au-delà de 100.
        let rights = room_rights(
            i64::MAX,
            &room_power(&json!({
                "powerLevels": {"state_default": 100}
            })),
        );
        assert!(rights.edit && rights.roles && rights.encryption);
    }

    #[test]
    fn les_garde_fous_de_niveau_refusent_soi_meme_les_pairs_et_le_depassement() {
        assert_eq!(level_guard(100, 0, 50, false), Ok(()));
        assert_eq!(
            level_guard(100, 0, 100, false),
            Err("gpui.roomLevelAboveOwn")
        );
        assert_eq!(level_guard(50, 50, 0, false), Err("gpui.roomLevelPeer"));
        assert_eq!(level_guard(100, 0, 0, true), Err("gpui.roomLevelSelf"));
        assert_eq!(level_guard(100, 0, 42, false), Err("gpui.roomLevelChoices"));
        // Le créateur (infini) peut tout, sauf se rétrograder lui-même.
        assert_eq!(level_guard(i64::MAX, 100, 0, false), Ok(()));
        assert_eq!(
            level_guard(i64::MAX, 100, 0, true),
            Err("gpui.roomLevelSelf")
        );
    }

    #[test]
    fn les_roles_suivent_les_trois_paliers_du_client_tauri() {
        assert_eq!(room_role_key(100), "spaces.admin");
        assert_eq!(room_role_key(50), "spaces.moderator");
        assert_eq!(room_role_key(0), "spaces.member");
    }

    #[test]
    fn la_regle_de_nettoyage_des_mp_reprend_celle_de_tauri() {
        let me = "@apercu:sion.test";
        let only_me = vec![member(me)];
        assert!(clean_dm_rule(
            true,
            false,
            false,
            "join",
            0,
            Some(&only_me),
            me
        ));
        // Quelqu'un est encore là : on ne quitte pas.
        let two = vec![member(me), member("@camille:sion.test")];
        assert!(!clean_dm_rule(
            true,
            false,
            false,
            "join",
            0,
            Some(&two),
            me
        ));
        // Un participant vocal, une bibliothèque, un salon : hors règle.
        assert!(!clean_dm_rule(
            true,
            false,
            false,
            "join",
            1,
            Some(&only_me),
            me
        ));
        assert!(!clean_dm_rule(
            true,
            false,
            true,
            "join",
            0,
            Some(&only_me),
            me
        ));
        assert!(!clean_dm_rule(
            false,
            false,
            false,
            "join",
            0,
            Some(&only_me),
            me
        ));
        assert!(!clean_dm_rule(
            true,
            true,
            false,
            "join",
            0,
            Some(&only_me),
            me
        ));
        // Détails inconnus : on ne décide pas à la place du serveur.
        assert!(!clean_dm_rule(true, false, false, "join", 0, None, me));
        // Invitation non acceptée : rien à quitter.
        assert!(!clean_dm_rule(
            true,
            false,
            false,
            "invite",
            0,
            Some(&only_me),
            me
        ));
    }

    #[test]
    fn le_lien_du_salon_reprend_le_format_du_client_tauri() {
        assert_eq!(
            room_link("!preview-0:sion.test", &["sion.test".into()]),
            "https://join.sionchat.fr/#/!preview-0%3Asion.test?via=sion.test"
        );
        assert_eq!(
            room_link("!a:b.test", &[]),
            "https://join.sionchat.fr/#/!a%3Ab.test"
        );
    }

    #[test]
    fn la_visibilite_de_l_historique_envoyee_survit_a_une_relecture_ancienne() {
        let mut overview = json!({
            "historyVisibility": "shared",
            "joinRule": "invite",
            "powerLevels": {"events": {"m.room.pinned_events": 50}},
        });
        let fields = json!({ "value": "invited" });
        let mut overrides = room_overrides(&Mutation::RoomHistory, "", &fields);
        assert_eq!(overrides.len(), 1);
        // La relecture qui précède la synchro renvoie l'ancienne valeur.
        room_apply_overrides(&mut overview, &mut overrides);
        assert_eq!(overview["historyVisibility"], json!("invited"));
        assert_eq!(overrides.len(), 1, "non confirmé : l'override reste");
        // Une relecture suivante confirme : l'override tombe.
        room_apply_overrides(&mut overview, &mut overrides);
        assert_eq!(overview["historyVisibility"], json!("invited"));
        assert!(
            overrides.is_empty(),
            "la valeur confirmée doit libérer l'override"
        );
    }

    #[test]
    fn chaque_mutation_porte_les_champs_que_la_fenetre_doit_garder() {
        let edit = room_overrides(
            &Mutation::RoomEdit,
            "",
            &json!({"name": "Nouveau", "topic": "Sujet"}),
        );
        assert_eq!(edit.len(), 2);
        let rule = room_overrides(
            &Mutation::RoomJoinRule,
            "",
            &json!({"rule": "restricted", "allow": ["!espace:sion.test"]}),
        );
        assert_eq!(rule[0].0, vec!["joinRule".to_owned()]);
        assert_eq!(rule[1].0, vec!["allow".to_owned()]);
        let threshold = room_overrides(
            &Mutation::RoomPowerLevels,
            "",
            &json!({"key": "events.m.room.pinned_events", "level": 100}),
        );
        assert_eq!(
            threshold[0].0,
            vec![
                "powerLevels".to_owned(),
                "events".to_owned(),
                "m.room.pinned_events".to_owned()
            ]
        );
        let member = room_overrides(
            &Mutation::RoomPowerLevels,
            "@alex:sion.test",
            &json!({"level": 50}),
        );
        assert_eq!(
            member[0].0,
            vec![
                "powerLevels".to_owned(),
                "users".to_owned(),
                "@alex:sion.test".to_owned()
            ]
        );
        let crypt = room_overrides(&Mutation::RoomEncryption, "", &json!({"confirmed": true}));
        assert_eq!(crypt[0].1, json!("m.megolm.v1.aes-sha2"));
        let alias = room_overrides(&Mutation::RoomAlias, "", &json!({"alias": "#x:sion.test"}));
        assert_eq!(alias[0].0, vec!["alias".to_owned()]);
        assert_eq!(alias[0].1, json!("#x:sion.test"));
    }

    #[test]
    fn l_apercu_optimiste_suit_le_payload_sans_relecture() {
        let mut overview = json!({
            "moi": 100,
            "membres": [{"userId": "@alex:sion.test", "powerLevel": 0}],
            "bannis": [{"userId": "@troll:sion.test"}],
            "invitations": [],
        });
        room_optimistic(
            &mut overview,
            &Mutation::RoomPowerLevels,
            "@alex:sion.test",
            &json!({"level": 50}),
        );
        assert_eq!(overview["membres"][0]["powerLevel"], json!(50));
        assert_eq!(
            overview["powerLevels"]["users"]["@alex:sion.test"],
            json!(50)
        );
        room_optimistic(
            &mut overview,
            &Mutation::Unban,
            "@troll:sion.test",
            &json!(null),
        );
        assert_eq!(overview["bannis"], json!([]));
        room_optimistic(
            &mut overview,
            &Mutation::Invite,
            "@nouveau:sion.test",
            &json!(null),
        );
        assert_eq!(
            overview["invitations"][0]["userId"],
            json!("@nouveau:sion.test")
        );
    }

    #[test]
    fn enregistrer_reste_gris_sans_changement_et_pendant_l_envoi() {
        assert!(!room_save_enabled(
            "Général",
            "Sujet",
            "Général",
            "Sujet",
            false
        ));
        // Les espaces de bord ne comptent pas comme un changement de nom.
        assert!(!room_save_enabled(
            " Général ",
            "Sujet",
            "Général",
            "Sujet",
            false
        ));
        assert!(room_save_enabled(
            "Général 2",
            "Sujet",
            "Général",
            "Sujet",
            false
        ));
        assert!(room_save_enabled(
            "Général",
            "Autre sujet",
            "Général",
            "Sujet",
            false
        ));
        // Pendant l'envoi, même modifié, il reste inerte.
        assert!(!room_save_enabled(
            "Général 2",
            "Sujet",
            "Général",
            "Sujet",
            true
        ));
    }

    #[test]
    fn tous_les_controles_modifiables_sont_inertes_pendant_une_operation() {
        assert!(room_control_enabled(true, false));
        assert!(!room_control_enabled(true, true));
        assert!(!room_control_enabled(false, false));
        // Le contrôle cliqué affiche « … », les autres gardent leur libellé.
        assert_eq!(
            room_busy_label(Some("roomdlg-save"), "roomdlg-save", "Enregistrer"),
            "…"
        );
        assert_eq!(
            room_busy_label(
                Some("roomdlg-save"),
                "roomdlg-history-invited",
                "Depuis l'invitation"
            ),
            "Depuis l'invitation"
        );
    }

    #[test]
    fn l_alias_se_construit_sur_le_domaine_du_salon() {
        assert_eq!(room_domain("!abc:sionchat.fr"), Some("sionchat.fr"));
        assert_eq!(room_domain("!abc"), None);
        assert_eq!(room_alias_local("#general:sion.test"), "general");
        assert_eq!(room_alias_local(""), "");
        assert_eq!(
            room_alias_full(" général ", "!abc:sionchat.fr"),
            Ok("#général:sionchat.fr".into())
        );
        // Le dièse saisi par erreur est toléré, pas un second domaine.
        assert_eq!(
            room_alias_full("#salon", "!abc:sionchat.fr"),
            Ok("#salon:sionchat.fr".into())
        );
        assert_eq!(
            room_alias_full("", "!abc:sion.fr"),
            Err("gpui.roomAliasInvalid")
        );
        assert_eq!(
            room_alias_full("a b", "!abc:sion.fr"),
            Err("gpui.roomAliasInvalid")
        );
        assert_eq!(
            room_alias_full("a:b", "!abc:sion.fr"),
            Err("gpui.roomAliasInvalid")
        );
        assert_eq!(
            room_alias_full("salon", "!abc"),
            Err("gpui.roomAliasInvalid")
        );
    }
}
