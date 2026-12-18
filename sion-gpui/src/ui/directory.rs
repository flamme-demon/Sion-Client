//! Annuaire et « Rejoindre » partagés par la page Découvrir et l'assistant
//! d'accueil.
//!
//! - Un seul champ accepte un lien d'invitation matrix.to, une URI `matrix:`,
//!   un alias ou un ID : le backend (`Mutation::JoinAny`) devine s'il s'agit
//!   d'un salon ou d'un Espace, entre directement ou demande l'accès.
//! - L'annuaire public liste le serveur du compte par défaut, ou n'importe
//!   quel serveur Matrix (matrix.org…) si le serveur fédère.
//! - Chaque entrée dit ce qu'on peut y faire : rejoindre, demander l'accès
//!   (`knock`, avec un message facultatif), patienter, ou ouvrir.
//!
//! En aperçu, rien ne part au réseau : listes et réponses viennent de
//! fixtures, et chaque geste est consigné dans
//! `preview-directory-actions.jsonl` pour le harnais.
use super::*;
use super::components::{initial_color, room_initial};

/// Issue d'un geste sur une entrée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum JoinState {
    Busy,
    Joined,
    Knocked,
    Failed(String),
}

impl JoinState {
    #[cfg(debug_assertions)]
    fn id(&self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::Joined => "joined",
            Self::Knocked => "knocked",
            Self::Failed(_) => "failed",
        }
    }
}

/// Surface qui affiche l'annuaire : « Ouvrir » n'a de sens que dans
/// Découvrir, l'assistant se contente de « Rejoint ».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DirectoryHost {
    Discover,
    Onboarding,
}

/// Ce qu'une entrée propose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EntryAction {
    Open,
    Join,
    Knock,
    Pending,
}

pub(super) struct Directory {
    pub server: Entity<InputState>,
    pub search: Entity<InputState>,
    pub address: Entity<InputState>,
    pub reason: Entity<InputState>,
    /// Liste en cours de chargement.
    pub request: Option<u64>,
    /// Serveur de la liste affichée (vide = celui du compte), pour le `via`.
    pub browsed: String,
    pub entries: Option<Vec<Value>>,
    pub error: Option<String>,
    /// Gestes en cours : requête → salon visé.
    pub actions: HashMap<u64, String>,
    pub states: HashMap<String, JoinState>,
    /// Entrée dont le message de demande est déplié.
    pub knocking: Option<String>,
    /// « Rejoindre » par lien ou identifiant.
    pub address_request: Option<u64>,
    pub address_result: Option<Result<Value, String>>,
    /// Saisie d'un autre serveur Matrix dépliée.
    pub server_open: bool,
    /// Frappe dans la recherche : seule la dernière relance la liste.
    search_generation: u64,
    _subscriptions: Vec<Subscription>,
}

/// Ce qu'une entrée de l'annuaire propose, d'après l'adhésion locale, la
/// règle d'accès et les demandes déjà envoyées.
pub(super) fn entry_action(entry: &Value, state: Option<&JoinState>, knocked: bool) -> EntryAction {
    match state {
        Some(JoinState::Joined) => return EntryAction::Open,
        Some(JoinState::Knocked) => return EntryAction::Pending,
        _ => {}
    }
    match entry["membership"].as_str() {
        Some("join") => return EntryAction::Open,
        Some("knock") => return EntryAction::Pending,
        Some("invite") => return EntryAction::Join,
        _ => {}
    }
    if knocked {
        return EntryAction::Pending;
    }
    match entry["join_rule"].as_str() {
        Some("knock") => EntryAction::Knock,
        _ => EntryAction::Join,
    }
}

/// Cible à rejoindre : l'alias s'il existe (il porte son serveur), sinon un
/// lien matrix.to avec le serveur parcouru en `via` (un ID seul ne suffit
/// pas pour un salon d'un autre serveur).
pub(super) fn entry_target(entry: &Value, browsed: &str) -> String {
    if let Some(alias) = entry["canonical_alias"].as_str().filter(|a| !a.is_empty()) {
        return alias.to_owned();
    }
    let id = entry["room_id"].as_str().unwrap_or_default();
    if browsed.is_empty() {
        id.to_owned()
    } else {
        format!("https://matrix.to/#/{id}?via={browsed}")
    }
}

/// Le serveur d'un identifiant Matrix (`@nom:serveur` → `serveur`).
pub(super) fn server_of(user_id: &str) -> &str {
    user_id.split_once(':').map_or("", |(_, serveur)| serveur)
}

impl Directory {
    #[cfg(debug_assertions)]
    pub(super) fn status(&self, cx: &App) -> Value {
        let mut states: Vec<_> = self
            .states
            .iter()
            .map(|(room, state)| json!({ "room": room, "state": state.id() }))
            .collect();
        states.sort_by(|a, b| a["room"].as_str().cmp(&b["room"].as_str()));
        json!({
            "server": self.server.read(cx).value().to_string(),
            "browsed": self.browsed,
            "loading": self.request.is_some(),
            "entries": self.entries.as_ref().map(Vec::len),
            "error": self.error,
            "states": states,
            "knocking": self.knocking,
            "server_open": self.server_open,
            "address_busy": self.address_request.is_some(),
            "address_result": match &self.address_result {
                Some(Ok(data)) => data.clone(),
                Some(Err(error)) => json!({ "error": error }),
                None => Value::Null,
            },
        })
    }
}

impl SionApp {
    /// Crée l'état de l'annuaire au premier affichage et lance la liste.
    pub(super) fn directory_ensure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.directory.is_some() {
            return;
        }
        let own = server_of(self.user_id()).to_owned();
        let server = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if own.is_empty() {
                t("gpui.access.serverPlaceholder").to_owned()
            } else {
                own.clone()
            })
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("gpui.access.search")));
        let address =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("gpui.access.addressPlaceholder")));
        let reason =
            cx.new(|cx| InputState::new(window, cx).placeholder(t("gpui.access.reasonPlaceholder")));
        let mut subscriptions = vec![cx.subscribe_in(
            &server,
            window,
            |this, _, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::PressEnter { secondary: false, .. }) {
                    this.directory_browse(cx);
                }
                cx.notify();
            },
        )];
        // La recherche se relance d'elle-même après une courte pause de
        // frappe (plus de bouton « Parcourir » à côté), ou tout de suite sur
        // Entrée.
        subscriptions.push(cx.subscribe_in(
            &search,
            window,
            |this, _, event: &InputEvent, _window, cx| {
                match event {
                    InputEvent::PressEnter { secondary: false, .. } => this.directory_browse(cx),
                    InputEvent::Change => {
                        let Some(directory) = &mut this.directory else {
                            return;
                        };
                        directory.search_generation += 1;
                        let generation = directory.search_generation;
                        cx.spawn(async move |view, cx| {
                            cx.background_executor()
                                .timer(Duration::from_millis(400))
                                .await;
                            let _ = view.update(cx, |this, cx| {
                                if this
                                    .directory
                                    .as_ref()
                                    .is_some_and(|d| d.search_generation == generation)
                                {
                                    this.directory_browse(cx);
                                }
                            });
                        })
                        .detach();
                    }
                    _ => {}
                }
                cx.notify();
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &address,
            window,
            |this, _, event: &InputEvent, _window, cx| {
                match event {
                    InputEvent::PressEnter { secondary: false, .. } => this.directory_join_address(cx),
                    InputEvent::Change => {
                        if let Some(directory) = &mut this.directory {
                            if directory.address_request.is_none() {
                                directory.address_result = None;
                            }
                        }
                    }
                    _ => {}
                }
                cx.notify();
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &reason,
            window,
            |this, _, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::PressEnter { secondary: false, .. }) {
                    if let Some(room) = this.directory.as_ref().and_then(|d| d.knocking.clone()) {
                        this.directory_send_knock(room, cx);
                    }
                }
                cx.notify();
            },
        ));
        self.directory = Some(Directory {
            server,
            search,
            address,
            reason,
            request: None,
            browsed: String::new(),
            entries: None,
            error: None,
            actions: HashMap::new(),
            states: HashMap::new(),
            knocking: None,
            address_request: None,
            address_result: None,
            server_open: false,
            search_generation: 0,
            _subscriptions: subscriptions,
        });
        self.directory_browse(cx);
    }

    /// Relit l'annuaire du serveur saisi (vide = celui du compte).
    pub(super) fn directory_browse(&mut self, cx: &mut Context<Self>) {
        let Some(directory) = &mut self.directory else {
            return;
        };
        let server = crate::backend::discover_term(&directory.server.read(cx).value())
            .0
            .unwrap_or_default()
            .to_owned();
        let search = directory.search.read(cx).value().trim().to_owned();
        directory.error = None;
        directory.knocking = None;
        let own = server_of(self.user_id());
        // Son propre serveur saisi en toutes lettres reste « le sien » : les
        // ID locaux n'ont pas besoin de `via`.
        let server = if server == own { String::new() } else { server };
        // Retour à son serveur : la saisie d'un autre serveur se replie.
        if server.is_empty() {
            if let Some(directory) = &mut self.directory {
                directory.server_open = false;
            }
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let entries = preview_directory(&server, &search);
            if let Some(directory) = &mut self.directory {
                directory.browsed = server.clone();
                directory.request = None;
                match entries {
                    Ok(entries) => directory.entries = Some(entries),
                    Err(error) => {
                        directory.entries = None;
                        directory.error = Some(error);
                    }
                }
            }
            self.preview_directory_action(json!({ "action": "browse", "server": server, "search": search }));
            cx.notify();
            return;
        }
        let id = self.next_request();
        if let Some(directory) = &mut self.directory {
            directory.request = Some(id);
            directory.browsed = server.clone();
        }
        self.backend.dispatch(Action::Query {
            id,
            kind: Query::Discover,
            room: String::new(),
            term: format!("{server}\n{search}"),
        });
        cx.notify();
    }

    /// « Rejoindre » d'une entrée de l'annuaire (salon ou Espace).
    pub(super) fn directory_join(&mut self, room: String, target: String, cx: &mut Context<Self>) {
        self.directory_mutate(Mutation::JoinAny, room, target, json!({}), cx);
    }

    /// Déplie le message facultatif d'une demande d'accès.
    pub(super) fn directory_start_knock(&mut self, room: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(directory) = &mut self.directory {
            directory.knocking = Some(room);
            let reason = directory.reason.clone();
            reason.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.focus(window, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn directory_send_knock(&mut self, room: String, cx: &mut Context<Self>) {
        let Some(directory) = &mut self.directory else {
            return;
        };
        let reason = directory.reason.read(cx).value().trim().to_owned();
        directory.knocking = None;
        let target = directory
            .entries
            .iter()
            .flatten()
            .find(|entry| entry["room_id"] == room.as_str())
            .map(|entry| entry_target(entry, &directory.browsed))
            .unwrap_or_else(|| room.clone());
        self.directory_mutate(Mutation::Knock, room, target, json!({ "reason": reason }), cx);
    }

    fn directory_mutate(
        &mut self,
        kind: Mutation,
        room: String,
        target: String,
        fields: Value,
        cx: &mut Context<Self>,
    ) {
        if let Some(directory) = &mut self.directory {
            directory.states.insert(room.clone(), JoinState::Busy);
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let knock = matches!(kind, Mutation::Knock);
            self.preview_directory_action(json!({
                "action": if knock { "knock" } else { "join" },
                "room": room,
                "target": target,
                "reason": fields["reason"],
            }));
            let entry = self
                .directory
                .as_ref()
                .and_then(|d| d.entries.as_ref())
                .and_then(|entries| entries.iter().find(|e| e["room_id"] == room.as_str()).cloned())
                .unwrap_or_default();
            // Fixture : « restricted » refuse (pas membre de l'Espace),
            // « knock_restricted » retombe sur une demande, comme le backend.
            let rule = entry["join_rule"].as_str().unwrap_or("public");
            let state = if knock || rule == "knock_restricted" {
                self.remember_knock(&room);
                JoinState::Knocked
            } else if rule == "restricted" {
                JoinState::Failed(t("gpui.access.restrictedRefused").to_owned())
            } else {
                JoinState::Joined
            };
            if let Some(directory) = &mut self.directory {
                directory.states.insert(room, state);
            }
            cx.notify();
            return;
        }
        let id = self.next_request();
        if let Some(directory) = &mut self.directory {
            directory.actions.insert(id, room.clone());
        }
        self.backend.dispatch(Action::Mutate {
            id,
            kind,
            room: String::new(),
            target,
            fields,
        });
        cx.notify();
    }

    /// Le champ unique : lien d'invitation, alias ou identifiant.
    pub(super) fn directory_join_address(&mut self, cx: &mut Context<Self>) {
        let Some(directory) = &mut self.directory else {
            return;
        };
        if directory.address_request.is_some() {
            return;
        }
        let address = directory.address.read(cx).value().trim().to_owned();
        if address.is_empty() {
            return;
        }
        if crate::backend::adresse_espace(&address).is_err() {
            directory.address_result = Some(Err(t("gpui.access.addressInvalid").to_owned()));
            cx.notify();
            return;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_directory_action(json!({ "action": "address", "target": address }));
            // Fixture : un alias contenant « demande » répond par une
            // demande d'accès, un autre par une adhésion.
            let knocked = address.contains("demande");
            let room = format!("!{}:sion.test", address.trim_start_matches(['#', '!']).split(':').next().unwrap_or("salon"));
            if knocked {
                self.remember_knock(&room);
            }
            if let Some(directory) = &mut self.directory {
                directory.address_result = Some(Ok(json!({
                    "room": room,
                    "name": address,
                    "knocked": knocked,
                    "space": address.contains("espace"),
                })));
            }
            cx.notify();
            return;
        }
        let id = self.next_request();
        if let Some(directory) = &mut self.directory {
            directory.address_request = Some(id);
            directory.address_result = None;
        }
        self.backend.dispatch(Action::Mutate {
            id,
            kind: Mutation::JoinAny,
            room: String::new(),
            target: address,
            fields: json!({}),
        });
        cx.notify();
    }

    /// Réponses destinées à l'annuaire ; `true` si l'événement lui revenait.
    pub(super) fn directory_event(&mut self, event: &Event, cx: &mut Context<Self>) -> bool {
        let (id, result) = match event {
            Event::Completed { id, data } => (*id, Ok(data.clone())),
            Event::Failed {
                id: Some(id),
                message,
            } => (*id, Err(message.clone())),
            _ => return false,
        };
        let Some(directory) = &mut self.directory else {
            return false;
        };
        if directory.request == Some(id) {
            directory.request = None;
            match result {
                Ok(data) => directory.entries = Some(data.as_array().cloned().unwrap_or_default()),
                Err(message) => {
                    directory.entries = None;
                    directory.error = Some(message);
                }
            }
            cx.notify();
            return true;
        }
        if directory.address_request == Some(id) {
            directory.address_request = None;
            if let Ok(data) = &result {
                if data["knocked"] == true {
                    if let Some(room) = data["room"].as_str() {
                        let room = room.to_owned();
                        self.remember_knock(&room);
                    }
                }
                self.enter_joined_space(data, cx);
            }
            if let Some(directory) = &mut self.directory {
                directory.address_result = Some(result);
            }
            cx.notify();
            return true;
        }
        let Some(room) = directory.actions.remove(&id) else {
            return false;
        };
        let state = match &result {
            Ok(data) if data["knocked"] == true => JoinState::Knocked,
            Ok(_) => JoinState::Joined,
            Err(message) => JoinState::Failed(message.clone()),
        };
        directory.states.insert(room.clone(), state.clone());
        if state == JoinState::Knocked {
            self.remember_knock(&room);
        }
        if let Ok(data) = &result {
            self.enter_joined_space(data, cx);
        }
        cx.notify();
        true
    }

    /// Un Espace vient d'être rejoint par le lien ou l'annuaire (pas une
    /// demande, pas une adhésion déjà faite) : ses salons communs suivent.
    fn enter_joined_space(&mut self, data: &Value, cx: &mut Context<Self>) {
        if data["space"] == true && data["knocked"] != true && data["already"] != true {
            if let Some(space) = data["room"].as_str() {
                self.start_space_entry(space.to_owned(), cx);
            }
        }
    }

    /// Note une demande d'accès envoyée : l'invitation qui y répondra sera
    /// acceptée d'office.
    pub(super) fn remember_knock(&mut self, room: &str) {
        if room.is_empty() || self.preferences.knocked.iter().any(|r| r == room) {
            return;
        }
        self.preferences.knocked.push(room.to_owned());
        // Une demande jamais traitée ne doit pas grossir sans fin.
        let surplus = self.preferences.knocked.len().saturating_sub(64);
        self.preferences.knocked.drain(..surplus);
        self.persist();
    }

    /// Invitations qui répondent à une demande d'accès : acceptées d'office
    /// (les salons le sont déjà par le moteur, pas les Espaces).
    pub(super) fn accept_knock_invites(&mut self) {
        if self.preferences.knocked.is_empty() {
            return;
        }
        let mut accepted = Vec::new();
        let mut invites = Vec::new();
        for room in &self.rooms {
            if !self.preferences.knocked.contains(&room.id) {
                continue;
            }
            if room.membership == "invite" && room.is_space {
                accepted.push(room.id.clone());
                invites.push(room.id.clone());
            } else if room.membership == "join" {
                accepted.push(room.id.clone());
            }
        }
        for room in invites {
            let id = self.next_request();
            // Espace admis : ses salons communs suivent l'adhésion.
            self.space_entry_after.insert(id, room.clone());
            self.backend.dispatch(Action::Mutate {
                id,
                kind: Mutation::Join,
                room: String::new(),
                target: room,
                fields: Value::Null,
            });
        }
        if !accepted.is_empty() {
            self.preferences.knocked.retain(|room| !accepted.contains(room));
            self.persist();
        }
    }

    #[cfg(debug_assertions)]
    fn preview_directory_action(&self, payload: Value) {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.backend.directory.join("preview-directory-actions.jsonl"))
        {
            let _ = writeln!(file, "{payload}");
        }
    }

    fn directory_pill(
        &self,
        id: String,
        label: impl Into<SharedString>,
        primary: bool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let filled = primary && enabled;
        let fill = if filled { p.accent } else { p.high };
        // Survol : la teinte s'assombrit, jamais le gris de `control` qui
        // effacerait le libellé clair d'un bouton plein.
        let hover = if !enabled {
            fill
        } else if filled {
            self.hover_fill(p.accent)
        } else {
            p.highest
        };
        self.bare_control(SharedString::from(id.clone()), UiAction::Noop, cx)
            .relative()
            .flex_shrink_0()
            .px(px(12.))
            .py(px(6.))
            .rounded(px(10.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(fill)
            .hover(move |style| style.bg(hover))
            .text_color(if filled { p.on_accent } else { p.text })
            .when(!filled, |d| d.border_1().border_color(p.outline_variant))
            .when(!enabled, |d| d.opacity(0.6).cursor_default())
            .child(label.into())
            .child(self.record_bounds(&id))
    }

    /// Bouton d'une ligne de l'annuaire : contour fin et libellé accent,
    /// pour qu'une liste de dix entrées ne fasse pas dix aplats bleus.
    /// Inactif (Rejoint, Demande envoyée, Envoi…) : libellé atténué, sans
    /// contour.
    pub(super) fn directory_row_button(
        &self,
        id: String,
        label: impl Into<SharedString>,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.bare_control(SharedString::from(id.clone()), UiAction::Noop, cx)
            .relative()
            .flex_shrink_0()
            .h(px(32.))
            .px(px(14.))
            .rounded(px(10.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .when(enabled, |d| {
                d.border_1()
                    .border_color(p.outline_variant)
                    .text_color(p.accent)
                    .hover(move |style| style.bg(p.high))
            })
            .when(!enabled, |d| d.text_color(p.muted).cursor_default())
            .child(label.into())
            .child(self.record_bounds(&id))
    }

    /// Champ « lien ou identifiant » et son verdict (rejoint, demande
    /// envoyée, erreur).
    pub(super) fn render_directory_address(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.directory_ensure(window, cx);
        let p = self.palette;
        let Some(directory) = &self.directory else {
            return div().into_any_element();
        };
        let address = directory.address.clone();
        let busy = directory.address_request.is_some();
        let result = directory.address_result.clone();
        let mut column = div().flex().flex_col().gap(px(8.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&address))
                        .child(self.record_bounds("directory-address")),
                )
                .child(
                    self.directory_pill(
                        "directory-address-join".into(),
                        if busy {
                            t("gpui.access.joining")
                        } else {
                            t("gpui.access.join")
                        },
                        true,
                        !busy,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.directory_join_address(cx))),
                ),
        );
        match result {
            Some(Ok(data)) => {
                let name = data["name"]
                    .as_str()
                    .filter(|n| !n.is_empty())
                    .or_else(|| data["room"].as_str())
                    .unwrap_or_default()
                    .to_owned();
                let text = if data["knocked"] == true {
                    t_args("gpui.access.addressKnocked", &[("name", name)])
                } else if data["already"] == true {
                    t_args("gpui.access.addressAlready", &[("name", name)])
                } else {
                    t_args("gpui.access.addressJoined", &[("name", name)])
                };
                column = column.child(
                    div()
                        .relative()
                        .text_size(px(12.))
                        .text_color(p.green)
                        .child(text)
                        .child(self.record_bounds("directory-address-result")),
                );
            }
            Some(Err(message)) => {
                column = column.child(
                    div()
                        .relative()
                        .text_size(px(12.))
                        .text_color(p.error)
                        .child(message)
                        .child(self.record_bounds("directory-address-error")),
                );
            }
            None => {}
        }
        column.into_any_element()
    }

    /// Recherche (le serveur parcouru se choisit au bout du champ) et liste
    /// de l'annuaire, Espaces d'abord.
    pub(super) fn render_directory_browser(
        &mut self,
        host: DirectoryHost,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.directory_ensure(window, cx);
        let p = self.palette;
        let Some(directory) = &self.directory else {
            return div().into_any_element();
        };
        let server = directory.server.clone();
        let search = directory.search.clone();
        let reason = directory.reason.clone();
        let server_open = directory.server_open;
        let loading = directory.request.is_some();
        let browsed = directory.browsed.clone();
        let entries = directory.entries.clone();
        let listed = entries.is_some();
        let error = directory.error.clone();
        let states = directory.states.clone();
        let knocking = directory.knocking.clone();
        let own = server_of(self.user_id()).to_owned();
        let shown = if browsed.is_empty() { own.clone() } else { browsed.clone() };
        // Survol d'une ligne : un cran au-dessus du fond qui l'accueille
        // (carte de l'assistant, ou fenêtre Découvrir déjà en `card`).
        let row_hover = if host == DirectoryHost::Onboarding { p.card } else { p.high };

        // Serveur parcouru, au bout du champ de recherche : un clic déplie
        // la saisie d'un autre serveur Matrix.
        let chip = div()
            .id("directory-server-toggle")
            .relative()
            .flex()
            .items_center()
            .gap(px(2.))
            .h(px(24.))
            .pl(px(8.))
            .pr(px(4.))
            .rounded(px(7.))
            .bg(p.highest)
            .text_size(px(12.))
            .text_color(if server_open { p.text } else { p.muted })
            .cursor_pointer()
            .hover(move |style| style.text_color(p.text))
            .child(if shown.is_empty() { t("gpui.access.serverPlaceholder").to_owned() } else { shown })
            .child(Icon::new(IconName::ChevronDown).size(px(14.)))
            .child(self.record_bounds("directory-server-toggle"))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, window, cx| {
                let Some(directory) = &mut this.directory else {
                    return;
                };
                directory.server_open = !directory.server_open;
                if directory.server_open {
                    let server = directory.server.clone();
                    server.update(cx, |input, cx| input.focus(window, cx));
                }
                cx.notify();
            }));
        let mut body = div().flex().flex_col().gap(px(8.)).child(
            div()
                .relative()
                .child(
                    Input::new(&search)
                        .prefix(
                            div()
                                .text_color(p.muted)
                                .child(Icon::new(IconName::Search).size(px(15.))),
                        )
                        .suffix(chip),
                )
                .child(self.record_bounds("directory-search")),
        );
        if server_open {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_w_0()
                                    .child(Input::new(&server))
                                    .child(self.record_bounds("directory-server")),
                            )
                            .child(
                                self.directory_pill(
                                    "directory-browse".into(),
                                    t("gpui.access.browse"),
                                    false,
                                    !loading,
                                    cx,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.directory_browse(cx))),
                            ),
                    )
                    .child(self.caption(t_args(
                        "gpui.access.directoryHelp",
                        &[("server", if own.is_empty() { "—".into() } else { own.clone() })],
                    ))),
            );
        }
        if loading {
            body = body.child(self.caption(t("gpui.access.loading")));
        }
        if let Some(error) = error {
            body = body.child(
                div()
                    .relative()
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(if browsed.is_empty() {
                        error
                    } else {
                        t_args("gpui.access.remoteFailed", &[("server", browsed.clone()), ("error", error)])
                    })
                    .child(self.record_bounds("directory-error")),
            );
        }
        let entries = entries.unwrap_or_default();
        if !loading && listed && entries.is_empty() {
            body = body.child(
                self.caption(t("gpui.access.empty"))
                    .relative()
                    .child(self.record_bounds("directory-empty")),
            );
        }
        // Lignes à plat : pastille, nom et membres, description sur une
        // ligne. Le bouton dit déjà si l'accès est libre ou sur demande.
        let mut list = div().flex().flex_col().mx(px(-8.));
        let mut ordered: Vec<(usize, &Value)> = entries.iter().enumerate().collect();
        ordered.sort_by_key(|(index, entry)| (entry["room_type"] != "m.space", *index));
        for (index, entry) in ordered {
            let room = entry["room_id"].as_str().unwrap_or_default().to_owned();
            if room.is_empty() {
                continue;
            }
            let space = entry["room_type"] == "m.space";
            let rule = entry["join_rule"].as_str().unwrap_or("public");
            let name = entry["name"]
                .as_str()
                .filter(|n| !n.trim().is_empty())
                .or_else(|| entry["canonical_alias"].as_str())
                .unwrap_or(&room)
                .to_owned();
            let topic = entry["topic"]
                .as_str()
                .filter(|t| !t.trim().is_empty())
                .map(str::to_owned)
                .or_else(|| entry["canonical_alias"].as_str().map(str::to_owned))
                .unwrap_or_default();
            let members = entry["num_joined_members"].as_u64().unwrap_or_default();
            let mut meta = vec![
                if space { t("gpui.access.spaceChip") } else { t("gpui.access.roomChip") }.to_owned(),
                t_args("gpui.access.members", &[("count", members.to_string())]),
            ];
            // Seules les règles que le bouton ne dit pas.
            match rule {
                "restricted" => meta.push(t("gpui.access.ruleRestricted").to_owned()),
                "invite" => meta.push(t("gpui.access.ruleInvite").to_owned()),
                _ => {}
            }
            let state = states.get(&room);
            let knocked = self.preferences.knocked.contains(&room);
            let action = entry_action(entry, state, knocked);
            let tint = initial_color(&room);
            let tile = div()
                .size(px(38.))
                .flex_shrink_0()
                .rounded(px(11.))
                .flex()
                .items_center()
                .justify_center()
                .bg(Hsla { a: 0.22, ..tint })
                .text_color(Hsla { l: 0.78, ..tint })
                .font_family("Sion Heading")
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(room_initial(&name));
            let mut text = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(6.))
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .text_ellipsis()
                                .child(name),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .child(meta.join(" · ")),
                        ),
                );
            if !topic.is_empty() {
                text = text.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .line_clamp(1)
                        .child(topic),
                );
            }
            if let Some(JoinState::Failed(message)) = state {
                text = text.child(
                    div()
                        .relative()
                        .text_size(px(11.))
                        .text_color(p.error)
                        .child(message.clone())
                        .child(self.record_bounds(&format!("directory-error-{index}"))),
                );
            }
            let busy = state == Some(&JoinState::Busy);
            let key = format!("directory-action-{index}");
            let button = match action {
                EntryAction::Open if host == DirectoryHost::Discover => {
                    let open = room.clone();
                    self.directory_row_button(key, t("gpui.access.open"), true, cx)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(UiAction::Close, window, cx);
                            if space {
                                this.act(UiAction::Space(Some(open.clone())), window, cx);
                            } else {
                                this.act(UiAction::Room(open.clone()), window, cx);
                            }
                        }))
                }
                EntryAction::Open => self.directory_row_button(key, t("gpui.access.joined"), false, cx),
                EntryAction::Pending => {
                    self.directory_row_button(key, t("gpui.access.pending"), false, cx)
                }
                EntryAction::Knock => {
                    let target = room.clone();
                    let button = self.directory_row_button(
                        key,
                        if busy { t("gpui.access.sending") } else { t("gpui.access.knock") },
                        !busy,
                        cx,
                    );
                    if busy {
                        button
                    } else {
                        button.on_click(cx.listener(move |this, _, window, cx| {
                            this.directory_start_knock(target.clone(), window, cx);
                        }))
                    }
                }
                EntryAction::Join => {
                    let target = entry_target(entry, &browsed);
                    let joined = room.clone();
                    let button = self.directory_row_button(
                        key,
                        if busy { t("gpui.access.joining") } else { t("gpui.access.join") },
                        !busy,
                        cx,
                    );
                    if busy {
                        button
                    } else {
                        button.on_click(cx.listener(move |this, _, _, cx| {
                            this.directory_join(joined.clone(), target.clone(), cx);
                        }))
                    }
                }
            };
            let mut row = div()
                .id(SharedString::from(format!("directory-row-{index}")))
                .relative()
                .flex()
                .flex_col()
                .gap(px(8.))
                .px(px(8.))
                .py(px(9.))
                .rounded(px(12.))
                .hover(move |style| style.bg(row_hover))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(tile)
                        .child(text)
                        .child(button),
                )
                .child(self.record_bounds(&format!("directory-entry-{index}")));
            if knocking.as_deref() == Some(room.as_str()) {
                let send = room.clone();
                row = row.child(
                    div()
                        .pl(px(50.))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(self.caption(t("gpui.access.reasonHelp")))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    div()
                                        .relative()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&reason))
                                        .child(self.record_bounds("directory-reason")),
                                )
                                .child(
                                    self.directory_pill(
                                        "directory-knock-send".into(),
                                        t("gpui.access.sendRequest"),
                                        true,
                                        true,
                                        cx,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.directory_send_knock(send.clone(), cx);
                                    })),
                                )
                                .child(
                                    self.directory_pill(
                                        "directory-knock-cancel".into(),
                                        t("auth.cancel"),
                                        false,
                                        true,
                                        cx,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(directory) = &mut this.directory {
                                            directory.knocking = None;
                                        }
                                        cx.notify();
                                    })),
                                ),
                        ),
                );
            }
            list = list.child(row);
        }
        body.child(list).into_any_element()
    }

    /// Découvrir : le champ « lien ou identifiant » puis l'annuaire, chacun
    /// sous un intitulé discret.
    pub(super) fn render_directory_block(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let label = |text: &str| {
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child(text.to_owned())
        };
        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(t("gpui.access.addressTitle")))
                    .child(self.render_directory_address(window, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(label(t("gpui.access.directoryTitle")))
                    .child(self.render_directory_browser(DirectoryHost::Discover, window, cx)),
            )
            .into_any_element()
    }
}

/// Annuaire d'aperçu : le serveur du compte (`sion.test`) liste deux
/// Espaces et deux salons couvrant chaque règle d'accès ; matrix.org un
/// salon public ; tout autre serveur échoue comme un serveur non fédéré.
#[cfg(debug_assertions)]
fn preview_directory(server: &str, search: &str) -> Result<Vec<Value>, String> {
    let entries = match server {
        "" => vec![
            json!({"room_id": "!salon-public:sion.test", "name": "Annonces", "topic": "Les nouvelles de la communauté", "join_rule": "public", "num_joined_members": 12, "world_readable": false, "guest_can_join": false}),
            json!({"room_id": "!espace-accueil:sion.test", "name": "Accueil", "topic": "L'Espace ouvert à tous", "room_type": "m.space", "join_rule": "public", "canonical_alias": "#accueil:sion.test", "num_joined_members": 42, "world_readable": false, "guest_can_join": false}),
            json!({"room_id": "!espace-demande:sion.test", "name": "Les Noobs", "topic": "Sur demande : présente-toi !", "room_type": "m.space", "join_rule": "knock", "num_joined_members": 9, "world_readable": false, "guest_can_join": false}),
            json!({"room_id": "!salon-reserve:sion.test", "name": "Général", "join_rule": "restricted", "num_joined_members": 9, "world_readable": false, "guest_can_join": false}),
            json!({"room_id": "!salon-mixte:sion.test", "name": "Jeux", "join_rule": "knock_restricted", "num_joined_members": 6, "world_readable": false, "guest_can_join": false}),
        ],
        "matrix.org" => vec![
            json!({"room_id": "!hq:matrix.org", "name": "Matrix HQ", "topic": "Le salon historique de Matrix", "join_rule": "public", "canonical_alias": "#matrix:matrix.org", "num_joined_members": 12000, "world_readable": true, "guest_can_join": false}),
        ],
        other => return Err(format!("{other} : M_UNKNOWN")),
    };
    let search = search.to_lowercase();
    Ok(entries
        .into_iter()
        .filter(|entry| {
            search.is_empty()
                || entry["name"].as_str().unwrap_or_default().to_lowercase().contains(&search)
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::{entry_action, entry_target, server_of, EntryAction, JoinState};
    use serde_json::json;

    #[test]
    fn une_entree_propose_le_bon_geste() {
        let public = json!({"room_id": "!a:s", "join_rule": "public"});
        let knock = json!({"room_id": "!b:s", "join_rule": "knock"});
        let mixte = json!({"room_id": "!c:s", "join_rule": "knock_restricted"});
        assert_eq!(entry_action(&public, None, false), EntryAction::Join);
        assert_eq!(entry_action(&knock, None, false), EntryAction::Knock);
        // Mixte : l'adhésion directe est tentée, le backend retombe sur une
        // demande si l'on n'est pas membre de l'Espace.
        assert_eq!(entry_action(&mixte, None, false), EntryAction::Join);
        assert_eq!(entry_action(&knock, None, true), EntryAction::Pending);
        assert_eq!(entry_action(&knock, Some(&JoinState::Knocked), false), EntryAction::Pending);
        assert_eq!(entry_action(&public, Some(&JoinState::Joined), false), EntryAction::Open);
        let deja = json!({"room_id": "!a:s", "join_rule": "knock", "membership": "join"});
        assert_eq!(entry_action(&deja, None, true), EntryAction::Open);
        let invite = json!({"room_id": "!a:s", "join_rule": "knock", "membership": "invite"});
        assert_eq!(entry_action(&invite, None, true), EntryAction::Join);
    }

    #[test]
    fn un_salon_distant_sans_alias_garde_son_serveur() {
        let local = json!({"room_id": "!a:sion.test"});
        assert_eq!(entry_target(&local, ""), "!a:sion.test");
        assert_eq!(entry_target(&local, "matrix.org"), "https://matrix.to/#/!a:sion.test?via=matrix.org");
        let alias = json!({"room_id": "!a:matrix.org", "canonical_alias": "#matrix:matrix.org"});
        assert_eq!(entry_target(&alias, "matrix.org"), "#matrix:matrix.org");
        // La cible distante reste décodable par le même décodeur que le
        // champ « Rejoindre ».
        let decodee = crate::backend::adresse_espace(&entry_target(&local, "matrix.org")).unwrap();
        assert_eq!(decodee.adresse, "!a:sion.test");
        assert_eq!(decodee.via, vec!["matrix.org".to_owned()]);
    }

    #[test]
    fn le_serveur_vient_de_l_identifiant() {
        assert_eq!(server_of("@lea:sionchat.fr"), "sionchat.fr");
        assert_eq!(server_of(""), "");
    }
}
