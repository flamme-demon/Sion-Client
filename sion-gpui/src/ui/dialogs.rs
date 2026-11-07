use super::*;

impl SionApp {
    pub(super) fn open_form(
        &mut self,
        kind: FormKind,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(image) = self.login_qr.take() {
            let _ = window.drop_image(image);
        }
        let title = match kind {
            FormKind::LoginQr => "Connecter un téléphone par QR",
            FormKind::ImportSound => "Importer et découper un son",
            FormKind::ImportMeme => "Importer et découper une vidéo",
            FormKind::CreateRoom => "Nouveau salon",
            FormKind::CreateSpace => "Nouvel espace",
            FormKind::JoinRoom => "Rejoindre un salon",
            FormKind::DirectMessage => "Nouvelle conversation",
            FormKind::Invite => "Inviter un membre",
            FormKind::Rename => "Renommer le salon",
            FormKind::Topic => "Sujet du salon",
            FormKind::ProfileName => "Nom affiché",
            FormKind::Password => "Changer de mot de passe",
            FormKind::Recover => "Récupérer les messages chiffrés",
            FormKind::InitializeEncryption => "Configurer la sauvegarde chiffrée",
            FormKind::RemoveDevice => "Déconnecter cet appareil",
            FormKind::Poll => "Créer un sondage",
            FormKind::AdminCommand => "Commande d'administration",
            FormKind::AdminAccount(action) => match action {
                "approve" => "Admettre dans cet espace",
                "suspend" => "Suspendre le compte",
                "resume" => "Réactiver le compte",
                "deactivate" => "Désactiver le compte",
                "promote" => "Accorder l'administration du serveur",
                _ => "Retirer l'administration du serveur",
            },
            FormKind::EditSound => "Modifier le son",
            FormKind::EditMeme => "Modifier le mème",
            FormKind::UploadSound => "Ajouter un son",
            FormKind::UploadMeme => "Ajouter un mème",
            FormKind::DeleteMessage => "Supprimer le message",
            FormKind::LeaveRoom => "Quitter le salon",
            FormKind::DeleteBoardEntry => "Supprimer ce média",
            FormKind::Kick => "Expulser le membre",
            FormKind::Ban => "Bannir le membre",
            FormKind::Power => "Droits du membre",
            FormKind::GenerateVoice => "Générer une voix locale",
            FormKind::Unban => "Débannir une personne",
            FormKind::RecoveryKey => "Nouvelle clé de récupération",
            FormKind::SpaceRename => "Renommer l'espace",
            FormKind::SpaceTopic => "Description de l'espace",
            FormKind::SpaceInvite => "Inviter dans l'espace",
            FormKind::SpaceLeave => "Quitter l'espace",
            FormKind::SpaceAttach => "Ajouter un salon existant",
            FormKind::SpaceDetach => "Retirer un salon de l'espace",
            FormKind::Conservation => "Conservation des messages et fichiers",
        };
        let room = if matches!(kind, FormKind::Conservation) && !target.is_empty() {
            target.clone()
        } else if matches!(kind, FormKind::AdminAccount(_)) {
            self.preferences
                .active_space
                .clone()
                .filter(|id| id != "@dm")
                .unwrap_or_default()
        } else if matches!(
            kind,
            FormKind::CreateRoom
                | FormKind::SpaceRename
                | FormKind::SpaceTopic
                | FormKind::SpaceInvite
                | FormKind::SpaceLeave
                | FormKind::SpaceAttach
                | FormKind::SpaceDetach
        ) {
            self.preferences
                .active_space
                .clone()
                .filter(|id| id != "@dm")
                .unwrap_or_default()
        } else if matches!(
            kind,
            FormKind::EditSound
                | FormKind::EditMeme
                | FormKind::UploadSound
                | FormKind::UploadMeme
                | FormKind::DeleteBoardEntry
        ) {
            self.board.clone().unwrap_or_default()
        } else {
            self.preferences.active_room.clone().unwrap_or_default()
        };
        let mut fields = vec![];
        let mut add = |key: &'static str,
                       label: &'static str,
                       value: String,
                       required: bool,
                       secret: bool,
                       multiline: bool| {
            let input = cx.new(|cx| {
                let input = InputState::new(window, cx)
                    .default_value(value)
                    .masked(secret);
                if multiline {
                    input.multi_line(true).auto_grow(3, 7)
                } else {
                    input
                }
            });
            fields.push(Field {
                key,
                label,
                input,
                required,
                secret,
            });
        };
        match kind {
            FormKind::AdminAccount(_) => add(
                "target",
                "Compte concerné (@personne:serveur)",
                target.clone(),
                true,
                false,
                false,
            ),
            FormKind::ImportSound | FormKind::ImportMeme => {
                add(
                    "source",
                    "Fichier choisi",
                    String::new(),
                    false,
                    false,
                    false,
                );
                add(
                    "url",
                    "Ou adresse HTTP/HTTPS",
                    String::new(),
                    false,
                    false,
                    false,
                );
                add(
                    "name",
                    "Nom dans la bibliothèque",
                    String::new(),
                    true,
                    false,
                    false,
                );
                add("category", "Catégorie", "Autre".into(), false, false, false);
                add(
                    "start",
                    "Début (secondes ou mm:ss)",
                    "0".into(),
                    true,
                    false,
                    false,
                );
                add(
                    "end",
                    "Fin (secondes ou mm:ss)",
                    if matches!(kind, FormKind::ImportMeme) {
                        "15"
                    } else {
                        "20"
                    }
                    .into(),
                    true,
                    false,
                    false,
                );
            }
            FormKind::CreateRoom | FormKind::CreateSpace => {
                add("name", "Nom", String::new(), true, false, false);
                if matches!(kind, FormKind::CreateSpace) {
                    add("topic", "Description", String::new(), false, false, true);
                }
            }
            FormKind::JoinRoom => add(
                "target",
                "Identifiant ou alias Matrix (!salon:serveur ou #salon:serveur)",
                target.clone(),
                true,
                false,
                false,
            ),
            FormKind::DirectMessage
            | FormKind::Invite
            | FormKind::Unban
            | FormKind::SpaceInvite => add(
                "target",
                "Identifiant Matrix (@personne:serveur)",
                target.clone(),
                true,
                false,
                false,
            ),
            FormKind::Rename => add(
                "name",
                "Nom du salon",
                self.active_room()
                    .map(|room| room.name.clone())
                    .unwrap_or_default(),
                true,
                false,
                false,
            ),
            FormKind::Topic => add(
                "topic",
                "Sujet",
                self.active_room()
                    .and_then(|room| room.topic.clone())
                    .unwrap_or_default(),
                false,
                false,
                true,
            ),
            FormKind::ProfileName => add(
                "name",
                "Nom affiché",
                self.user_id()
                    .trim_start_matches('@')
                    .split(':')
                    .next()
                    .unwrap_or_default()
                    .into(),
                true,
                false,
                false,
            ),
            FormKind::Password => {
                add(
                    "old",
                    "Mot de passe actuel",
                    String::new(),
                    true,
                    true,
                    false,
                );
                add(
                    "new",
                    "Nouveau mot de passe",
                    String::new(),
                    true,
                    true,
                    false,
                );
                add(
                    "confirm",
                    "Confirmer le nouveau mot de passe",
                    String::new(),
                    true,
                    true,
                    false,
                );
            }
            FormKind::Recover => add(
                "key",
                "Clé de récupération",
                String::new(),
                true,
                true,
                true,
            ),
            FormKind::InitializeEncryption | FormKind::RemoveDevice | FormKind::LoginQr => add(
                "password",
                "Mot de passe du compte",
                String::new(),
                true,
                true,
                false,
            ),
            FormKind::Poll => {
                add("question", "Question", String::new(), true, false, false);
                add(
                    "answers",
                    "Réponses (une par ligne)",
                    String::new(),
                    true,
                    false,
                    true,
                );
            }
            FormKind::AdminCommand => add("command", "Commande", target.clone(), true, false, true),
            FormKind::SpaceRename => add(
                "name",
                "Nom de l'espace",
                self.rooms
                    .iter()
                    .find(|space| space.id == room)
                    .map(|space| space.name.clone())
                    .unwrap_or_default(),
                true,
                false,
                false,
            ),
            FormKind::SpaceTopic => add(
                "topic",
                "Description",
                self.rooms
                    .iter()
                    .find(|space| space.id == room)
                    .and_then(|space| space.topic.clone())
                    .unwrap_or_default(),
                false,
                false,
                true,
            ),
            FormKind::SpaceAttach | FormKind::SpaceDetach => add(
                "target",
                "Identifiant du salon (!salon:serveur)",
                target.clone(),
                true,
                false,
                false,
            ),
            FormKind::Conservation => add(
                "days",
                "Conserver les messages pendant (jours)",
                "30".into(),
                true,
                false,
                false,
            ),
            FormKind::UploadSound
            | FormKind::UploadMeme
            | FormKind::EditSound
            | FormKind::EditMeme => {
                let sound = self.sounds.iter().find(|sound| sound.event_id == target);
                let meme = self.memes.iter().find(|meme| meme.event_id == target);
                add(
                    "name",
                    "Nom",
                    sound
                        .map(|sound| sound.label.clone())
                        .or_else(|| meme.map(|meme| meme.label.clone()))
                        .unwrap_or_default(),
                    true,
                    false,
                    false,
                );
                add(
                    "category",
                    "Catégorie (ex. Films/Kaamelott)",
                    sound
                        .map(|sound| sound.category.clone())
                        .or_else(|| meme.map(|meme| meme.category.clone()))
                        .unwrap_or_else(|| "Autre".into()),
                    false,
                    false,
                    false,
                );
                if matches!(kind, FormKind::EditSound) {
                    add(
                        "gain",
                        "Volume",
                        sound.map(|s| s.gain).unwrap_or(1.).to_string(),
                        false,
                        false,
                        false,
                    );
                }
                if matches!(kind, FormKind::EditSound | FormKind::EditMeme) {
                    add(
                        "emoji",
                        "Emoji",
                        sound
                            .and_then(|sound| sound.emoji.clone())
                            .or_else(|| meme.and_then(|meme| meme.emoji.clone()))
                            .unwrap_or_default(),
                        false,
                        false,
                        false,
                    );
                }
            }
            FormKind::Kick | FormKind::Ban => {
                add("reason", "Raison", String::new(), false, false, true)
            }
            FormKind::Power => add(
                "level",
                "Niveau de droits (0 : membre, 50 : modérateur, 100 : administrateur)",
                "0".into(),
                true,
                false,
                false,
            ),
            FormKind::GenerateVoice => {
                let voice = self
                    .sounds
                    .iter()
                    .find(|voice| voice.event_id == target && voice.kind == "voice");
                add(
                    "name",
                    "Nom du son généré",
                    String::new(),
                    true,
                    false,
                    false,
                );
                add(
                    "model",
                    "Modèle installé (chatterbox, higgs_v3 ou qwen3_tts)",
                    voice
                        .and_then(|voice| voice.tts_model.clone())
                        .unwrap_or_else(|| "chatterbox".into()),
                    true,
                    false,
                    false,
                );
                add(
                    "text",
                    "Texte à prononcer",
                    String::new(),
                    true,
                    false,
                    true,
                );
                add(
                    "reference",
                    "Transcription exacte de l'extrait de référence (Higgs et Qwen3)",
                    voice
                        .and_then(|voice| voice.ref_text.clone())
                        .unwrap_or_default(),
                    false,
                    false,
                    true,
                );
                add("language", "Langue", "fr".into(), true, false, false);
            }
            _ => {}
        }
        self.form_subscriptions.clear();
        for field in &fields {
            self.form_subscriptions
                .push(cx.subscribe(&field.input, |_, _, _: &InputEvent, cx| cx.notify()));
        }
        let mut flags = BTreeMap::new();
        if matches!(kind, FormKind::CreateRoom) {
            flags.insert("voice", false);
            flags.insert("public", false);
            flags.insert("encrypted", true);
            flags.insert("library", false);
        }
        if matches!(kind, FormKind::CreateSpace) {
            flags.insert("public", false);
        }
        if matches!(kind, FormKind::Poll) {
            flags.insert("secret", false);
        }
        if matches!(kind, FormKind::Conservation) {
            flags.insert("unlimited", false);
        }
        if let Some(field) = fields.first() {
            field.input.update(cx, |input, cx| input.focus(window, cx));
        }
        let board_edit = matches!(kind, FormKind::EditSound | FormKind::EditMeme);
        if matches!(kind, FormKind::EditSound) {
            let gain = fields
                .iter()
                .find(|f| f.key == "gain")
                .and_then(|f| f.input.read(cx).value().parse::<f32>().ok())
                .unwrap_or(1.);
            self.edit_gain
                .update(cx, |slider, cx| slider.set_value(gain, window, cx));
        }
        let original: serde_json::Map<String, Value> = fields
            .iter()
            .map(|f| {
                (
                    f.key.to_owned(),
                    json!(f.input.read(cx).value().to_string()),
                )
            })
            .collect();
        let retention = matches!(kind, FormKind::Conservation);
        self.overlay = Some(Overlay {
            kind: OverlayKind::Form(kind),
            title: title.into(),
            room,
            target,
            fields,
            flags,
            data: Value::Null,
            request: None,
            error: None,
            success: None,
        });
        if board_edit {
            self.overlay.as_mut().unwrap().data = json!({"original_fields":original});
        }
        if retention {
            self.overlay_query(Query::Conservation, String::new());
        }
    }

    pub(super) fn open_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        let title = match page {
            Page::Discover => "Découvrir les salons",
            Page::People => "Trouver une personne",
            Page::Room => "Gérer le salon",
            Page::Space => "Gérer l'espace",
            Page::Admin => "Administration",
            Page::Summary => "Compte-rendu local",
            Page::Emoji => "Emojis",
            _ => "Réglages",
        };
        let room = if matches!(page, Page::Space | Page::Admin) {
            self.preferences
                .active_space
                .clone()
                .filter(|id| id != "@dm")
                .unwrap_or_default()
        } else {
            self.preferences.active_room.clone().unwrap_or_default()
        };
        let fields = if page == Page::People {
            vec![Field {
                key: "term",
                label: "Nom ou identifiant Matrix",
                input: cx
                    .new(|cx| InputState::new(window, cx).placeholder("Rechercher une personne…")),
                required: false,
                secret: false,
            }]
        } else {
            vec![]
        };
        self.overlay = Some(Overlay {
            kind: OverlayKind::Page(page.clone()),
            title: title.into(),
            room,
            target: String::new(),
            fields,
            flags: BTreeMap::new(),
            data: Value::Null,
            request: None,
            error: None,
            success: None,
        });
        let query = match page {
            Page::Devices => Some(Query::Devices),
            Page::Security => Some(Query::Security),
            Page::Discover => Some(Query::Discover),
            Page::Models => Some(Query::Models),
            Page::Room => Some(Query::Members),
            Page::Space => Some(Query::SpaceHierarchy),
            Page::Admin => Some(Query::Admin),
            Page::Ignored => Some(Query::Ignored),
            _ => None,
        };
        if let Some(query) = query {
            self.overlay_query(query, String::new());
        }
        #[cfg(feature = "native-voice")]
        if matches!(page, Page::Audio | Page::Camera) {
            self.backend
                .voice
                .dispatch(crate::voice::VoiceCommand::Enumerate);
        }
    }

    pub(super) fn overlay_query(&mut self, kind: Query, term: String) {
        let id = self.next_request();
        if let Some(overlay) = &mut self.overlay {
            overlay.request = Some(id);
            overlay.error = None;
            let term = if term.is_empty() {
                overlay
                    .fields
                    .iter()
                    .find(|field| field.key == "term")
                    .map(|_| term.clone())
                    .unwrap_or(term)
            } else {
                term
            };
            self.backend.dispatch(Action::Query {
                id,
                kind,
                room: overlay.room.clone(),
                term,
            });
        }
    }

    pub(super) fn submit_form(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(overlay) = &mut self.overlay else {
            return;
        };
        let OverlayKind::Form(kind) = &overlay.kind else {
            return;
        };
        if overlay.request.is_some() {
            return;
        }
        let kind = kind.clone();
        let mut fields = serde_json::Map::new();
        if let FormKind::AdminAccount(action) = &kind {
            fields.insert("action".into(), json!(action));
        }
        for field in &overlay.fields {
            let value = field.input.read(cx).value().to_string();
            if field.required && value.trim().is_empty() {
                overlay.error = Some(format!("Le champ « {} » est obligatoire.", field.label));
                cx.notify();
                return;
            }
            fields.insert(field.key.into(), Value::String(value));
        }
        for (key, value) in &overlay.flags {
            fields.insert((*key).into(), Value::Bool(*value));
        }
        if matches!(kind, FormKind::LoginQr) {
            let password = fields["password"].as_str().unwrap_or_default().to_owned();
            let id = self.next_request();
            if let Some(overlay) = &mut self.overlay {
                overlay.request = Some(id);
                overlay.error = None;
            }
            self.backend.dispatch(Action::LoginQr { id, password });
            return;
        }
        if matches!(kind, FormKind::ImportSound | FormKind::ImportMeme) {
            self.act(UiAction::ImportStage("prepare"), _window, cx);
            return;
        }
        if matches!(kind, FormKind::Password) && fields.get("new") != fields.get("confirm") {
            overlay.error = Some("Les nouveaux mots de passe ne correspondent pas.".into());
            return;
        }
        if matches!(kind, FormKind::Power) {
            let Some(level) = fields
                .get("level")
                .and_then(Value::as_str)
                .and_then(|text| text.parse::<i64>().ok())
                .filter(|level| *level >= 0)
            else {
                overlay.error = Some("Le niveau doit être un entier positif.".into());
                return;
            };
            fields.insert("level".into(), json!(level));
        }
        if matches!(kind, FormKind::Conservation) {
            let policy = if fields["unlimited"].as_bool() == Some(true) {
                json!({ "mode": "unlimited" })
            } else {
                let Some(days) = fields["days"]
                    .as_str()
                    .and_then(|value| value.parse::<u64>().ok())
                    .filter(|days| (1..=36500).contains(days))
                else {
                    overlay.error = Some("Choisis une durée entre 1 et 36 500 jours.".into());
                    return;
                };
                json!({ "mode": "days", "days": days })
            };
            fields.insert(
                "changes".into(),
                json!([{ "roomId": overlay.room, "policy": policy }]),
            );
        }
        let room = overlay.room.clone();
        let target = fields
            .get("target")
            .and_then(Value::as_str)
            .unwrap_or(&overlay.target)
            .to_owned();
        if matches!(kind, FormKind::GenerateVoice) {
            fields.insert("engine".into(), json!(self.preferences.tts_engine));
            if let Some(voice) = self
                .sounds
                .iter()
                .find(|voice| voice.event_id == target && voice.kind == "voice")
            {
                fields.insert("reference_mxc".into(), json!(voice.mxc_url));
            }
            self.act(
                UiAction::Native("tts-generate", Value::Object(fields)),
                _window,
                cx,
            );
            return;
        }
        if matches!(kind, FormKind::DeleteMessage) {
            self.backend.dispatch(Action::Delete {
                room,
                event: target,
            });
            self.overlay = None;
            return;
        }
        if matches!(kind, FormKind::UploadSound | FormKind::UploadMeme) {
            self.backend.dispatch(Action::BoardUpload {
                board: self.board.clone(),
                meme: matches!(kind, FormKind::UploadMeme),
                label: fields["name"].as_str().unwrap_or_default().into(),
                category: fields["category"].as_str().unwrap_or("Autre").into(),
            });
            self.overlay = None;
            return;
        }
        let mutation = match kind {
            FormKind::CreateRoom => Mutation::CreateRoom,
            FormKind::CreateSpace => Mutation::CreateSpace,
            FormKind::JoinRoom => Mutation::Join,
            FormKind::DirectMessage => Mutation::DirectMessage,
            FormKind::Invite => Mutation::Invite,
            FormKind::Rename => Mutation::RenameRoom,
            FormKind::Topic => Mutation::RoomTopic,
            FormKind::ProfileName => Mutation::ProfileName,
            FormKind::Password => Mutation::Password,
            FormKind::Recover => Mutation::Recover,
            FormKind::InitializeEncryption => Mutation::InitializeEncryption,
            FormKind::RemoveDevice => Mutation::RemoveDevice,
            FormKind::Poll => Mutation::Poll,
            FormKind::AdminCommand => Mutation::AdminCommand,
            FormKind::AdminAccount(_) => Mutation::AdminAccount,
            FormKind::EditSound => Mutation::EditSound,
            FormKind::EditMeme => Mutation::EditMeme,
            FormKind::LeaveRoom => Mutation::Leave,
            FormKind::DeleteBoardEntry => Mutation::DeleteBoardEntry,
            FormKind::Kick => Mutation::Kick,
            FormKind::Ban => Mutation::Ban,
            FormKind::Power => Mutation::Power,
            FormKind::Unban => Mutation::Unban,
            FormKind::RecoveryKey => Mutation::RecoveryKey,
            FormKind::SpaceRename => Mutation::RenameRoom,
            FormKind::SpaceTopic => Mutation::RoomTopic,
            FormKind::SpaceInvite => Mutation::Invite,
            FormKind::SpaceLeave => Mutation::Leave,
            FormKind::SpaceAttach => Mutation::SpaceAttach,
            FormKind::SpaceDetach => Mutation::SpaceDetach,
            FormKind::Conservation => Mutation::ConservationPreview,
            _ => return,
        };
        let id = self.next_request();
        if let Some(overlay) = &mut self.overlay {
            overlay.request = Some(id);
            overlay.error = None;
        }
        self.backend.dispatch(Action::Mutate {
            id,
            kind: mutation,
            room,
            target,
            fields: Value::Object(fields),
        });
    }

    pub(super) fn render_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.overlay.as_ref().is_some_and(|o| {
            matches!(
                o.kind,
                OverlayKind::Form(FormKind::EditSound | FormKind::EditMeme)
            )
        }) {
            return self.render_board_editor(cx);
        }
        let p = self.palette;
        let Some(overlay) = &self.overlay else {
            return div().into_any_element();
        };
        let title = overlay.title.clone();
        let compact = matches!(
            overlay.kind,
            OverlayKind::Form(_)
                | OverlayKind::Page(Page::Profile | Page::People | Page::Discover | Page::Space)
        );
        let compact_height = if matches!(overlay.kind, OverlayKind::Form(_)) {
            (overlay.fields.len() as f32 * 70. + overlay.flags.len() as f32 * 42. + 170.)
                .clamp(230., 700.)
        } else {
            600.
        };
        let content = match &overlay.kind {
            OverlayKind::Form(_) => self.render_form(cx),
            OverlayKind::Page(page) => self.render_page(page.clone(), window, cx),
            OverlayKind::Image { image, name } => self.render_image_viewer(
                image.clone(),
                name,
                &overlay.target,
                overlay.data["zoomed"].as_bool().unwrap_or(false),
                window,
                cx,
            ),
            OverlayKind::Player(player) => {
                let time = |ms: u64| format!("{}:{:02}", ms / 60000, ms / 1000 % 60);
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w_full()
                            .h(px(
                                (f32::from(window.viewport_size().height) - 320.).clamp(160., 400.)
                            ))
                            .rounded_lg()
                            .bg(rgb(0x08090d))
                            .flex()
                            .items_center()
                            .justify_center()
                            .children(self.player_image.as_ref().map(|image| {
                                img(image.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Contain)
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_3()
                            .child(self.button(
                                "player-back",
                                "−10 s",
                                UiAction::PlayerSeek(-10000),
                                cx,
                            ))
                            .child(
                                self.button(
                                    "player-pause",
                                    if player.paused() { "Lire" } else { "Pause" },
                                    UiAction::PlayerPause,
                                    cx,
                                )
                                .primary(),
                            )
                            .child(self.button(
                                "player-forward",
                                "+10 s",
                                UiAction::PlayerSeek(10000),
                                cx,
                            ))
                            .child(self.caption(format!(
                                "{} / {}",
                                time(player.position_ms()),
                                time(player.info.duration_ms)
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(self.caption("Volume"))
                            .child(self.button(
                                "player-volume-minus",
                                "−",
                                UiAction::PlayerVolume(-0.1),
                                cx,
                            ))
                            .child(self.caption(format!("{} %", (self.player_gain * 100.).round())))
                            .child(self.button(
                                "player-volume-plus",
                                "+",
                                UiAction::PlayerVolume(0.1),
                                cx,
                            )),
                    )
                    .into_any_element()
            }
        };
        let mut body = div().flex_1().min_h_0().flex().gap_6();
        body = body.child(
            div()
                .id("overlay-content")
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll()
                .pr_2()
                .child(content),
        );
        let mut dialog = div()
            .id("dialog")
            .relative()
            .w(px(if compact { 500. } else { 920. }))
            .max_w(relative(0.94))
            .h(px(if compact { compact_height } else { 650. }))
            .max_h(relative(0.90))
            .when(compact, |d| d.p(px(20.)))
            .when(!compact, |d| d.p_6())
            .rounded(px(if compact { 16. } else { 22. }))
            .bg(if compact { p.high } else { p.surface })
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_5()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .h(px(32.))
                    .flex_shrink_0()
                    .min_w_0()
                    .child(self.heading(title).min_w_0().flex_1().text_ellipsis())
                    .child(self.icon_button("close-dialog", IconName::X, UiAction::Close, cx)),
            )
            .child(body);
        if self.preview_mode {
            dialog = dialog.child(self.record_bounds("dialog"));
        }
        if let Some(overlay) = &self.overlay {
            if let Some(error) = &overlay.error {
                dialog = dialog.child(
                    div()
                        .p_3()
                        .rounded_md()
                        .bg(rgb(0x642a36))
                        .text_color(rgb(0xffffff))
                        .child(error.clone()),
                );
            }
            if overlay.request.is_some() {
                dialog = dialog.child(self.caption("Chargement…"));
            }
            if let Some(progress) = &overlay.success {
                dialog = dialog.child(self.caption(progress.clone()));
            }
        }
        div()
            .id("dialog-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x000000aa))
            .flex()
            .items_center()
            .justify_center()
            .on_click(cx.listener(|this, _, window, cx| this.act(UiAction::Close, window, cx)))
            .child(dialog)
            .into_any_element()
    }

    fn render_form(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(overlay) = &self.overlay else {
            return div().into_any_element();
        };
        let mut body = div().flex().flex_col().gap_5();
        let preview = overlay.data.get("conservation_preview").is_some()
            || overlay.data.get("import_preview").is_some();
        if let Some(retention) = overlay.data.get("conservation") {
            body = body.child(self.caption(format!(
                    "Conservation actuelle : {}",
                    retention["scope"]["effectiveDays"]
                        .as_u64()
                        .map(|days| format!("{days} jours"))
                        .unwrap_or_else(|| "illimitée".into())
                )));
            if retention["scope"]["editable"] != true {
                body = body
                    .child(self.caption("Tu ne peux pas modifier la conservation de ce salon."));
            }
        }
        for field in &overlay.fields {
            let input = Input::new(&field.input).disabled(preview || field.key == "source");
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.caption(field.label))
                    .child(if field.secret {
                        input.mask_toggle()
                    } else {
                        input
                    }),
            );
        }
        for (key, value) in &overlay.flags {
            let label = match *key {
                "voice" => "Salon vocal",
                "public" => "Accessible publiquement",
                "encrypted" => "Chiffrement de bout en bout",
                "library" => "Bibliothèque de l'espace",
                "secret" => "Masquer les votes jusqu'à la clôture",
                "unlimited" => "Conservation illimitée",
                _ => key,
            };
            body = body.child(
                self.button(
                    SharedString::from(format!("flag-{key}")),
                    format!("{} {label}", if *value { "☑" } else { "☐" }),
                    UiAction::Check(key),
                    cx,
                )
                .ghost()
                .selected(*value)
                .disabled(preview),
            );
        }
        if let OverlayKind::Form(kind) = &overlay.kind {
            let description = match kind {
                FormKind::AdminAccount(action) => Some(match *action {
                    "approve" => {
                        "Le compte sera réactivé et admis dans l'espace choisi et ses salons communs. Les salons privés conservent leurs invitations."
                    }
                    "deactivate" => {
                        "Le compte ne pourra plus se connecter. Confirme uniquement si tu souhaites désactiver ce compte sur le serveur."
                    }
                    "suspend" => "Le compte sera suspendu sur le serveur jusqu'à sa réactivation.",
                    "promote" => "Le compte recevra les droits d'administration du serveur.",
                    "demote" => {
                        "Le compte perdra ses droits dans le salon d'administration du serveur."
                    }
                    _ => "Le compte pourra de nouveau accéder au serveur.",
                }),
                FormKind::DeleteMessage | FormKind::DeleteBoardEntry => Some(
                    "Cette suppression sera publiée dans le salon et ne peut pas être annulée.",
                ),
                FormKind::LeaveRoom => Some(
                    "Tu quitteras ce salon. Un salon privé peut nécessiter une nouvelle invitation.",
                ),
                FormKind::RemoveDevice => Some(
                    "Les prochaines connexions de cet appareil demanderont une nouvelle authentification.",
                ),
                FormKind::RecoveryKey => Some(
                    "La clé actuelle sera remplacée. Conserve la nouvelle clé après sa création.",
                ),
                FormKind::UploadSound => Some(
                    "Choisis ensuite un fichier audio. Durée maximale : 20 secondes, taille maximale : 1 Mio.",
                ),
                FormKind::UploadMeme => {
                    Some("Choisis ensuite une vidéo ou un GIF pour la bibliothèque.")
                }
                FormKind::Recover => Some(
                    "La clé reste dans le moteur de chiffrement local. Elle n'est pas publiée dans les salons.",
                ),
                _ => None,
            };
            if let Some(description) = description {
                body = body.child(self.caption(description));
            }
        }
        if matches!(
            overlay.kind,
            OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
        ) && !preview
        {
            body = body.child(div().flex().flex_wrap().gap_2()
                .child(self.button("pick-import-file", "Choisir un fichier", UiAction::ImportStage("choose"), cx).disabled(overlay.request.is_some()))
                .child(self.button("inspect-import-url", "Analyser l'URL", UiAction::ImportStage("inspect-url"), cx).disabled(overlay.request.is_some())))
                .child(self.caption("Prépare un extrait de 20 secondes maximum pour un son, 15 secondes pour une vidéo. Tu pourras le lire avant de l'ajouter à la bibliothèque."));
        }
        if let Some(preview) = overlay.data.get("import_preview") {
            let mut fields = overlay.data["import_fields"].clone();
            fields["file"] = preview["file"].clone();
            fields["board"] = overlay.data["board"].clone();
            body = body
                .child(self.heading("Extrait préparé"))
                .child(self.button(
                    "listen-import",
                    "Préécouter / voir",
                    UiAction::LocalPreview(preview["file"].as_str().unwrap_or_default().into()),
                    cx,
                ))
                .child(
                    self.button(
                        "publish-import",
                        "Ajouter à la bibliothèque",
                        UiAction::Mutate(Mutation::PublishImport, String::new(), fields),
                        cx,
                    )
                    .primary()
                    .disabled(overlay.request.is_some()),
                )
                .child(self.button(
                    "change-import-range",
                    "Modifier l'extrait",
                    UiAction::ImportReset,
                    cx,
                ));
        } else if overlay.data["qr"] == true {
            let valid = overlay.data["expires_at"]
                .as_i64()
                .is_some_and(|expires| chrono::Utc::now().timestamp_millis() < expires);
            if valid {
                if let Some(image) = &self.login_qr {
                    body = body.child(
                        img(image.clone())
                            .w(px(300.))
                            .h(px(300.))
                            .object_fit(ObjectFit::Contain),
                    );
                }
                body = body.child(self.caption("Scanne ce code avec Sion sur ton téléphone. Ce code de connexion est personnel et expire dans quelques minutes."));
            } else {
                body = body
                    .child(self.caption("Le code a expiré."))
                    .child(self.button(
                        "renew-login-qr",
                        "Créer un nouveau code",
                        UiAction::Form(FormKind::LoginQr, String::new()),
                        cx,
                    ));
            }
        } else if let Some(preview) = overlay.data.get("conservation_preview") {
            body = body.child(self.heading("Aperçu avant application"))
                .child(self.caption(format!("{} messages et {} fichiers concernés · {} fichiers protégés", preview["messages"], preview["files"], preview["protectedFiles"])))
                .child(self.caption("Les éléments arrivés à expiration seront supprimés par le serveur. Cette opération est définitive."))
                .child(self.button("apply-conservation", "Confirmer et appliquer cette conservation", UiAction::Mutate(Mutation::ConservationSave, String::new(), json!({ "changes": overlay.data["changes"], "revision": preview["revision"] })), cx).primary().disabled(overlay.request.is_some()))
                .child(self.button("edit-conservation", "Modifier mes choix", UiAction::Form(FormKind::Conservation, overlay.room.clone()), cx));
        } else if let Some(key) = overlay.data["key"].as_str() {
            body = body.child(
                div()
                    .p_4()
                    .rounded_lg()
                    .bg(self.palette.card)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.heading("Conserve cette clé en lieu sûr"))
                    .child(div().font_family("monospace").child(key.to_owned()))
                    .child(self.button(
                        "copy-recovery-key",
                        "Copier la clé",
                        UiAction::Copy(key.into()),
                        cx,
                    )),
            );
        } else if let Some(path) = overlay.data["local_audio"].as_str() {
            body = div().flex().flex_col().gap_4().child(self.heading("Voix générée"))
                .child(self.button("listen-generated", "Écouter", UiAction::LocalPreview(path.into()), cx))
                .child(self.button("publish-generated", "Ajouter au soundboard", UiAction::Native("tts-publish", json!({ "local_audio": path, "label": overlay.data["label"], "model": overlay.data["model"], "board": self.board })), cx).primary());
        } else if let Some(reply) = overlay.data["reply"].as_str() {
            body = body.child(
                div()
                    .p_4()
                    .rounded_lg()
                    .bg(self.palette.card)
                    .child(reply.to_owned()),
            );
            if let Some(failures) = overlay.data["partial_failures"]
                .as_array()
                .filter(|failures| !failures.is_empty())
            {
                body = body.child(self.heading("Certains salons n'ont pas pu être rejoints"));
                for failure in failures {
                    body =
                        body.child(self.caption(failure.as_str().unwrap_or_default().to_owned()));
                }
            }
            if matches!(overlay.kind, OverlayKind::Form(FormKind::AdminAccount(_))) {
                body = body.child(self.button(
                    "back-to-admin",
                    "Retour aux comptes",
                    UiAction::Page(Page::Admin),
                    cx,
                ));
            }
        } else {
            body = body.child(
                div()
                    .flex()
                    .justify_end()
                    .gap_3()
                    .child(self.button("cancel-form", "Annuler", UiAction::Close, cx))
                    .child(
                        self.button(
                            "submit-form",
                            if matches!(overlay.kind, OverlayKind::Form(FormKind::Conservation)) {
                                "Voir l'aperçu"
                            } else {
                                if matches!(
                                    overlay.kind,
                                    OverlayKind::Form(FormKind::ImportSound | FormKind::ImportMeme)
                                ) {
                                    "Préparer l'extrait"
                                } else {
                                    "Confirmer"
                                }
                            },
                            UiAction::Submit,
                            cx,
                        )
                        .primary()
                        .disabled(
                            overlay.request.is_some()
                                || overlay.data.get("conservation").is_some_and(|retention| {
                                    retention["scope"]["editable"] != true
                                }),
                        ),
                    ),
            );
        }
        body.into_any_element()
    }

    fn render_page(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match page {
            Page::Profile
            | Page::Appearance
            | Page::Audio
            | Page::Camera
            | Page::Models
            | Page::Security
            | Page::Devices
            | Page::Ignored
            | Page::Shortcuts
            | Page::Notifications
            | Page::About => self.render_settings(page, window, cx),
            Page::Room | Page::Space => self.render_room_management(page == Page::Space, cx),
            Page::Discover | Page::People => self.render_directory(page == Page::People, cx),
            Page::Admin => self.render_admin(cx),
            Page::Emoji => self.render_emoji(cx),
            Page::Summary => {
                let summary = self
                    .overlay
                    .as_ref()
                    .and_then(|overlay| overlay.data["summary_text"].as_str())
                    .unwrap_or("Génération du compte-rendu…")
                    .to_owned();
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        TextView::markdown("local-summary", summary.clone(), window, cx)
                            .selectable(true),
                    )
                    .child(self.button(
                        "copy-summary",
                        "Copier le compte-rendu",
                        UiAction::Copy(summary),
                        cx,
                    ))
                    .into_any_element()
            }
        }
    }

    fn render_directory(&mut self, people: bool, cx: &mut Context<Self>) -> AnyElement {
        let data = self
            .overlay
            .as_ref()
            .map(|overlay| overlay.data.clone())
            .unwrap_or_default();
        let mut body = div().flex().flex_col().gap_3();
        if people {
            if let Some(input) = self
                .overlay
                .as_ref()
                .and_then(|overlay| overlay.fields.first())
                .map(|field| field.input.clone())
            {
                let term = input.read(cx).value().to_string();
                body = body.child(
                    div()
                        .flex()
                        .gap_3()
                        .child(div().flex_1().child(Input::new(&input)))
                        .child(
                            self.button(
                                "search-people",
                                "Rechercher",
                                UiAction::Query(Query::Directory, term),
                                cx,
                            )
                            .primary(),
                        ),
                );
            }
            body = body.child(self.button(
                "dm-by-id",
                "Écrire à un identifiant Matrix",
                UiAction::Form(FormKind::DirectMessage, String::new()),
                cx,
            ));
        } else {
            body = body.child(
                div()
                    .flex()
                    .gap_3()
                    .child(
                        self.button(
                            "join-by-id",
                            "Rejoindre par identifiant",
                            UiAction::Form(FormKind::JoinRoom, String::new()),
                            cx,
                        )
                        .primary(),
                    )
                    .child(self.button(
                        "directory-create-room",
                        "Créer un salon",
                        UiAction::Form(FormKind::CreateRoom, String::new()),
                        cx,
                    )),
            );
        }
        let entries = if people {
            data["utilisateurs"].as_array()
        } else {
            data.as_array()
        };
        if let Some(entries) = entries {
            if entries.is_empty() {
                body = body.child(self.caption("Aucun résultat."));
            }
            for (index, entry) in entries.iter().enumerate() {
                let id = entry[if people { "userId" } else { "room_id" }]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let name = entry[if people { "displayName" } else { "name" }]
                    .as_str()
                    .unwrap_or(&id)
                    .to_owned();
                let topic = entry["topic"].as_str().unwrap_or_default();
                body = body.child(
                    div()
                        .p_4()
                        .rounded(px(14.))
                        .bg(self.palette.card)
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(name)
                                .child(self.caption(if topic.is_empty() {
                                    id.clone()
                                } else {
                                    topic.into()
                                })),
                        )
                        .child(self.button(
                            SharedString::from(format!("directory-action-{index}")),
                            if people { "Écrire" } else { "Rejoindre" },
                            UiAction::Mutate(
                                if people {
                                    Mutation::DirectMessage
                                } else {
                                    Mutation::Join
                                },
                                id,
                                Value::Null,
                            ),
                            cx,
                        )),
                );
            }
        }
        body.into_any_element()
    }

    pub(super) fn render_room_management(
        &mut self,
        space: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = div().flex().flex_col().gap_4();
        if space {
            let current = self
                .preferences
                .active_space
                .as_ref()
                .and_then(|id| self.rooms.iter().find(|room| &room.id == id));
            if let Some(current) = current {
                body = body
                    .child(self.heading(current.name.clone()))
                    .child(self.caption(current.id.clone()));
                let data = self
                    .overlay
                    .as_ref()
                    .map(|overlay| overlay.data.clone())
                    .unwrap_or_default();
                if let Some(rooms) = data["rooms"].as_array() {
                    for (index, room) in rooms.iter().enumerate() {
                        let id = room["room_id"].as_str().unwrap_or_default().to_owned();
                        body = body.child(
                            div()
                                .p_3()
                                .rounded_lg()
                                .bg(self.palette.card)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(room["name"].as_str().unwrap_or(&id).to_owned())
                                .child(self.button(
                                    SharedString::from(format!("space-room-{index}")),
                                    "Rejoindre",
                                    UiAction::Mutate(Mutation::Join, id, Value::Null),
                                    cx,
                                )),
                        );
                    }
                }
            }
            body = body
                .child(
                    self.button(
                        "space-add-room",
                        "Créer un salon dans cet espace",
                        UiAction::Form(FormKind::CreateRoom, String::new()),
                        cx,
                    )
                    .primary(),
                )
                .child(self.button(
                    "space-attach-room",
                    "Ajouter un salon existant",
                    UiAction::Form(FormKind::SpaceAttach, String::new()),
                    cx,
                ))
                .child(self.button(
                    "space-detach-room",
                    "Retirer un salon de cet espace",
                    UiAction::Form(FormKind::SpaceDetach, String::new()),
                    cx,
                ))
                .child(self.button(
                    "space-rename",
                    "Renommer l'espace",
                    UiAction::Form(FormKind::SpaceRename, String::new()),
                    cx,
                ))
                .child(self.button(
                    "space-topic",
                    "Modifier la description",
                    UiAction::Form(FormKind::SpaceTopic, String::new()),
                    cx,
                ))
                .child(self.button(
                    "space-invite",
                    "Inviter une personne",
                    UiAction::Form(FormKind::SpaceInvite, String::new()),
                    cx,
                ))
                .child(self.button(
                    "space-link",
                    "Copier le lien d'invitation",
                    UiAction::Copy(format!(
                        "https://matrix.to/#/{}",
                        self.preferences.active_space.as_deref().unwrap_or_default()
                    )),
                    cx,
                ))
                .child(self.button(
                    "space-leave",
                    "Quitter l'espace",
                    UiAction::Form(FormKind::SpaceLeave, String::new()),
                    cx,
                ));
            if let Some(space) = &self.preferences.active_space {
                body = body.child(self.button(
                    "space-conservation",
                    "Conservation des messages et fichiers",
                    UiAction::Form(FormKind::Conservation, space.clone()),
                    cx,
                ));
            }
        } else if let Some(room) = self.active_room() {
            body = body
                .child(self.heading(room.name.clone()))
                .child(self.caption(room.id.clone()));
            if self.can_manage() {
                body = body
                    .child(self.button(
                        "rename-room",
                        "Renommer",
                        UiAction::Form(FormKind::Rename, String::new()),
                        cx,
                    ))
                    .child(self.button(
                        "room-topic",
                        "Modifier le sujet",
                        UiAction::Form(FormKind::Topic, String::new()),
                        cx,
                    ))
                    .child(self.button(
                        "room-public",
                        "Rendre public",
                        UiAction::Mutate(
                            Mutation::RoomAccess,
                            String::new(),
                            json!({ "public": true }),
                        ),
                        cx,
                    ))
                    .child(self.button(
                        "room-private",
                        "Accès sur invitation",
                        UiAction::Mutate(
                            Mutation::RoomAccess,
                            String::new(),
                            json!({ "public": false }),
                        ),
                        cx,
                    ));
                body = body.child(self.button(
                    "room-unban",
                    "Débannir une personne",
                    UiAction::Form(FormKind::Unban, String::new()),
                    cx,
                ));
            }
            body = body
                .child(self.button(
                    "invite-member",
                    "Inviter une personne",
                    UiAction::Form(FormKind::Invite, String::new()),
                    cx,
                ))
                .child(self.button(
                    "leave-room",
                    "Quitter ce salon",
                    UiAction::Form(FormKind::LeaveRoom, String::new()),
                    cx,
                ));
            body = body.child(self.button(
                "room-client-versions",
                "Afficher les versions des clients",
                UiAction::Query(Query::Versions, String::new()),
                cx,
            ));
            body = body.child(self.button(
                "room-conservation",
                "Conservation des messages et fichiers",
                UiAction::Form(FormKind::Conservation, room.id.clone()),
                cx,
            ));
            if let Some(versions) = self
                .overlay
                .as_ref()
                .and_then(|overlay| overlay.data.as_array())
            {
                for version in versions {
                    body = body.child(self.caption(format!(
                        "{} · {} · {}",
                        version["userId"].as_str().unwrap_or_default(),
                        version["version"].as_str().unwrap_or_default(),
                        version["os"].as_str().unwrap_or_default()
                    )));
                }
            }
        }
        body.into_any_element()
    }

    fn render_admin(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let data = self
            .overlay
            .as_ref()
            .map(|overlay| overlay.data.clone())
            .unwrap_or_default();
        let admins = data["admins"].as_array();
        let authorized = admins.is_some_and(|admins| {
            admins
                .iter()
                .any(|admin| admin.as_str() == Some(self.user_id()))
        });
        let mut body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.heading("Administration du serveur"));
        if authorized {
            body = body.child(
                self.button(
                    "admin-command",
                    "Exécuter une commande d'administration",
                    UiAction::Form(FormKind::AdminCommand, String::new()),
                    cx,
                )
                .primary(),
            );
            if let Some(room) = data["admin_room"].as_str() {
                body = body.child(self.button(
                    "open-admin-room",
                    "Ouvrir le salon d'administration",
                    UiAction::Room(room.into()),
                    cx,
                ));
            }
            body = body
                .child(self.button(
                    "admin-accounts",
                    "Comptes et admissions",
                    UiAction::Query(Query::AdminAccounts, String::new()),
                    cx,
                ))
                .child(self.button(
                    "admin-stats",
                    "Statistiques du serveur",
                    UiAction::Query(Query::AdminStats, String::new()),
                    cx,
                ))
                .child(self.button(
                    "admin-tokens",
                    "Lister les jetons d'inscription",
                    UiAction::Mutate(
                        Mutation::AdminCommand,
                        String::new(),
                        json!({ "command": "!admin token list" }),
                    ),
                    cx,
                ))
                .child(self.button(
                    "admin-users",
                    "Lister les comptes",
                    UiAction::Mutate(
                        Mutation::AdminCommand,
                        String::new(),
                        json!({ "command": "!admin users list-users" }),
                    ),
                    cx,
                ));
            if let Some(reply) = data["reply"].as_str() {
                body = body.child(
                    div()
                        .p_4()
                        .rounded_lg()
                        .bg(self.palette.card)
                        .child(reply.to_owned()),
                );
            }
            if let Some(error) = data["admission_error"].as_str() {
                body = body.child(self.caption(error.to_owned()));
            }
            if let Some(accounts) = data["accounts"].as_array() {
                let scope = self
                    .preferences
                    .active_space
                    .as_ref()
                    .and_then(|id| self.rooms.iter().find(|room| &room.id == id))
                    .map(|room| room.name.as_str())
                    .unwrap_or("aucun espace choisi");
                body = body.child(self.heading(format!("Comptes · {scope}")));
                for account in accounts {
                    let user = account["id"].as_str().unwrap_or_default();
                    let own = user == self.user_id();
                    let inactive = account["inactive"] == true;
                    let status = if inactive {
                        "Désactivé"
                    } else if account["suspended"] == true {
                        "Suspendu"
                    } else if account["isolated"] == true {
                        "À admettre dans cet espace"
                    } else if account["admin"] == true {
                        "Administrateur du serveur"
                    } else {
                        "Compte actif"
                    };
                    let mut controls = div().flex().flex_wrap().gap_2();
                    if !own && !inactive {
                        let actions = [
                            ("approve", "Admettre"),
                            (
                                if account["suspended"] == true {
                                    "resume"
                                } else {
                                    "suspend"
                                },
                                if account["suspended"] == true {
                                    "Réactiver"
                                } else {
                                    "Suspendre"
                                },
                            ),
                            (
                                if account["admin"] == true {
                                    "demote"
                                } else {
                                    "promote"
                                },
                                if account["admin"] == true {
                                    "Retirer les droits"
                                } else {
                                    "Administrateur"
                                },
                            ),
                            ("deactivate", "Désactiver"),
                        ];
                        for (action, label) in actions {
                            controls = controls.child(
                                self.button(
                                    SharedString::from(format!("account-{user}-{action}")),
                                    label,
                                    UiAction::Form(FormKind::AdminAccount(action), user.into()),
                                    cx,
                                )
                                .ghost(),
                            );
                        }
                    }
                    body = body.child(
                        div()
                            .p_3()
                            .rounded_lg()
                            .bg(self.palette.card)
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(user.to_owned())
                            .child(self.caption(status))
                            .child(controls),
                    );
                }
                body = body.child(self.button(
                    "account-manual",
                    "Autre compte…",
                    UiAction::Form(FormKind::AdminAccount("approve"), String::new()),
                    cx,
                ));
            }
            if data["version"].is_object() {
                body = body.child(self.caption(format!(
                    "{} {} · {} comptes locaux",
                    data["version"]["name"].as_str().unwrap_or_default(),
                    data["version"]["version"].as_str().unwrap_or_default(),
                    data["users"]["count"]
                )));
            }
        } else {
            body = body.child(self.caption(
                "L'accès à l'administration dépend des droits de ton compte sur le serveur.",
            ));
        }
        body.into_any_element()
    }
}
