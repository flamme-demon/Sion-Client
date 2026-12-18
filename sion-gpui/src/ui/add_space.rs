//! Modale « Ajouter un Espace » — port de `GestionEspaces.tsx` (vue `ajouter`).
//!
//! Tauri n'ouvre pas le formulaire générique de création : le bouton « + » du
//! rail ouvre une modale de 520 px à deux onglets, « Rejoindre » (par défaut)
//! et « Créer un Espace ». Les champs des deux onglets restent vivants pendant
//! la bascule ; le logo est recadré dans le même éditeur que les avatars, mais
//! le JPEG reste en brouillon jusqu'à la création.
//!
//! Le noyau ne connaît pas cet écran : rejoindre et créer passent par
//! `Mutation::AddSpaceJoin` / `Mutation::CreateSpace`, les migrations par
//! `Query::AddSpaceOptions`. En aperçu, tout est intercepté avant le réseau et
//! journalisé dans `preview-add-space-actions.jsonl` pour le harnais.

use super::*;
use gpui_component::Disableable;

/// Onglets de la modale, dans l'ordre du client Tauri.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AddSpaceTab {
    Join,
    Create,
}

impl AddSpaceTab {
    #[cfg(debug_assertions)]
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Join => "join",
            Self::Create => "create",
        }
    }
}

/// État de l'adresse pendant la saisie, sans réseau ni journal d'action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AdresseSaisie {
    Vide,
    /// Préfixe d'un format accepté : l'aide reste stable, pas d'erreur rouge
    /// à chaque lettre tant que la saisie peut encore devenir valide.
    Partielle,
    Invalide,
    Valide(crate::backend::AdresseEspace),
}

impl AdresseSaisie {
    pub(super) fn est_valide(&self) -> bool {
        matches!(self, Self::Valide(_))
    }

    pub(super) fn erreur(&self) -> Option<&'static str> {
        matches!(self, Self::Invalide).then_some("spaces.invalidAddress")
    }

    #[cfg(debug_assertions)]
    pub(super) fn id(&self) -> &'static str {
        match self {
            Self::Vide => "empty",
            Self::Partielle => "partial",
            Self::Invalide => "invalid",
            Self::Valide(_) => "valid",
        }
    }
}

/// Classe la saisie avec le **même** décodeur que le backend : aucune regexp
/// recopiée, aucun GET sur le lien. Un nom nu est invalide ; seuls les
/// préfixes des formats acceptés restent partiels.
pub(super) fn adresse_saisie(entree: &str) -> AdresseSaisie {
    let texte = entree.trim();
    if texte.is_empty() {
        return AdresseSaisie::Vide;
    }
    match crate::backend::adresse_espace(texte) {
        Ok(adresse) => AdresseSaisie::Valide(adresse),
        Err(_) if adresse_partielle(texte) => AdresseSaisie::Partielle,
        Err(_) => AdresseSaisie::Invalide,
    }
}

fn adresse_partielle(texte: &str) -> bool {
    if "https://matrix.to/".starts_with(texte) || "matrix:".starts_with(texte) {
        return true;
    }
    if let Some(reste) = texte.strip_prefix("https://matrix.to/") {
        // Lien encore sans fragment, ou fragment vide : on attend la cible.
        return !reste.contains('#') || reste.ends_with('#') || reste.ends_with("#/");
    }
    if let Some(reste) = texte.strip_prefix("matrix:") {
        let genre = reste.split('/').next().unwrap_or_default();
        // Seulement « matrix: », « matrix:r » ou « matrix:r/ » : dès qu'une
        // cible est présente, le décodeur du backend juge le format.
        return matches!(genre, "r" | "roomid") && reste.len() <= genre.len() + 1;
    }
    if texte == "!" {
        return true;
    }
    if let Some(alias) = texte.strip_prefix('#') {
        if alias.is_empty() {
            return true;
        }
        // Un `:` final n'est partiel que si le nom local est seul et sain :
        // `#a/b:` ou `#equipe avec espace:` sont déjà malformés.
        if alias
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '/' | '?'))
        {
            return false;
        }
        return match alias.split_once(':') {
            None => true,
            Some((nom, serveur)) => !nom.is_empty() && serveur.is_empty(),
        };
    }
    false
}

/// Logo recadré, conservé en brouillon tant que l'Espace n'est pas créé.
pub(super) struct AddSpaceLogo {
    pub name: String,
    /// JPEG 256 px produit par `crop_confirm`, envoyé tel quel au backend.
    pub bytes: Vec<u8>,
    /// Texture de l'aperçu (carré déjà recadré).
    pub preview: Arc<RenderImage>,
}

/// État complet de la modale. Les entités d'entrée survivent aux bascules
/// d'onglet : changer d'onglet ne perd jamais une saisie.
pub(super) struct AddSpaceDialog {
    pub tab: AddSpaceTab,
    pub address: Entity<InputState>,
    pub name: Entity<InputState>,
    pub description: Entity<TextareaState>,
    pub public: bool,
    pub logo: Option<AddSpaceLogo>,
    /// Migrations proposées uniquement à la première création d'Espace.
    pub migrate_rooms: bool,
    pub selection: HashSet<String>,
    pub migrate_library: bool,
    /// Soundboard/memeboard existante rendue par `Query::AddSpaceOptions`.
    pub library: Option<String>,
    pub options_request: Option<u64>,
    pub request: Option<u64>,
    pub error: Option<String>,
    /// Espace déjà créé lors d'un échec partiel : renvoyé en `created_space`
    /// pour qu'un nouvel essai ne crée pas un second Espace.
    pub created: Option<String>,
    pub subscriptions: Vec<Subscription>,
    /// Injections du harnais (aperçu uniquement).
    #[cfg(debug_assertions)]
    pub next_error: Option<String>,
    #[cfg(debug_assertions)]
    pub next_partial: bool,
}

impl AddSpaceDialog {
    fn new(window: &mut Window, cx: &mut Context<SionApp>) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("https://matrix.to/#/…"));
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(t("spaces.name")));
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t("spaces.description"))
                .auto_grow(3, 7)
        });
        Self {
            tab: AddSpaceTab::Join,
            address,
            name,
            description,
            public: false,
            logo: None,
            migrate_rooms: false,
            selection: HashSet::new(),
            migrate_library: false,
            library: None,
            options_request: None,
            request: None,
            error: None,
            created: None,
            subscriptions: Vec::new(),
            #[cfg(debug_assertions)]
            next_error: None,
            #[cfg(debug_assertions)]
            next_partial: false,
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn status(&self, cx: &App) -> Value {
        let mut selection: Vec<_> = self.selection.iter().cloned().collect();
        selection.sort();
        let saisie = adresse_saisie(&self.address.read(cx).value());
        json!({
            "tab": self.tab.id(),
            "address": self.address.read(cx).value().to_string(),
            "address_state": saisie.id(),
            "join_ready": saisie.est_valide(),
            "format_error": saisie.erreur().map(|cle| t(cle).to_owned()),
            "name": self.name.read(cx).value().to_string(),
            "description": self.description.read(cx).value().to_string(),
            "public": self.public,
            "logo": self.logo.as_ref().map(|logo| json!({
                "name": logo.name.clone(),
                "bytes": logo.bytes.len(),
            })),
            "migrate_rooms": self.migrate_rooms,
            "selection": selection,
            "migrate_library": self.migrate_library,
            "library": self.library,
            "options_request": self.options_request,
            "request": self.request,
            "error": self.error,
            "created": self.created,
        })
    }
}

/// Candidats de « Rattacher des salons existants », dans l'ordre du rail.
/// Exclusions du client Tauri : espaces, MP, soundboard/memeboard et salon
/// d'administration (`GestionEspaces.tsx:88`).
pub(super) fn migration_candidates<'a>(rooms: &'a [Salon], admin: Option<&str>) -> Vec<&'a Salon> {
    rooms
        .iter()
        .filter(|room| {
            !super::salon_masque(room) && !room.is_space && !room.is_dm && !room.is_soundboard
        })
        .filter(|room| admin != Some(room.id.as_str()))
        .collect()
}

/// Champs de création : seules les migrations cochées et disponibles partent.
/// `created_space` est joint dès qu'un premier essai a créé l'Espace.
pub(super) fn create_fields(
    name: &str,
    topic: &str,
    public: bool,
    logo: Option<&[u8]>,
    migration_rooms: Option<&[String]>,
    migration_library: Option<&str>,
    created_space: Option<&str>,
) -> Value {
    let mut fields = serde_json::Map::new();
    fields.insert("name".into(), json!(name.trim()));
    fields.insert("topic".into(), json!(topic));
    fields.insert("public".into(), json!(public));
    if let Some(jpeg) = logo {
        // Contrat backend : tableau d'octets du JPEG recadré (256 px, petit).
        fields.insert("logo_jpeg".into(), json!(jpeg));
    }
    if let Some(rooms) = migration_rooms {
        fields.insert("migration_rooms".into(), json!(rooms));
    }
    if let Some(library) = migration_library {
        fields.insert("migration_library".into(), json!(library));
    }
    if let Some(space) = created_space {
        fields.insert("created_space".into(), json!(space));
    }
    Value::Object(fields)
}

impl SionApp {
    /// Ouvre la modale neuve : onglet « Rejoindre », champs vides, focus sur
    /// l'adresse. Une réouverture ne reprend jamais l'état de la fois d'avant
    /// (contrairement à « Gérer l'Espace »).
    pub(super) fn open_add_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_add_space(window, cx);
        let premier = !self.rooms.iter().any(|room| room.is_space);
        let mut dialog = AddSpaceDialog::new(window, cx);
        dialog.migrate_rooms = premier;
        dialog.migrate_library = premier;
        let address = dialog.address.clone();
        let name = dialog.name.clone();
        let description = dialog.description.clone();
        dialog.subscriptions.push(cx.subscribe_in(
            &address,
            window,
            |this, _, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Change => {
                        // Une erreur réseau/m.space ne survit pas à une vraie
                        // modification de l'adresse ; une frappe partielle ne
                        // la remplace jamais par une erreur de format.
                        // La sonde de format est volatile : sans ce retrait,
                        // `record_bounds` garderait la clé après correction.
                        this.forget_preview_bounds("add-space-format-error");
                        let cleared = this.add_space.as_mut().is_some_and(|dialog| {
                            if dialog.tab == AddSpaceTab::Join {
                                dialog.error = None;
                                true
                            } else {
                                false
                            }
                        });
                        if cleared {
                            // La sonde d'erreur n'est plus peinte : sans ce
                            // retrait, `record_bounds` garde sa dernière
                            // borne et le harnais croit l'erreur encore
                            // affichée après une vraie modification.
                            this.forget_preview_bounds("add-space-error");
                        }
                    }
                    InputEvent::PressEnter { secondary: false, .. }
                        if this
                            .add_space
                            .as_ref()
                            .is_some_and(|dialog| dialog.tab == AddSpaceTab::Join) =>
                    {
                        this.submit_add_space(window, cx);
                    }
                    _ => {}
                }
                cx.notify();
            },
        ));
        dialog.subscriptions.push(cx.subscribe_in(
            &name,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { secondary: false, .. })
                    && this
                        .add_space
                        .as_ref()
                        .is_some_and(|dialog| dialog.tab == AddSpaceTab::Create)
                {
                    this.submit_add_space(window, cx);
                }
                cx.notify();
            },
        ));
        dialog
            .subscriptions
            .push(cx.subscribe(&description, |_, _, _: &InputEvent, cx| cx.notify()));
        self.add_space = Some(dialog);
        address.update(cx, |input, cx| input.focus(window, cx));
        if premier {
            self.add_space_options();
        }
        cx.notify();
    }

    /// Ferme la modale et libère la texture d'aperçu du logo.
    pub(super) fn close_add_space(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(dialog) = self.add_space.take() {
            if let Some(logo) = dialog.logo {
                let _ = window.drop_image(logo.preview);
            }
        }
        // Les sondes de la modale ne doivent pas survivre à sa fermeture :
        // `record_bounds` ne les oublie jamais seul, et une clé fantôme fait
        // croire au harnais que la carte est encore ouverte. Le bouton du
        // rail s'appelle exactement `add-space` (sans suffixe) : il reste.
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.module_bounds
                .borrow_mut()
                .retain(|key, _| !key.starts_with("add-space-"));
        }
        // Sans cela, le champ d'adresse détruit garde le focus et Échap
        // n'atteint plus la surface ouverte ensuite (parcours de l'Espace).
        self.focus.focus(window, cx);
    }

    /// Demande la bibliothèque migrable. La réponse ne bloque jamais la
    /// création : sans elle, la case « Récupérer la soundboard… » est absente.
    fn add_space_options(&mut self) {
        if self.add_space.is_none() {
            return;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            if let Some(dialog) = &mut self.add_space {
                dialog.library = Some("!preview-soundboard:sion.test".into());
            }
            self.append_add_space_action(json!({ "action": "options" }));
            return;
        }
        let id = self.next_request();
        let Some(dialog) = &mut self.add_space else {
            return;
        };
        dialog.options_request = Some(id);
        dialog.error = None;
        self.backend.dispatch(Action::Query {
            id,
            kind: Query::AddSpaceOptions,
            room: String::new(),
            term: String::new(),
        });
    }

    /// Vrai pendant une mutation : Échap, le voile et les onglets ne doivent
    /// pas abandonner une réponse en vol (Tauri désactive tout le fieldset).
    pub(super) fn add_space_busy(&self) -> bool {
        self.add_space
            .as_ref()
            .is_some_and(|dialog| dialog.request.is_some())
    }

    pub(super) fn add_space_tab(
        &mut self,
        create: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.add_space_busy() {
            return;
        }
        let Some(dialog) = &mut self.add_space else {
            return;
        };
        let tab = if create {
            AddSpaceTab::Create
        } else {
            AddSpaceTab::Join
        };
        if dialog.tab == tab {
            return;
        }
        dialog.tab = tab;
        // Une réponse réseau de l'onglet quitté ne reste pas peinte sous
        // l'autre formulaire ; les champs, eux, sont conservés.
        dialog.error = None;
        // Le clavier suit l'onglet : la première saisie visible reçoit le
        // focus, sans vider l'autre onglet.
        let input = match tab {
            AddSpaceTab::Join => dialog.address.clone(),
            AddSpaceTab::Create => dialog.name.clone(),
        };
        input.update(cx, |input, cx| input.focus(window, cx));
        // Les sondes d'aide et d'erreur de format appartiennent à l'onglet
        // Rejoindre : les retirer évite des clés fantômes quand l'autre
        // formulaire est peint.
        self.forget_preview_bounds("add-space-help");
        self.forget_preview_bounds("add-space-format-error");
        cx.notify();
    }

    pub(super) fn add_space_flag(&mut self, key: &str) {
        if self.add_space_busy() {
            return;
        }
        let Some(dialog) = &mut self.add_space else {
            return;
        };
        match key {
            "public" => dialog.public = !dialog.public,
            "migrate-rooms" => dialog.migrate_rooms = !dialog.migrate_rooms,
            "migrate-library" => dialog.migrate_library = !dialog.migrate_library,
            _ => {}
        }
    }

    pub(super) fn add_space_room(&mut self, room: String) {
        if self.add_space_busy() {
            return;
        }
        let Some(dialog) = &mut self.add_space else {
            return;
        };
        if !dialog.selection.remove(&room) {
            dialog.selection.insert(room);
        }
    }

    /// Ouvre le sélecteur d'image puis l'éditeur partagé. L'annulation de
    /// l'un comme de l'autre laisse le logo déjà choisi intact.
    pub(super) fn add_space_pick_logo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(not(debug_assertions))]
        let _ = (window, cx);
        if self.add_space_busy() {
            return;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.open_crop(
                crate::image_crop::Target::SpaceDraft("logo-preview.png".into()),
                crate::image_crop::fixture(1200, 800),
                window,
                cx,
            );
            return;
        }
        let events = self.backend.events.clone();
        self.backend.runtime.spawn(async move {
            if let Some(file) = rfd::AsyncFileDialog::new()
                .add_filter(t("gpui.ui.image_or_gif"), &["png", "jpg", "jpeg", "webp"])
                .pick_file()
                .await
            {
                let name = file.file_name();
                let bytes = file.read().await;
                let _ = events
                    .send(Event::AvatarPicked {
                        target: crate::image_crop::Target::SpaceDraft(name),
                        bytes,
                    })
                    .await;
            }
        });
    }

    /// Installe le JPEG validé par l'éditeur de recadrage.
    pub(super) fn add_space_set_logo(&mut self, name: String, jpeg: Vec<u8>, window: &mut Window) {
        // Même texture GPU que l'éditeur partagé ; le JPEG brut reste dans
        // `bytes` et part tel quel au backend.
        let preview = image::load_from_memory(&jpeg)
            .ok()
            .map(|image| super::image_cropper::texture(image.to_rgba8()));
        let Some(dialog) = &mut self.add_space else {
            return;
        };
        let Some(preview) = preview else {
            dialog.error = Some(t("gpui.unreadableImage").to_owned());
            return;
        };
        if let Some(old) = dialog.logo.replace(AddSpaceLogo {
            name,
            bytes: jpeg,
            preview,
        }) {
            let _ = window.drop_image(old.preview);
        }
        dialog.error = None;
    }

    /// Soumission unique : garde `request`, champs non vides et aucune double
    /// création. L'aperçu journalise le payload exact avant de répondre.
    pub(super) fn submit_add_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(not(debug_assertions))]
        let _ = window;
        let Some(dialog) = &self.add_space else {
            return;
        };
        if dialog.request.is_some() {
            return;
        }
        let tab = dialog.tab;
        let address = dialog.address.read(cx).value().trim().to_owned();
        let name = dialog.name.read(cx).value().to_string();
        let topic = dialog.description.read(cx).value().to_string();
        let public = dialog.public;
        let logo = dialog.logo.as_ref().map(|logo| logo.bytes.clone());
        let selection = dialog.selection.clone();
        let migrate_rooms = dialog.migrate_rooms && !selection.is_empty();
        let migrate_library = dialog
            .migrate_library
            .then(|| dialog.library.clone())
            .flatten();
        let created = dialog.created.clone();
        let premier = !self.rooms.iter().any(|room| room.is_space);

        if tab == AddSpaceTab::Join {
            // Garde commune souris + Entrée : une saisie vide, partielle ou
            // invalide n'envoie rien et n'écrit rien au journal d'aperçu.
            // L'erreur de format est déjà peinte sous le champ par le rendu.
            if !adresse_saisie(&address).est_valide() {
                return;
            }
        }
        if tab == AddSpaceTab::Create && name.trim().is_empty() {
            if let Some(dialog) = &mut self.add_space {
                dialog.error = Some(t("spaces.nameRequired").to_owned());
            }
            cx.notify();
            return;
        }
        if let Some(dialog) = &mut self.add_space {
            dialog.error = None;
        }
        if tab == AddSpaceTab::Join {
            let fields = json!({ "address": &address });
            #[cfg(debug_assertions)]
            if self.preview_mode {
                self.append_add_space_action(json!({
                    "action": "join",
                    "target": &address,
                    "fields": &fields,
                }));
                if let Some(message) = self
                    .add_space
                    .as_mut()
                    .and_then(|dialog| dialog.next_error.take())
                {
                    if let Some(dialog) = &mut self.add_space {
                        dialog.error = Some(message);
                    }
                    cx.notify();
                    return;
                }
                self.add_space_completed(
                    json!({ "space": "!preview-space-joined:sion.test" }),
                    window,
                    cx,
                );
                return;
            }
            let id = self.next_request();
            if let Some(dialog) = &mut self.add_space {
                dialog.request = Some(id);
            }
            self.backend.dispatch(Action::Mutate {
                id,
                kind: Mutation::AddSpaceJoin,
                room: String::new(),
                target: address,
                fields,
            });
            cx.notify();
            return;
        }

        let rooms: Vec<String> = if premier && migrate_rooms {
            migration_candidates(&self.rooms, self.admin_salon())
                .into_iter()
                .filter(|room| selection.contains(&room.id))
                .map(|room| room.id.clone())
                .collect()
        } else {
            Vec::new()
        };
        let fields = create_fields(
            &name,
            &topic,
            public,
            logo.as_deref(),
            (premier && migrate_rooms).then_some(rooms.as_slice()),
            if premier {
                migrate_library.as_deref()
            } else {
                None
            },
            created.as_deref(),
        );
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.append_add_space_action(json!({ "action": "create", "fields": fields }));
            if let Some(message) = self
                .add_space
                .as_mut()
                .and_then(|dialog| dialog.next_error.take())
            {
                if let Some(dialog) = &mut self.add_space {
                    dialog.error = Some(message);
                }
                cx.notify();
                return;
            }
            if self
                .add_space
                .as_mut()
                .is_some_and(|dialog| std::mem::take(&mut dialog.next_partial))
            {
                self.add_space_partial(
                    json!({
                        "space": "!preview-space-created:sion.test",
                        "partial_failures": ["@invite-echec:sion.test"],
                    }),
                    window,
                    cx,
                );
                return;
            }
            self.add_space_completed(
                json!({ "space": "!preview-space-created:sion.test" }),
                window,
                cx,
            );
            return;
        }
        let id = self.next_request();
        if let Some(dialog) = &mut self.add_space {
            dialog.request = Some(id);
        }
        self.backend.dispatch(Action::Mutate {
            id,
            kind: Mutation::CreateSpace,
            room: String::new(),
            target: String::new(),
            fields,
        });
        cx.notify();
    }

    /// Réponses de la modale : options et mutation. Revendique l'événement
    /// avant le formulaire générique pour ne pas fermer la carte au succès.
    pub(super) fn add_space_event(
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
        let Some(dialog) = &mut self.add_space else {
            return false;
        };
        if dialog.options_request == Some(id) {
            dialog.options_request = None;
            if let Some(library) = data
                .as_ref()
                .and_then(|data| data.get("migration_library"))
                .and_then(Value::as_str)
            {
                dialog.library = Some(library.to_owned());
            }
            cx.notify();
            return true;
        }
        if dialog.request != Some(id) {
            return false;
        }
        dialog.request = None;
        match (data, error) {
            (Some(data), _) => self.add_space_answer(data, window, cx),
            (None, Some(message)) => {
                if let Some(dialog) = &mut self.add_space {
                    dialog.error = Some(message);
                }
                cx.notify();
            }
            _ => {}
        }
        true
    }

    fn add_space_answer(&mut self, data: Value, window: &mut Window, cx: &mut Context<Self>) {
        let partial = data
            .get("partial_failures")
            .and_then(Value::as_array)
            .map(|failures| failures.len())
            .unwrap_or(0);
        if partial > 0 {
            self.add_space_partial(data, window, cx);
        } else {
            self.add_space_completed(data, window, cx);
        }
    }

    /// Échec partiel : l'Espace existe. On garde la carte ouverte avec son
    /// erreur, le logo et les champs, et `created_space` pour un nouvel essai.
    fn add_space_partial(&mut self, data: Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(space) = data.get("space").and_then(Value::as_str).map(str::to_owned) else {
            if let Some(dialog) = &mut self.add_space {
                dialog.error = Some(t("gpui.ui.changes_saved").to_owned());
            }
            cx.notify();
            return;
        };
        let count = data
            .get("partial_failures")
            .and_then(Value::as_array)
            .map(|failures| failures.len())
            .unwrap_or(0);
        self.choose_space(&space, window, cx);
        if let Some(dialog) = &mut self.add_space {
            dialog.created = Some(space);
            dialog.error = Some(t_args(
                "gpui.ui.space_partial",
                &[("count", count.to_string())],
            ));
        }
        cx.notify();
    }

    fn add_space_completed(&mut self, data: Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(space) = data.get("space").and_then(Value::as_str).map(str::to_owned) else {
            if let Some(dialog) = &mut self.add_space {
                dialog.error = Some(t("gpui.ui.changes_saved").to_owned());
            }
            cx.notify();
            return;
        };
        let create = self
            .add_space
            .as_ref()
            .is_some_and(|dialog| dialog.tab == AddSpaceTab::Create);
        self.choose_space(&space, window, cx);
        self.close_add_space(window, cx);
        if create {
            // Tauri enchaîne sur « Gérer l'Espace » après la création.
            self.open_space_dialog(space, spaces::SpaceTab::General, window, cx);
        } else {
            // Les salons communs sont rejoints d'office ; « Parcourir les
            // salons » ne s'ouvre que s'il reste un salon sur demande ou un
            // échec (Tauri l'ouvrait toujours, `GestionEspaces.tsx:123-127`).
            self.start_space_entry(space, cx);
        }
    }

    fn choose_space(&mut self, space: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.preferences.active_space.as_deref() != Some(space) {
            self.stop_inline(window);
        }
        self.preferences.active_space = Some(space.to_owned());
        self.sync_admin_scope();
        self.persist();
        let _ = cx;
    }

    // ── Rendu ────────────────────────────────────────────────────────────────

    pub(super) fn render_add_space(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(dialog) = &self.add_space else {
            return div().into_any_element();
        };
        let p = self.palette;
        let viewport = window.viewport_size();
        let compact = f32::from(viewport.width) < 480.;
        let tab = dialog.tab;
        let busy = dialog.request.is_some();
        let error = dialog.error.clone();
        let address = dialog.address.clone();
        let name = dialog.name.clone();
        let description = dialog.description.clone();
        let public = dialog.public;
        let logo = dialog
            .logo
            .as_ref()
            .map(|logo| (logo.name.clone(), logo.preview.clone()));
        let migrate_rooms = dialog.migrate_rooms;
        let migrate_library = dialog.migrate_library;
        let selected = dialog.selection.clone();
        let library = dialog.library.clone();
        let saisie = adresse_saisie(&dialog.address.read(cx).value());
        let join_ready = saisie.est_valide();
        let format_error = saisie.erreur().map(|cle| t(cle).to_owned());
        let empty_name = dialog.name.read(cx).value().trim().is_empty();
        let premier = !self.rooms.iter().any(|room| room.is_space);
        // Noms et identifiants possédés : le rendu appelle ensuite `&mut self`
        // pour les contrôles, sans garder d'emprunt sur `self.rooms`.
        let candidates: Vec<(String, String)> =
            migration_candidates(&self.rooms, self.admin_salon())
                .into_iter()
                .map(|room| (room.id.clone(), room.name.clone()))
                .collect();

        // Un scroller par onglet : GPUI range l'offset dans l'état de
        // l'élément, indexé par son id. Partagé, l'offset de Créer (liste de
        // migrations) restait appliqué à Rejoindre, dont le formulaire court
        // s'ouvrait décalé. Le corps garde son overflow pour les hauteurs
        // exceptionnellement petites.
        let mut body = div()
            .id(if tab == AddSpaceTab::Join {
                "add-space-body-join"
            } else {
                "add-space-body-create"
            })
            .flex()
            .flex_col()
            .gap(px(16.))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pr(px(2.));

        // Onglets : segment unique, l'actif sur `accent_container`.
        let mut tabs = div()
            .id("add-space-tabs")
            .flex()
            .gap(px(4.))
            .p(px(4.))
            .rounded(px(14.))
            .bg(p.high);
        for create in [false, true] {
            let key = if create {
                "add-space-tab-create"
            } else {
                "add-space-tab-join"
            };
            let active = (tab == AddSpaceTab::Create) == create;
            tabs = tabs.child(
                self.control(key, UiAction::AddSpaceTab(create), cx)
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(px(32.))
                    .rounded(px(10.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(active, |d| {
                        d.bg(p.accent_container).text_color(p.on_accent_container)
                    })
                    .when(!active, |d| d.text_color(p.muted))
                    .when(busy, |d| d.opacity(0.5))
                    .child(t(if create {
                        "spaces.create"
                    } else {
                        "spaces.join"
                    }))
                    .child(self.record_bounds(key)),
            );
        }
        body = body.child(tabs);

        if tab == AddSpaceTab::Join {
            body = body
                .child(
                    div()
                        .relative()
                        .text_size(px(12.))
                        .line_height(relative(1.6))
                        .text_color(p.muted)
                        .child(t("spaces.joinHelp"))
                        .child(self.record_bounds("add-space-help")),
                )
                // L'agencement Tauri s'arrête à l'aide : l'exemple vit dans le
                // placeholder du champ, aucun paragraphe ne rallonge la carte.
                .child(self.add_space_field("address", t("spaces.address"), &address, false, busy));
            if let Some(message) = format_error {
                // Sous le champ, avant toute action : la saisie invalide ne
                // devient jamais un envoi. Les préfixes valides n'affichent
                // rien, seulement l'aide au-dessus.
                body = body.child(
                    div()
                        .relative()
                        .text_size(px(12.))
                        .line_height(relative(1.5))
                        .text_color(p.error)
                        .child(message)
                        .child(self.record_bounds("add-space-format-error")),
                );
            }
        } else {
            body = body
                .child(self.add_space_field("name", t("spaces.name"), &name, false, busy))
                .child(self.add_space_field(
                    "description",
                    t("spaces.description"),
                    &description,
                    true,
                    busy,
                ))
                .child(self.add_space_logo_row(logo.clone(), busy, cx))
                .child(self.add_space_switch_row(
                    "add-space-public",
                    t("spaces.public"),
                    t("spaces.publicHelp"),
                    public,
                    UiAction::AddSpaceFlag("public"),
                    cx,
                ));
            if premier {
                let mut migration = div()
                    .id("add-space-migrations")
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(self.add_space_check_row(
                        "add-space-migrate-rooms".into(),
                        t("spaces.migrateRooms"),
                        migrate_rooms,
                        UiAction::AddSpaceFlag("migrate-rooms"),
                        cx,
                    ));
                if migrate_rooms {
                    migration = migration.child(
                        div()
                            .text_size(px(12.))
                            .line_height(relative(1.6))
                            .text_color(p.muted)
                            .child(t("spaces.migrationHelp")),
                    );
                    if candidates.is_empty() {
                        migration = migration.child(
                            div()
                                .text_size(px(12.))
                                .text_color(p.muted)
                                .child(t("spaces.noRooms")),
                        );
                    }
                    let mut list = div()
                        .id("add-space-room-list")
                        .max_h(px(230.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(8.));
                    for (index, (id, nom)) in candidates.iter().enumerate() {
                        let key = format!("add-space-room-{index}");
                        let checked = selected.contains(id);
                        list = list.child(self.add_space_check_row(
                            key,
                            SharedString::from(nom.clone()),
                            checked,
                            UiAction::AddSpaceRoom(id.clone()),
                            cx,
                        ));
                    }
                    migration = migration.child(list);
                }
                if library.is_some() {
                    migration = migration.child(self.add_space_check_row(
                        "add-space-migrate-library".into(),
                        t("spaces.migrateLibrary"),
                        migrate_library,
                        UiAction::AddSpaceFlag("migrate-library"),
                        cx,
                    ));
                }
                body = body.child(migration);
            }
        }

        let can_submit = !busy
            && match tab {
                AddSpaceTab::Join => join_ready,
                AddSpaceTab::Create => !empty_name,
            };
        // `Stateful<Div>` n'a pas de disabled natif : le bouton inerte garde
        // son identifiant et sa sonde, sans survol, et `submit_add_space`
        // refuse la même saisie pour la souris comme pour Entrée.
        let mut submit = if can_submit {
            self.filled_control("add-space-submit", UiAction::AddSpaceSubmit, cx)
        } else {
            self.bare_control("add-space-submit", UiAction::AddSpaceSubmit, cx)
                .bg(p.accent)
                .text_color(p.on_accent)
                .opacity(0.55)
                .cursor_default()
        };
        submit = submit
            .relative()
            .px(px(14.))
            .py(px(8.))
            .min_h(px(36.))
            .rounded(px(10.))
            .text_size(px(13.))
            .when(tab == AddSpaceTab::Create, |d| {
                d.child(Icon::new(IconName::Plus).size(px(16.)))
            })
            .child(t(if tab == AddSpaceTab::Create {
                "spaces.create"
            } else {
                "spaces.join"
            }))
            .child(self.record_bounds("add-space-submit"));

        let mut footer = div()
            .id("add-space-actions")
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .pt(px(8.));
        if busy {
            footer = footer.child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(t("spaces.working")),
            );
        }
        footer = footer
            .child(
                self.control("add-space-cancel", UiAction::Close, cx)
                    .relative()
                    .px(px(14.))
                    .py(px(8.))
                    .min_h(px(36.))
                    .rounded(px(10.))
                    .text_size(px(13.))
                    .text_color(p.muted)
                    .when(busy, |d| d.opacity(0.5))
                    .child(t("auth.cancel"))
                    .child(self.record_bounds("add-space-cancel")),
            )
            .child(submit);

        let mut dialog_card = div()
            .id("add-space-dialog")
            .relative()
            .w(px(520.))
            .max_w(relative(0.94))
            .max_h(relative(0.90))
            .p(px(if compact { 20. } else { 24. }))
            .rounded(px(20.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .occlude()
            .flex()
            .flex_col()
            .gap(px(16.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .size(px(36.))
                            .flex_shrink_0()
                            .rounded(px(12.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg({
                                let mut c = p.accent;
                                c.a = 0.12;
                                c
                            })
                            // Tauri : la modale d'ajout garde l'icône Users,
                            // même après le choix d'un logo (celui-ci vit dans
                            // le champ Logo, pas dans l'en-tête).
                            .child(
                                Icon::new(IconName::Users)
                                    .size(px(20.))
                                    .text_color(p.accent),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .text_ellipsis()
                            .child(t("spaces.add")),
                    )
                    .child(
                        self.icon_button("add-space-close", IconName::X, UiAction::Close, cx)
                            .relative()
                            .disabled(busy)
                            .child(self.record_bounds("add-space-close")),
                    ),
            );
        if let Some(error) = error {
            dialog_card = dialog_card.child(
                div()
                    .relative()
                    .text_size(px(12.))
                    .line_height(relative(1.5))
                    .text_color(p.error)
                    .child(error)
                    .child(self.record_bounds("add-space-error")),
            );
        }
        dialog_card = dialog_card
            // Le corps défile ; la sonde du harnais doit décrire le viewport,
            // pas le contenu translaté par le défilement (GPUI translate les
            // enfants absolus d'un scroller). Un wrapper neutre porte la
            // sonde, le corps garde son `flex_1` et son overflow.
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(body)
                    .child(self.record_bounds("add-space-body")),
            )
            // La rangée d'actions vit hors du corps défilant : avec la liste
            // de migrations, un pied placé dans le contenu sortait du clip et
            // son rectangle enregistré devenait inatteignable (ni Annuler ni
            // Créer cliquables). Le pied reste peint sous le viewport, le
            // corps prend la hauteur restante et défile seul.
            .child(footer)
            .child(self.record_bounds("add-space-dialog"));

        self.modal_backdrop(
            "add-space-scrim",
            rgba(0x000000aa),
            Some(|this, window, cx| {
                if !this.add_space_busy() {
                    this.close_add_space(window, cx);
                }
                let _ = cx;
            }),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .child(dialog_card)
        .into_any_element()
    }

    fn add_space_field<'a>(
        &self,
        id: &'static str,
        label: &str,
        input: impl Into<super::components::TextEntry<'a>>,
        _multiline: bool,
        busy: bool,
    ) -> AnyElement {
        let p = self.palette;
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(label.to_owned()),
            )
            .child(input.into().field(p.high, busy))
            .child(self.record_bounds(&format!("add-space-field-{id}")))
            .into_any_element()
    }

    fn add_space_logo_row(
        &mut self,
        logo: Option<(String, Arc<RenderImage>)>,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let button = self
            .control("add-space-logo", UiAction::AddSpaceLogo, cx)
            .relative()
            .w_full()
            .justify_start()
            .gap(px(12.))
            .p(px(12.))
            .rounded(px(12.))
            .bg(p.high)
            .when(busy, |d| d.opacity(0.5))
            .child(
                div()
                    .size(px(64.))
                    .flex_shrink_0()
                    .rounded(px(12.))
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg({
                        let mut c = p.accent;
                        c.a = 0.12;
                        c
                    })
                    .when_some(logo.as_ref(), |d, (_, preview)| {
                        d.child(
                            img(preview.clone())
                                .w(px(64.))
                                .h(px(64.))
                                .object_fit(ObjectFit::Cover),
                        )
                    })
                    .when(logo.is_none(), |d| {
                        d.child(
                            Icon::new(IconName::Image)
                                .size(px(20.))
                                .text_color(p.accent),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text)
                            .child(t(if logo.is_some() {
                                "spaces.changeLogo"
                            } else {
                                "spaces.chooseLogo"
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .text_ellipsis()
                            .child(
                                logo.as_ref()
                                    .map(|(name, _)| name.clone())
                                    .unwrap_or_else(|| t("spaces.noLogo").to_owned()),
                            ),
                    ),
            )
            .child(self.record_bounds("add-space-logo"));
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(t("spaces.logo")),
            )
            .child(button)
            .into_any_element()
    }

    fn add_space_switch_row(
        &mut self,
        id: &'static str,
        label: &str,
        help: &str,
        on: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let switch =
            self.control(id, action, cx)
                .relative()
                .w(px(44.))
                .h(px(24.))
                .rounded_full()
                .bg(if on { p.accent } else { p.highest })
                .when(on, |d| d.justify_end().pr(px(3.)))
                .when(!on, |d| d.justify_start().pl(px(3.)))
                .child(div().size(px(18.)).rounded_full().bg(if on {
                    p.on_accent
                } else {
                    p.muted
                }))
                .child(self.record_bounds(id));
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(switch)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.))
                            .text_color(p.text)
                            .child(label.to_owned()),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(relative(1.6))
                    .text_color(p.muted)
                    .child(help.to_owned()),
            )
            .into_any_element()
    }

    fn add_space_check_row(
        &mut self,
        id: String,
        label: impl Into<SharedString>,
        checked: bool,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let key = id;
        let box_id = format!("{key}-box");
        self.control(SharedString::from(key.clone()), action, cx)
            .relative()
            .w_full()
            .justify_start()
            .gap(px(10.))
            .text_size(px(13.))
            .text_color(p.text)
            .child(
                div()
                    .size(px(20.))
                    .flex_shrink_0()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if checked { p.accent } else { p.outline_variant })
                    .bg(if checked { p.accent } else { p.high })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |d| {
                        d.child(
                            Icon::new(IconName::Check)
                                .size(px(13.))
                                .text_color(p.on_accent),
                        )
                    })
                    .child(self.record_bounds(&box_id)),
            )
            .child(div().flex_1().min_w_0().child(label.into()))
            .child(self.record_bounds(&key))
            .into_any_element()
    }
}

#[cfg(debug_assertions)]
impl SionApp {
    /// Journal du harnais : payload exact reçu par le backend, jamais réseau.
    fn append_add_space_action(&self, payload: Value) {
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(
            self.backend
                .directory
                .join("preview-add-space-actions.jsonl"),
        ) {
            let _ = writeln!(file, "{payload}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{adresse_saisie, create_fields, migration_candidates, AdresseSaisie};
    use serde_json::json;
    use sion_matrix::Salon;

    fn room(id: &str, name: &str) -> Salon {
        Salon {
            id: id.into(),
            name: name.into(),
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
            is_transcript: false,
            transcript_parent: None,
            knock_requests: 0,
            invited_by: None,
        }
    }

    #[test]
    fn migration_candidates_exclude_spaces_dms_soundboards_and_admin() {
        let mut space = room("!space:sion.test", "Espace");
        space.is_space = true;
        let mut dm = room("!dm:sion.test", "MP");
        dm.is_dm = true;
        let mut board = room("!board:sion.test", "Bibliothèque");
        board.is_soundboard = true;
        let mut session = room("!session:sion.test", "Transcription");
        session.is_transcript = true;
        let rooms = vec![
            room("!admin:sion.test", "Admin"),
            room("!general:sion.test", "Général"),
            space,
            dm,
            board,
            session,
            room("!dev:sion.test", "Développement"),
        ];
        let noms: Vec<_> = migration_candidates(&rooms, Some("!admin:sion.test"))
            .into_iter()
            .map(|room| room.name.as_str())
            .collect();
        assert_eq!(noms, ["Général", "Développement"]);
    }

    #[test]
    fn create_fields_only_send_checked_migrations_and_confirmed_created_space() {
        let rooms = vec!["!general:sion.test".to_owned()];
        let fields = create_fields(
            " Équipe ",
            "Description",
            true,
            Some(&[0xFF, 0xD8]),
            Some(&rooms),
            Some("!board:sion.test"),
            Some("!created:sion.test"),
        );
        assert_eq!(fields["name"], "Équipe");
        assert_eq!(fields["topic"], "Description");
        assert_eq!(fields["public"], true);
        assert_eq!(fields["logo_jpeg"], json!([255, 216]));
        assert_eq!(fields["migration_rooms"], json!(rooms));
        assert_eq!(fields["migration_library"], "!board:sion.test");
        assert_eq!(fields["created_space"], "!created:sion.test");
    }

    #[test]
    fn adresse_vide_ou_partielle_reste_une_aide_sans_erreur() {
        for entree in [
            "",
            "   ",
            "#",
            "#equipe",
            "#equipe:",
            "!",
            "matrix:",
            "matrix:r",
            "matrix:r/",
            "https://",
            "https://matrix.to/",
            "https://matrix.to/#/",
        ] {
            assert!(
                matches!(
                    adresse_saisie(entree),
                    AdresseSaisie::Vide | AdresseSaisie::Partielle
                ),
                "{entree:?} ne doit pas afficher d'erreur de format"
            );
        }
        assert_eq!(adresse_saisie(""), AdresseSaisie::Vide);
        assert!(!adresse_saisie("#equipe").est_valide());
        assert_eq!(adresse_saisie("#equipe").erreur(), None);
    }

    #[test]
    fn adresse_invalide_est_signalee_avant_toute_soumission() {
        for entree in [
            "gdfgdfg",
            "nom nu",
            "https://example.com/space",
            "https://matrix.to/#/%ZZ",
            "#equipe/serveur",
            "#a/b:",
            "#equipe avec espace:",
            "#:",
            "!abc?commande=true",
            "matrix:u/@a:b",
        ] {
            let saisie = adresse_saisie(entree);
            assert_eq!(saisie, AdresseSaisie::Invalide, "{entree:?}");
            assert_eq!(saisie.erreur(), Some("spaces.invalidAddress"));
            assert!(!saisie.est_valide());
        }
    }

    #[test]
    fn adresse_valide_reutilise_le_decodeur_du_backend() {
        let alias = adresse_saisie("#équipe:serveur.example:8448");
        assert!(alias.est_valide());
        assert_eq!(alias.erreur(), None);
        match alias {
            AdresseSaisie::Valide(adresse) => {
                assert_eq!(adresse.adresse, "#équipe:serveur.example:8448");
                assert!(adresse.via.is_empty());
            }
            autre => panic!("alias accepté attendu, obtenu {autre:?}"),
        }

        let v12 = adresse_saisie("!opaqueV12");
        assert!(v12.est_valide());

        let lien = adresse_saisie(
            "https://matrix.to/#/%23%C3%A9quipe%3Aexemple.org?via=a.example&via=b.example&via=a.example",
        );
        match lien {
            AdresseSaisie::Valide(adresse) => {
                assert_eq!(adresse.adresse, "#équipe:exemple.org");
                assert_eq!(adresse.via, ["a.example", "b.example"]);
            }
            autre => panic!("lien accepté attendu, obtenu {autre:?}"),
        }

        for uri in [
            "matrix:r/equipe%3Aexemple.org?via=a.example",
            "matrix:roomid/Opaque?via=remote.example",
        ] {
            assert!(adresse_saisie(uri).est_valide(), "{uri:?}");
        }
    }
}
