//! Explicit development fixtures for exercising the real GPUI views. This
//! module is absent from release builds and never opens a Matrix session.
use super::*;

const PREVIEW_ACCOUNT_BANNER: &str = "mxc://sion.test/preview-account-banner";

impl SionApp {
    pub fn preview(&mut self, scenario: &str, window: &mut Window, cx: &mut Context<Self>) {
        // README captures: a parity fixture for the structure, then the
        // showcase data on top (see `showcase_preview.rs`).
        let showcase = scenario.strip_prefix("showcase-").map(str::to_owned);
        let scenario = match showcase.as_deref() {
            Some(kind) => super::showcase_preview::showcase_base(kind),
            None => scenario,
        };
        self.preview_mode = true;
        // `showcase-<kind>-en`: English interface before the base fixture
        // builds its views, so every label is translated.
        if showcase.as_deref().is_some_and(|kind| kind.ends_with("-en")) {
            self.preferences.language = "en".into();
            self.refresh_language(window, cx);
        }
        // Les fixtures ont un historique daté : tout compter comme non lu
        // montre les pastilles dans les captures, sinon rien n'est récent.
        self.started_at = 0;
        self.preview_label = !scenario.starts_with("parity-");
        if scenario == "parity-admin-error-banner" {
            // Message synthétique volontairement long : il exerce le retour à
            // la ligne et la hauteur bornée du bandeau, sans donnée privée.
            self.set_error(
                "La synchronisation avec le serveur a échoué : la réponse reçue \
                 est incomplète. Vérifiez votre connexion puis réessayez. Les \
                 messages déjà envoyés restent dans le fil et aucune pièce \
                 jointe n'a été supprimée. "
                    .repeat(6),
            );
            // Réinjection contrôlée par le harnais, sans passer par une
            // réponse réseau : le bandeau doit pouvoir être testé plusieurs
            // fois dans la même session (fermeture, clic extérieur, etc.).
            let command = self.backend.directory.join("preview-error-command.json");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let Ok(bytes) = std::fs::read(&command) else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                        continue;
                    };
                    let _ = std::fs::remove_file(&command);
                    let message = value["message"].as_str().map(str::to_owned);
                    let dismiss_ms = value["dismiss_ms"].as_u64();
                    if view
                        .update_in(cx, move |this, _window, cx| {
                            this.error_dismiss_ms = dismiss_ms;
                            match message {
                                Some(message) => this.set_error(message),
                                None => this.dismiss_error(),
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        if scenario.starts_with("parity-admin-") {
            let command = self.backend.directory.join("preview-admin-command.json");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let Ok(bytes) = std::fs::read(&command) else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                        continue;
                    };
                    let _ = std::fs::remove_file(&command);
                    if view
                        .update_in(cx, |this, window, cx| {
                            this.preview_admin_command(value, window, cx);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        if scenario == "parity-atlas-stall" {
            let trigger = self.backend.directory.join("preview-atlas-trigger");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let trigger = trigger.clone();
                    if view
                        .update_in(cx, |this, window, cx| {
                            if trigger.exists() {
                                let _ = std::fs::remove_file(trigger);
                                this.preview_atlas_stall(window, cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        // Les scénarios d'administration ouvrent aussi la fenêtre d'un
        // espace (« Pas encore de compte ? » des invitations).
        if scenario.starts_with("parity-spaces") || scenario.starts_with("parity-admin-") {
            let command = self.backend.directory.join("preview-spaces-command.json");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let Ok(bytes) = std::fs::read(&command) else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                        continue;
                    };
                    let _ = std::fs::remove_file(&command);
                    if view
                        .update_in(cx, |this, window, cx| {
                            this.preview_spaces_command(value, window, cx);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        // Modale « Ajouter un Espace » : commandes du harnais (position du
        // rail, réouverture, erreurs injectées) sans toucher au compte réel.
        if scenario.starts_with("parity-add-space") {
            let command = self
                .backend
                .directory
                .join("preview-add-space-command.json");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let Ok(bytes) = std::fs::read(&command) else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                        continue;
                    };
                    let _ = std::fs::remove_file(&command);
                    if view
                        .update_in(cx, |this, window, cx| {
                            this.preview_add_space_command(value, window, cx);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        // Paramètres d'un salon : le vérificateur pilote la fenêtre par ce
        // fichier quand un clic X n'atteint pas son contrôle.
        if scenario.starts_with("parity-room") {
            let command = self.backend.directory.join("preview-room-command.json");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let Ok(bytes) = std::fs::read(&command) else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                        continue;
                    };
                    let _ = std::fs::remove_file(&command);
                    if view
                        .update_in(cx, |this, window, cx| {
                            this.preview_room_command(value, window, cx);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        // Sons du fil : le vérificateur ouvre la fenêtre du lecteur sur un
        // fichier local et change de salon par ce fichier.
        if scenario == "parity-chat-audio" {
            let command = self.backend.directory.join("preview-audio-command.json");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let Ok(bytes) = std::fs::read(&command) else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                        continue;
                    };
                    let _ = std::fs::remove_file(&command);
                    if view
                        .update_in(cx, |this, window, cx| {
                            match value["action"].as_str().unwrap_or_default() {
                                "popup" => {
                                    let path = this
                                        .backend
                                        .directory
                                        .join(value["file"].as_str().unwrap_or_default());
                                    this.act(UiAction::LocalPreview(path), window, cx);
                                }
                                "room" => this.act(
                                    UiAction::Room(
                                        value["room"].as_str().unwrap_or_default().into(),
                                    ),
                                    window,
                                    cx,
                                ),
                                _ => panic!("commande de son inconnue"),
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        if scenario == "parity-inline-video" {
            let command = self.backend.directory.join("preview-inline-command.json");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    if !command.exists() {
                        continue;
                    }
                    let value: Value =
                        serde_json::from_slice(&std::fs::read(&command).unwrap()).unwrap();
                    let _ = std::fs::remove_file(&command);
                    if view
                        .update_in(cx, |this, window, cx| {
                            match value["action"].as_str().unwrap_or_default() {
                                "wide-sidebar" => this.preferences.layout.sidebar_width = 420.,
                                "restore-sidebar" => this.preferences.layout.sidebar_width = 260.,
                                "error" | "pending" => {
                                    let url = if value["action"] == "error" {
                                        "mxc://sion.test/inline-failure"
                                    } else {
                                        "mxc://sion.test/inline-pending"
                                    };
                                    this.act(
                                        UiAction::InlinePlay {
                                            room: "!preview-0:sion.test".into(),
                                            event: "$inline-48".into(),
                                            attachment: "inline-file".into(),
                                            url: url.into(),
                                            name: "fixture.mkv".into(),
                                            audio: false,
                                        },
                                        window,
                                        cx,
                                    );
                                    if let Some(p) = &this.inline {
                                        std::fs::write(
                                            this.backend
                                                .directory
                                                .join("preview-inline-request.json"),
                                            json!({"request":p.request}).to_string(),
                                        )
                                        .unwrap();
                                    }
                                }
                                "late-player" => {
                                    let path = this.backend.directory.join("inline-fixture.mkv");
                                    let report =
                                        this.backend.directory.join("preview-inline-stale.json");
                                    let request = value["request"].as_u64().unwrap();
                                    let tx = this.backend.events.clone();
                                    this.backend.runtime.spawn_blocking(move || {
                                        let player = crate::media::Player::open_with_state(
                                            path,
                                            0,
                                            1.,
                                            true,
                                            tx.clone(),
                                        )
                                        .unwrap();
                                        let weak = Arc::downgrade(&player);
                                        tx.send_blocking(Event::PlayerOpened { request, player })
                                            .unwrap();
                                        let deadline = Instant::now() + Duration::from_secs(2);
                                        while weak.upgrade().is_some() && Instant::now() < deadline
                                        {
                                            std::thread::sleep(Duration::from_millis(10));
                                        }
                                        std::fs::write(
                                            report,
                                            json!({"released":weak.upgrade().is_none()})
                                                .to_string(),
                                        )
                                        .unwrap();
                                    });
                                }
                                "late" => this.receive(
                                    Event::OpenFile {
                                        request: value["request"].as_u64().unwrap(),
                                        path: this.backend.directory.join("inline-fixture.mkv"),
                                        name: "late.mkv".into(),
                                    },
                                    window,
                                    cx,
                                ),
                                "decode-error" => {
                                    if let Some(id) = this
                                        .inline
                                        .as_ref()
                                        .and_then(|p| p.player.as_ref())
                                        .map(|p| p.id)
                                    {
                                        this.receive(
                                            Event::PlayerFailed {
                                                id,
                                                message: t("chat.videoPlayFailed").into(),
                                            },
                                            window,
                                            cx,
                                        );
                                    }
                                }
                                "redact" => {
                                    let mut timeline =
                                        this.timelines["!preview-0:sion.test"].clone();
                                    timeline
                                        .messages
                                        .iter_mut()
                                        .find(|m| m.event_id == "$inline-48")
                                        .unwrap()
                                        .attachments = None;
                                    this.receive(Event::Timeline(timeline), window, cx);
                                }
                                _ => panic!("unknown local inline fixture command"),
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        if matches!(
            scenario,
            "parity-account" | "parity-account-en" | "parity-onboarding" | "parity-onboarding-en"
        ) {
            let command = self.backend.directory.join("preview-account-command.json");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let Ok(bytes) = std::fs::read(&command) else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                        continue;
                    };
                    let _ = std::fs::remove_file(&command);
                    if view
                        .update_in(cx, |this, window, cx| {
                            this.preview_account_command(&value, window, cx);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        // Badges de son : le vérificateur peut les éteindre (disparition et
        // retour de l'anneau vert) ou en rallumer un sans relancer la fenêtre.
        if scenario.starts_with("parity-voice-badges") || scenario.starts_with("parity-transcript") {
            let command = self.backend.directory.join("preview-voice-command.json");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let Ok(bytes) = std::fs::read(&command) else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                        continue;
                    };
                    let _ = std::fs::remove_file(&command);
                    if view
                        .update_in(cx, |this, window, cx| {
                            this.preview_voice_command(&value, window, cx);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        // Réponses fabriquées de l'historique de transcription : même
        // `Event::TranscriptHistory` que le backend, sans serveur ni micro.
        if scenario.starts_with("parity-transcript") {
            let command = self
                .backend
                .directory
                .join("preview-transcript-command.json");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let Ok(bytes) = std::fs::read(&command) else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                        continue;
                    };
                    let _ = std::fs::remove_file(&command);
                    if view
                        .update_in(cx, |this, window, cx| {
                            this.preview_transcript_command(&value, window, cx);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        if scenario == "parity-cropper-en" {
            self.preferences.language = "en".into();
            crate::i18n::apply("en");
        }
        eprintln!("sion-preview-profile: {}", self.backend.directory.display());
        if scenario == "login" || scenario == "login-en" {
            if scenario == "login-en" {
                self.preferences.language = "en".into();
                self.refresh_language(window, cx);
            }
            self.restoring = false;
            return;
        }
        // Lancement avec une session enregistrée, figé pendant sa reprise.
        if scenario == "session-opening" {
            self.restoring = true;
            self.saved_session = true;
            return;
        }
        self.connection = EtatConnexion::Connecte {
            utilisateur: "@apercu:sion.test".into(),
            appareil: "APERCU".into(),
            navigateur: scenario == "account-browser",
        };
        self.restoring = false;
        self.profile_name = Some("Aperçu".into());
        let mut rooms = vec![];
        for (index, name, vocal) in [
            (0, "Général", false),
            (1, "Annonces", false),
            (2, "Développement", false),
            (3, "Le salon", true),
            (4, "Jeux et détente", true),
        ] {
            rooms.push(Salon {
                id: format!("!preview-{index}:sion.test"),
                name: name.into(),
                topic: Some(
                    if index == 0 {
                        "Bienvenue dans notre espace de discussion"
                    } else {
                        ""
                    }
                    .into(),
                ),
                icon: None,
                has_voice: vocal,
                voice_users: vec![],
                created_at: index as i64,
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
            });
        }
        let room = rooms[0].id.clone();
        let space = Salon {
            id: "!preview-space:sion.test".into(),
            name: "La communauté".into(),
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
            is_space: true,
            space_children: rooms.iter().map(|room| room.id.clone()).collect(),
            common_room_ids: vec![],
            membership: "join".into(),
            board_room_id: None,
            is_transcript: false,
            transcript_parent: None,
            knock_requests: 0,
            invited_by: None,
        };
        rooms.push(space);
        self.rooms = rooms;
        if scenario.starts_with("parity-admin-") {
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
            let mut admin = self.rooms[0].clone();
            admin.id = "!preview-admin:sion.test".into();
            admin.name = "Administration Continuwuity".into();
            admin.is_dm = true;
            self.rooms.push(admin);
            let mut other_space = self.rooms.iter().find(|r| r.is_space).unwrap().clone();
            other_space.id = "!preview-secondary:sion.test".into();
            other_space.name = "Autre espace".into();
            other_space.space_children.clear();
            self.rooms.push(other_space);
            self.server_navigation = Some(sion_matrix::NavigationAdministration {
                utilisateur: "@apercu:sion.test".into(),
                appareil: "APERCU".into(),
                salon: Some("!preview-admin:sion.test".into()),
                administrateur: scenario != "parity-admin-member",
            });
            self.admin.preview_count = if scenario.contains("large") { 1512 } else { 8 };
            let mut dm = self.rooms[1].clone();
            dm.id = "!preview-dm:sion.test".into();
            dm.name = "Conversation privée".into();
            dm.is_dm = true;
            dm.has_voice = false;
            self.rooms.push(dm);
        }
        self.preferences.active_room = Some(room.clone());
        self.preferences.active_space = Some("!preview-space:sion.test".into());
        let timestamp = 1793952000000i64;
        let mut messages = vec![];
        for (index, user, text) in [
            (
                0,
                "Camille",
                "Bonjour tout le monde 👋\n\nQui est disponible ce soir ?",
            ),
            (
                1,
                "Alex",
                "Salut ! Je serai là vers 20 h.\nOn se retrouve dans **Le salon** ?",
            ),
            (
                2,
                "Aperçu",
                "Parfait, ça me va. J'ai aussi ajouté quelques sons à la bibliothèque. 🎵",
            ),
            (
                3,
                "Camille",
                "Super ! On pourra regarder les nouveautés ensemble.",
            ),
            (
                4,
                "Alex",
                "```rust\nfn main() {\n    println!(\"Bienvenue sur Sion\");\n}\n```",
            ),
        ] {
            messages.push(Message {
                id: format!("preview-{index}"),
                event_id: format!("$preview-{index}"),
                transaction_id: None,
                sender_id: if user == "Aperçu" {
                    "@apercu:sion.test".into()
                } else {
                    format!("@{}:sion.test", user.to_lowercase())
                },
                user: user.into(),
                role: "member",
                avatar_url: None,
                ts: timestamp + index * 120000,
                text: text.into(),
                formatted_body: None,
                msgtype: Some("m.text".into()),
                attachments: None,
                edited: None,
                reply_to: None,
                reactions: None,
                poll: None,
                thread: None,
                thread_summary: None,
            });
        }
        self.timelines.insert(
            room.clone(),
            FilSalon {
                salon: room.clone(),
                messages,
                a_plus: true,
                epingles: vec![],
            },
        );
        // Profilage du glisser : un fil de taille réaliste sans toucher aux
        // fixtures par défaut. `SION_PREVIEW_CHAT_MESSAGES=400` ajoute 400
        // messages au salon actif (aucun effet si la variable est absente).
        if let Ok(count) = std::env::var("SION_PREVIEW_CHAT_MESSAGES") {
            if let Ok(count) = count.parse::<usize>() {
                if let Some(timeline) = self.timelines.get_mut(&room) {
                    let template = timeline.messages.last().unwrap().clone();
                    let base = template.ts;
                    for index in 0..count {
                        let mut message = template.clone();
                        let own = index % 4 == 0;
                        message.id = format!("preview-bulk-{index}");
                        message.event_id = format!("$preview-bulk-{index}");
                        message.sender_id = if own {
                            "@apercu:sion.test".into()
                        } else {
                            "@camille:sion.test".into()
                        };
                        message.user = if own { "Aperçu".into() } else { "Camille".into() };
                        message.text = format!(
                            "Message {index} de la conversation : un texte assez long pour occuper deux lignes dans le fil."
                        );
                        message.formatted_body = None;
                        message.msgtype = Some("m.text".into());
                        message.ts = base + (index as i64 + 1) * 30_000;
                        timeline.messages.push(message);
                    }
                }
            }
        }
        // Un salon non ouvert avec deux messages reçus : exerce la pastille de
        // non-lus et son agrégation par espace, sans toucher au salon actif.
        // Centre de téléchargements ouvert : mise à jour proposée et un
        // exemple de chaque état (downloads.rs), données fictives.
        // Bulle d'annonce d'une version bêta, panneau fermé (update_banner.rs) ;
        // `-left`, `-top`, `-right` et `-bottom` déplacent la barre des espaces.
        if let Some(variant) = scenario.strip_prefix("update-announce") {
            if variant == "-en" {
                self.preferences.language = "en".into();
                self.refresh_language(window, cx);
            }
            if let Some(position) = ["left", "top", "right", "bottom"]
                .into_iter()
                .find(|position| variant == format!("-{position}"))
            {
                self.preferences.layout.navigation_position = position.into();
            }
            self.update.info = Some(crate::updater::UpdateInfo {
                version: "2.1.0-beta.4".into(),
                channel: "beta",
                package_name: "Sion_Client-2.1.0-beta.4-x86_64.AppImage".into(),
                package_url: String::new(),
                package_size: 98_000_000,
                signature_url: String::new(),
                release_url: String::new(),
                notes: "## Nouveautés\n\n- Bulle d'annonce des mises à jour".into(),
            });
        }
        if scenario == "downloads" || scenario == "downloads-en" {
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                self.refresh_language(window, cx);
            }
            self.update.info = Some(crate::updater::UpdateInfo {
                version: "2.1.0-beta.4".into(),
                channel: "beta",
                package_name: "Sion_Client-2.1.0-beta.4-x86_64.AppImage".into(),
                package_url: String::new(),
                package_size: 98_000_000,
                signature_url: String::new(),
                release_url: String::new(),
                notes: String::new(),
            });
            self.downloads =
                super::downloads::Downloads::preview(&self.backend.directory.join("downloads"));
            self.downloads.open = true;
        }
        if scenario == "workspace" {
            if let Some(other) = self
                .rooms
                .iter()
                .find(|candidate| !candidate.is_space && !candidate.is_dm && candidate.id != room)
                .map(|candidate| candidate.id.clone())
            {
                let mut pending = self.timelines[&room].messages.clone();
                pending.truncate(2);
                for message in &mut pending {
                    message.id = format!("{}-non-lu", message.id);
                    message.event_id = format!("{}-non-lu", message.event_id);
                    message.sender_id = "@autre:sion.test".into();
                }
                self.timelines.insert(
                    other.clone(),
                    FilSalon {
                        salon: other,
                        messages: pending,
                        a_plus: false,
                        epingles: vec![],
                    },
                );
            }
        }
        // Capture du 17/11 : « Le Noobistant » affichait 4 alors qu'aucun salon
        // visible n'avait de pastille ; les 4 venaient du Soundboard, un
        // `m.space.child` caché du rail. `parity-unread-space-visible` ajoute
        // deux non-lus dans un salon visible : la pastille d'espace vaut alors
        // 2, la somme des pastilles affichées, et non 4 + 2.
        if scenario == "parity-unread-space" || scenario == "parity-unread-space-visible" {
            let template = self.timelines[&room].messages.last().unwrap().clone();
            let base = template.ts;
            // Mes deux derniers messages dans le salon actif.
            let mut messages = self.timelines[&room].messages.clone();
            for (index, decalage) in [(0, 600_000), (1, 900_000)] {
                let mut message = template.clone();
                message.id = format!("preview-mine-{index}");
                message.event_id = format!("$preview-mine-{index}");
                message.sender_id = "@apercu:sion.test".into();
                message.user = "Aperçu".into();
                message.ts = base + decalage;
                messages.push(message);
            }
            let dernier = messages.last().unwrap().ts;
            self.timelines.insert(
                room.clone(),
                FilSalon {
                    salon: room.clone(),
                    messages,
                    a_plus: true,
                    epingles: vec![],
                },
            );
            self.preferences.read_markers.insert(room.clone(), dernier);
            self.preferences.last_seen_at = dernier;
            // Le Soundboard, enfant de l'espace mais absent du rail.
            let mut soundboard = self.rooms[1].clone();
            soundboard.id = "!preview-soundboard:sion.test".into();
            soundboard.name = "Soundboard".into();
            soundboard.is_soundboard = true;
            soundboard.has_voice = false;
            if let Some(space) = self.rooms.iter_mut().find(|candidate| candidate.is_space) {
                space.space_children.push(soundboard.id.clone());
            }
            let mut recus = vec![];
            for index in 0..4 {
                let mut message = template.clone();
                message.id = format!("preview-soundboard-{index}");
                message.event_id = format!("$preview-soundboard-{index}");
                message.sender_id = "@picsou:sion.test".into();
                message.user = "Picsou".into();
                message.ts = dernier + 100_000 + index * 60_000;
                recus.push(message);
            }
            let soundboard_id = soundboard.id.clone();
            self.timelines.insert(
                soundboard_id.clone(),
                FilSalon {
                    salon: soundboard_id,
                    messages: recus,
                    a_plus: false,
                    epingles: vec![],
                },
            );
            self.rooms.push(soundboard);
            if scenario == "parity-unread-space-visible" {
                let autre = "!preview-1:sion.test".to_string();
                let mut recus = vec![];
                for index in 0..2 {
                    let mut message = template.clone();
                    message.id = format!("preview-visible-{index}");
                    message.event_id = format!("$preview-visible-{index}");
                    message.sender_id = "@camille:sion.test".into();
                    message.user = "Camille".into();
                    message.ts = dernier + 100_000 + index * 60_000;
                    recus.push(message);
                }
                self.preferences.read_markers.insert(autre.clone(), dernier);
                self.timelines.insert(
                    autre.clone(),
                    FilSalon {
                        salon: autre,
                        messages: recus,
                        a_plus: false,
                        epingles: vec![],
                    },
                );
            }
        }
        // Accueil : deux salons rangés dans aucun Espace, dont un avec deux
        // non-lus. La maison apparaît avant le bouton MP, avec sa pastille,
        // et liste ces deux salons-là seulement. Données fictives.
        if scenario == "parity-home" {
            let template = self.timelines[&room].messages.last().unwrap().clone();
            let dernier = template.ts;
            self.preferences.last_seen_at = dernier;
            for (id, name, count) in [
                ("!preview-home-jardin:sion.test", "Projet jardin", 2),
                ("!preview-home-matrix:sion.test", "Matrix FR", 0),
            ] {
                let mut libre = self.rooms[1].clone();
                libre.id = id.into();
                libre.name = name.into();
                libre.topic = None;
                libre.has_voice = false;
                let recus = (0..count)
                    .map(|index| {
                        let mut message = template.clone();
                        message.id = format!("preview-home-{index}");
                        message.event_id = format!("$preview-home-{index}");
                        message.sender_id = "@camille:sion.test".into();
                        message.user = "Camille".into();
                        message.ts = dernier + 100_000 + index * 60_000;
                        message
                    })
                    .collect();
                self.preferences.read_markers.insert(id.into(), dernier);
                self.timelines.insert(
                    id.into(),
                    FilSalon {
                        salon: id.into(),
                        messages: recus,
                        a_plus: false,
                        epingles: vec![],
                    },
                );
                self.rooms.push(libre);
            }
        }
        // Rail des messages personnels : quatre MP sans logo ni avatar — les
        // initiales colorées doivent se distinguer —, un MP dont l'avatar du
        // correspondant est une image locale, et un MP à logo explicite qui
        // prime sur cet avatar. Aucun profil ni compte réel n'est lu.
        if scenario.starts_with("parity-dm-avatars") {
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
            // Le scénario démarre sur l'espace : le vérificateur ouvre les MP
            // par le vrai bouton « Messages personnels ».
            self.preferences.panels.clear();
            // Les PNG passent par le vrai chargement local (`watch_image` →
            // `request_sized_image` → `media::decode_image`) : les déposer dans
            // `cache/imports` est la seule forme que `import_path` accepte. Ne
            // pas préremplir `self.images` : ce raccourci sautait la conversion
            // RGBA→BGRA de `decode_image` et peignait les canaux R/B inversés.
            let dossier = self.backend.directory.join("cache/imports");
            std::fs::create_dir_all(&dossier).unwrap();
            let mut fichiers = Vec::new();
            for (nom, couleur) in [("dm-avatar-preview.png", [46u8, 160, 84]), ("dm-logo-preview.png", [196, 54, 148])] {
                let chemin = dossier.join(nom);
                let png = image::RgbaImage::from_fn(64, 64, |_, _| {
                    image::Rgba([couleur[0], couleur[1], couleur[2], 255])
                });
                png.save(&chemin).unwrap();
                fichiers.push(chemin.to_string_lossy().into_owned());
            }
            let mut ajouter = |index: usize, nom: &str, user: &str, logo: Option<&str>, avatar: Option<&str>| {
                let mut mp = self.rooms[0].clone();
                mp.id = format!("!preview-dm-{index}:sion.test");
                mp.name = nom.into();
                mp.icon = logo.map(str::to_owned);
                mp.has_voice = false;
                mp.voice_users.clear();
                mp.created_at = index as i64;
                mp.last_activity = index as i64;
                mp.is_dm = true;
                mp.dm_user_id = Some(user.into());
                mp.dm_avatar_url = avatar.map(str::to_owned);
                mp.is_soundboard = false;
                mp.is_space = false;
                mp.space_children.clear();
                mp.common_room_ids.clear();
                self.rooms.push(mp);
            };
            for (index, (nom, user)) in [
                ("Alice Martin", "@alice:sion.test"),
                ("Bruno", "@bruno:sion.test"),
                ("Chloé", "@chloe:sion.test"),
                ("David", "@david:sion.test"),
            ]
            .into_iter()
            .enumerate()
            {
                ajouter(index, nom, user, None, None);
            }
            ajouter(4, "Camille", "@camille:sion.test", None, Some(&fichiers[0]));
            ajouter(5, "Eve logo", "@eve:sion.test", Some(&fichiers[1]), Some(&fichiers[0]));
        }
        if scenario == "parity-chat-overflow" {
            let template = self.timelines[&room].messages[0].clone();
            let samples = [
                "Un message court pour repérer la séparation.",
                "Un message assez long avec plusieurs phrases pour vérifier le retour à la ligne dans une bulle. ",
                "Premier paragraphe sur plusieurs lignes.\n\nDeuxième paragraphe avec **du gras** et un lien [Sion](https://sion.test).\n\nTroisième paragraphe : fin du message.",
                "Une liste :\n\n- Première entrée assez longue pour être affichée sur plusieurs lignes dans une petite fenêtre.\n- Deuxième entrée.\n- Troisième entrée.\n\nUn paragraphe après la liste.",
                "```rust\nfn main() {\n    println!(\"Un extrait à plusieurs lignes\");\n}\n```\n\nUn paragraphe après le code.",
            ];
            self.timelines.get_mut(&room).unwrap().messages = (0..20)
                .map(|i| {
                    let mut message = template.clone();
                    message.id = format!("overflow-{i}");
                    message.event_id = format!("$overflow-{i}");
                    message.sender_id = if (i / 2) % 2 == 0 {
                        "@camille:sion.test"
                    } else {
                        "@apercu:sion.test"
                    }
                    .into();
                    message.user = if (i / 2) % 2 == 0 {
                        "Camille"
                    } else {
                        "Aperçu"
                    }
                    .into();
                    message.ts += i * 120_000;
                    message.text = if i % 5 == 1 {
                        samples[1].repeat(14)
                    } else {
                        samples[i as usize % 5].into()
                    };
                    message
                })
                .collect();
        }
        // Une suite de trois messages de moi (dont un avec aperçu de lien),
        // puis deux messages de Camille : l'avatar et le nom ne doivent
        // apparaître qu'au premier message de chaque suite.
        if scenario == "parity-chat-grouping" {
            self.notice = None;
            self.preferences.panels.clear();
            self.preferences.link_previews = true;
            self.preferences.preview_source = crate::links::PreviewSourceSetting::ServerThenClient;
            let url = std::env::var("SION_PREVIEW_LINK_URL")
                .unwrap_or_else(|_| "https://example.org/apercu".into());
            let template = self.timelines[&room].messages[0].clone();
            let suite = |index: usize, sender: &str, name: &str, text: String| {
                let mut message = template.clone();
                message.id = format!("grouping-{index}");
                message.event_id = format!("$grouping-{index}");
                message.transaction_id = None;
                message.sender_id = sender.into();
                message.user = name.into();
                message.ts = template.ts + index as i64 * 60_000;
                message.text = text;
                message.formatted_body = None;
                message.attachments = None;
                message.edited = None;
                message.reply_to = None;
                message.reactions = None;
                message.poll = None;
                message
            };
            self.timelines.get_mut(&room).unwrap().messages = vec![
                suite(
                    0,
                    "@apercu:sion.test",
                    "Aperçu",
                    "Premier message de ma suite.".into(),
                ),
                suite(
                    1,
                    "@apercu:sion.test",
                    "Aperçu",
                    format!("Un lien à prévisualiser : {url}"),
                ),
                suite(
                    2,
                    "@apercu:sion.test",
                    "Aperçu",
                    "Troisième message de ma suite.".into(),
                ),
                suite(
                    3,
                    "@camille:sion.test",
                    "Camille",
                    "Une réponse de Camille.".into(),
                ),
                suite(
                    4,
                    "@camille:sion.test",
                    "Camille",
                    "Et un second message de Camille.".into(),
                ),
            ];
        }
        // Fils de discussion, mode Conversation : un fil de quatre réponses
        // (deux replis `is_falling_back`, une vraie réponse à Lou, la
        // dernière d'Alex), un message ordinaire au milieu, et une réponse
        // dont le départ n'est pas chargé. Données fictives.
        // `parity-threads-separate` : mêmes messages en affichage « Fils à
        // part » (réponses retirées du salon, résumé sous le départ).
        if matches!(
            scenario,
            "parity-threads"
                | "parity-threads-en"
                | "parity-threads-separate"
                | "parity-threads-dive"
                | "parity-threads-compact"
        ) {
            self.notice = None;
            self.preferences.panels.clear();
            self.preferences.threads_view = if scenario.ends_with("-separate")
                || scenario.ends_with("-dive")
                || scenario.ends_with("-compact")
            {
                "separate".into()
            } else {
                "conversation".into()
            };
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
            let me = self.user_id().to_owned();
            let template = self.timelines[&room].messages[0].clone();
            let suite = |index: usize, sender: &str, name: &str, text: &str| {
                let mut message = template.clone();
                message.id = format!("threads-{index}");
                message.event_id = format!("$threads-{index}");
                message.transaction_id = None;
                message.sender_id = sender.into();
                message.user = name.into();
                message.ts = template.ts + index as i64 * 60_000;
                message.text = text.into();
                message.formatted_body = None;
                message.attachments = None;
                message.edited = None;
                message.reply_to = None;
                message.reactions = None;
                message.poll = None;
                message.thread = None;
                message.thread_summary = None;
                message
            };
            let racine = "Salut ! Quelqu’un a testé la nouvelle version ce matin ?";
            let dans_le_fil = |mut message: Message, cible: (&str, &str, &str), repli: bool| {
                message.thread = Some(sion_matrix::DansFil {
                    root_id: "$threads-0".into(),
                    root_sender_id: Some("@camille:sion.test".into()),
                    root_user: Some("Camille".into()),
                    root_text: Some(racine.into()),
                    falling_back: repli,
                });
                message.reply_to = Some(sion_matrix::Reponse {
                    event_id: cible.0.into(),
                    sender_id: Some(cible.1.into()),
                    user: Some(cible.2.into()),
                    text: Some(if cible.0 == "$threads-0" { racine.into() } else { "Chez moi aussi.".into() }),
                    msgtype: Some("m.text".into()),
                    attachment_name: None,
                });
                message
            };
            let depart = ("$threads-0", "@camille:sion.test", "Camille");
            let lou = ("$threads-2", "@lou:sion.test", "Lou");
            let mut depart_du_fil = suite(0, "@camille:sion.test", "Camille", racine);
            depart_du_fil.thread_summary = Some(sion_matrix::ResumeFil {
                count: 4,
                participants: vec![
                    "@alex:sion.test".into(),
                    me.clone(),
                    "@lou:sion.test".into(),
                ],
                latest_event_id: "$threads-5".into(),
                latest_ts: template.ts + 5 * 60_000,
            });
            let mut ancien = suite(6, "@lou:sion.test", "Lou", "Je reprends ce vieux fil : c’est réglé chez moi.");
            ancien.thread = Some(sion_matrix::DansFil {
                root_id: "$threads-ancien".into(),
                root_sender_id: None,
                root_user: None,
                root_text: None,
                falling_back: true,
            });
            // On m'y mentionne : fil suivi, « @ toi » tant qu'il n'est pas lu.
            ancien.formatted_body = Some(format!(
                "<a href=\"https://matrix.to/#/{me}\">Aperçu</a> je reprends ce vieux fil : c’est réglé chez moi."
            ));
            ancien.text = "Aperçu je reprends ce vieux fil : c’est réglé chez moi.".into();
            // Une réaction, une capture et un fichier dans le fil.
            let mut alex = dans_le_fil(suite(1, "@alex:sion.test", "Alex", "Oui, la mise à jour s’est bien passée."), depart, true);
            alex.reactions = Some(vec![sion_matrix::Reaction {
                emoji: "👍".into(),
                count: 2,
                user_ids: vec!["@lou:sion.test".into(), me.clone()],
                event_ids: Default::default(),
            }]);
            let mut capture = dans_le_fil(suite(2, "@lou:sion.test", "Lou", "Chez moi aussi."), depart, true);
            let url = "mxc://sion.test/threads-capture".to_string();
            let bitmap = image::RgbaImage::from_fn(640, 360, |x, y| {
                image::Rgba([(40 + (x / 8) % 120) as u8, (90 + (y / 6) % 100) as u8, 170, 255])
            });
            self.images.insert(url.clone(), Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)])));
            capture.attachments = Some(vec![sion_matrix::PieceJointe {
                id: "threads-capture".into(),
                name: "capture-version.png".into(),
                size: 48_000,
                mime_type: "image/png".into(),
                url,
                thumbnail_url: None,
                width: Some(640),
                height: Some(360),
            }]);
            // Plongée : une seconde image de Lou, sans légende, 30 s après
            // la capture — un album dans le fil (la citation de repli ne le
            // coupe pas).
            let mut album = capture.clone();
            album.id = "threads-album".into();
            album.event_id = "$threads-album".into();
            album.ts = capture.ts + 30_000;
            album.text = String::new();
            let url = "mxc://sion.test/threads-capture-2".to_string();
            let bitmap = image::RgbaImage::from_fn(360, 360, |x, y| {
                image::Rgba([170, (60 + (x / 6) % 120) as u8, (80 + (y / 5) % 120) as u8, 255])
            });
            self.images.insert(url.clone(), Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)])));
            album.attachments = Some(vec![sion_matrix::PieceJointe {
                id: "threads-capture-2".into(),
                name: "capture-2.png".into(),
                size: 32_000,
                mime_type: "image/png".into(),
                url,
                thumbnail_url: None,
                width: Some(360),
                height: Some(360),
            }]);
            let mut notes = dans_le_fil(suite(3, &me, "Aperçu", "Super, je la propose à tout le monde."), lou, false);
            notes.attachments = Some(vec![sion_matrix::PieceJointe {
                id: "threads-notes".into(),
                name: "notes-de-version.pdf".into(),
                size: 120_000,
                mime_type: "application/pdf".into(),
                url: "mxc://sion.test/threads-notes".into(),
                thumbnail_url: None,
                width: None,
                height: None,
            }]);
            let derniere = dans_le_fil(suite(5, "@alex:sion.test", "Alex", "Top, merci, je préviens les autres."), depart, true);
            // Lu jusqu'à ma réponse : la dernière d'Alex est nouvelle en
            // « Fils à part », comme la mention du vieux fil.
            let lu = template.ts + 3 * 60_000;
            self.preferences.thread_read_markers = [
                ("$threads-0".to_string(), lu),
                ("$threads-ancien".to_string(), lu),
            ]
            .into_iter()
            .collect();
            self.preferences.thread_follow.clear();
            // Cartes réduites : ma capture en portrait (bulle très étroite)
            // et une question courte de Sam, chacune avec son fil.
            let mut compact = vec![];
            if scenario == "parity-threads-compact" {
                let fil = |mut message: Message, root: &str, root_sender: &str, root_user: &str| {
                    message.thread = Some(sion_matrix::DansFil {
                        root_id: root.into(),
                        root_sender_id: Some(root_sender.into()),
                        root_user: Some(root_user.into()),
                        root_text: None,
                        falling_back: true,
                    });
                    message
                };
                let mut portrait = suite(7, &me, "Aperçu", "");
                portrait.id = "threads-portrait".into();
                portrait.event_id = "$threads-portrait".into();
                let url = "mxc://sion.test/threads-portrait".to_string();
                let bitmap = image::RgbaImage::from_fn(300, 900, |x, y| {
                    image::Rgba([(40 + x / 5) as u8, (50 + y / 6) as u8, 110, 255])
                });
                self.images.insert(url.clone(), Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)])));
                portrait.attachments = Some(vec![sion_matrix::PieceJointe {
                    id: "threads-portrait".into(),
                    name: "Image collée.png".into(),
                    size: 210_000,
                    mime_type: "image/png".into(),
                    url,
                    thumbnail_url: None,
                    width: Some(300),
                    height: Some(900),
                }]);
                portrait.thread_summary = Some(sion_matrix::ResumeFil {
                    count: 2,
                    participants: vec!["@lou:sion.test".into(), "@camille:sion.test".into()],
                    latest_event_id: "$threads-9".into(),
                    latest_ts: template.ts + 9 * 60_000,
                });
                let mut court = suite(10, "@sam:sion.test", "Sam", "Partant pour ce soir ?");
                court.id = "threads-court".into();
                court.event_id = "$threads-court".into();
                court.thread_summary = Some(sion_matrix::ResumeFil {
                    count: 1,
                    participants: vec!["@alex:sion.test".into()],
                    latest_event_id: "$threads-11".into(),
                    latest_ts: template.ts + 11 * 60_000,
                });
                compact = vec![
                    portrait,
                    fil(
                        suite(8, "@camille:sion.test", "Camille", "Je zoome, en petit c’est illisible."),
                        "$threads-portrait", &me, "Aperçu",
                    ),
                    fil(
                        suite(9, "@lou:sion.test", "Lou", "Et il continue en bas de la page."),
                        "$threads-portrait", &me, "Aperçu",
                    ),
                    court,
                    fil(suite(11, "@alex:sion.test", "Alex", "Moi !"), "$threads-court", "@sam:sion.test", "Sam"),
                ];
            }
            let album = (scenario == "parity-threads-dive").then_some(album);
            self.timelines.get_mut(&room).unwrap().messages = [
                Some(depart_du_fil),
                Some(alex),
                Some(capture),
                album,
                Some(notes),
            ]
            .into_iter()
            .flatten()
            .chain([
                suite(4, "@sam:sion.test", "Sam", "Qui est partant pour une partie ce soir ?"),
                derniere,
                ancien,
            ])
            .chain(compact)
            .collect();

        }
        // Messages en attente, peints dans le fil comme les autres bulles :
        // une modification sur son message, un envoi en cours (en réponse,
        // donc avec sa citation) et un envoi en échec avec ses deux boutons,
        // après un « Ok » confirmé qui porte sa coche.
        // Éjecté du vocal par Camille : bandeau au-dessus de la saisie.
        if scenario == "parity-voice-kicked" {
            self.voice_kick = Some((room.clone(), super::kick_label("Camille", Some("Trop de bruit"))));
        }
        if scenario == "chat-pending" {
            self.notice = None;
            self.preferences.panels.clear();
            let template = self.timelines[&room].messages[0].clone();
            let suite = |index: usize, sender: &str, name: &str, text: &str| {
                let mut message = template.clone();
                message.id = format!("pending-preview-{index}");
                message.event_id = format!("$pending-preview-{index}");
                message.transaction_id = None;
                message.sender_id = sender.into();
                message.user = name.into();
                message.ts = template.ts + index as i64 * 60_000;
                message.text = text.into();
                message.formatted_body = None;
                message.attachments = None;
                message.edited = None;
                message.reply_to = None;
                message.reactions = None;
                message.poll = None;
                message
            };
            let me = self.user_id().to_owned();
            self.timelines.get_mut(&room).unwrap().messages = vec![
                suite(0, &me, "Aperçu", "Mon message, bientôt modifié."),
                suite(1, "@camille:sion.test", "Camille", "Tu viens ce soir ?"),
                // Message court déjà confirmé : l'heure et sa coche tiennent.
                suite(2, &me, "Aperçu", "Ok"),
            ];
            let created = template.ts + 5 * 60_000;
            let pending = |transaction: &str, text: &str, reply: Option<&str>, edit: Option<&str>, error: Option<&str>| {
                super::PendingMessage {
                    room: room.clone(),
                    transaction: transaction.into(),
                    text: text.into(),
                    reply: reply.map(str::to_owned),
                    edit: edit.map(str::to_owned),
                    thread: None,
                    error: error.map(str::to_owned),
                    server_event: None,
                    created,
                }
            };
            self.pending = vec![
                pending("preview-edit", "Mon message, modifié.", None, Some("$pending-preview-0"), None),
                pending("preview-sending", "Oui, j'arrive vers 20 h !", Some("$pending-preview-1"), None, None),
                pending("preview-failed", "Je ramène des chips.", None, None, Some("serveur injoignable")),
            ];
        }
        // Un album de deux images qui prolonge un message de moi : sa ligne
        // est `grouped`, donc ni avatar ni nom, mais la place de l'avatar est
        // réservée comme pour un message simple.
        if scenario == "parity-chat-albums-grouped" {
            self.notice = None;
            self.preferences.panels.clear();
            let template = self.timelines[&room].messages[0].clone();
            let message = |index: usize, text: String| {
                let mut message = template.clone();
                message.id = format!("album-grouped-{index}");
                message.event_id = format!("$album-grouped-{index}");
                message.transaction_id = None;
                message.sender_id = "@apercu:sion.test".into();
                message.user = "Aperçu".into();
                message.ts = template.ts + index as i64 * 60_000;
                message.text = text;
                message.formatted_body = None;
                message.attachments = None;
                message.edited = None;
                message.reply_to = None;
                message.reactions = None;
                message.poll = None;
                message
            };
            let mut messages = vec![
                message(0, "Un mot avant l'album de ma suite.".into()),
                message(1, String::new()),
                message(2, String::new()),
            ];
            for index in [1usize, 2] {
                let url = format!("mxc://sion.test/album-grouped-{index}");
                let bitmap = image::RgbaImage::from_fn(800, 400, |x, y| {
                    image::Rgba([
                        (60 + (index * 40) as u8) as u8,
                        (80 + (x / 10) % 140) as u8,
                        (90 + (y / 8) % 120) as u8,
                        255,
                    ])
                });
                self.images.insert(
                    url.clone(),
                    Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)])),
                );
                messages[index].attachments = Some(vec![sion_matrix::PieceJointe {
                    id: format!("album-grouped-image-{index}"),
                    name: format!("album-{index}.png"),
                    size: 20_000,
                    mime_type: "image/png".into(),
                    url,
                    thumbnail_url: None,
                    width: Some(800),
                    height: Some(400),
                }]);
            }
            self.timelines.get_mut(&room).unwrap().messages = messages;
        }
        if scenario == "parity-voice-roster"
            || scenario.starts_with("parity-members-band")
            || scenario == "parity-wave"
            || scenario == "parity-member-menu-admin"
            || scenario.starts_with("parity-voice-badges")
        {
            self.rooms
                .iter_mut()
                .find(|room| room.id == "!preview-3:sion.test")
                .unwrap()
                .voice_users = [
                ("Camille", false, false, false),
                // Lou est sur téléphone : la liste vocale peint son badge,
                // comme `ChannelItem.tsx` (`u.mobileOnly`).
                ("Alex", true, false, false),
                ("Lou", true, true, true),
            ]
            .into_iter()
            .map(|(name, muted, deafened, mobile_only)| sion_matrix::UtilisateurVocal {
                id: format!("@{}:sion.test", name.to_lowercase()),
                name: name.into(),
                role: "user",
                avatar_url: None,
                speaking: false,
                muted,
                deafened,
                devices: vec![],
                mobile_only,
            })
            .collect();
            self.expanded_voice_rooms
                .insert("!preview-3:sion.test".into());
        }
        // Badges Soundboard/Memeboard : session LiveKit établie sur le salon
        // de fixture (sans réseau), participants du SFU et deux sons en cours.
        // L'identité de Camille porte un suffixe d'appareil : le badge doit se
        // retrouver sur son id Matrix réduit. `-clear` montre le retour au vert
        // sans badge, `-rail` la version compacte du rail.
        #[cfg(feature = "native-voice")]
        if scenario.starts_with("parity-voice-badges") {
            self.voice.room = Some("!preview-3:sion.test".into());
            self.voice.connected = true;
            // La déclaration de Camille porte son appareil : sans lui, une
            // identité suffixée ambiguë n'est pas acceptée (garde du 19/11).
            if let Some(room) = self
                .rooms
                .iter_mut()
                .find(|room| room.id == "!preview-3:sion.test")
            {
                for user in &mut room.voice_users {
                    if user.id == "@camille:sion.test" {
                        user.devices = vec![sion_matrix::AppareilVocal {
                            id: "PORTABLE".into(),
                            muted: false,
                            deafened: false,
                            mobile: false,
                            membership_ts: 0,
                            origin_server_ts: 0,
                        }];
                    }
                }
            }
            self.voice.participants = vec![
                "@camille:sion.test:PORTABLE".into(),
                "@alex:sion.test".into(),
                "@lou:sion.test".into(),
            ];
            self.voice.speakers = vec!["@camille:sion.test:PORTABLE".into()];
            if !scenario.ends_with("-clear") {
                let until = Instant::now() + Duration::from_secs(120);
                self.voice.sound_badges = vec![
                    crate::voice::SoundBadge {
                        identity: "@camille:sion.test:PORTABLE".into(),
                        emoji: "🎉".into(),
                        until,
                    },
                    crate::voice::SoundBadge {
                        identity: "@alex:sion.test".into(),
                        emoji: "🎬".into(),
                        until,
                    },
                ];
            }
            if scenario.ends_with("-rail") {
                self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Rail;
            }
        }
        // Fixture « appareils » du 19/11 : un compte en appel depuis son PC et
        // son téléphone, un autre membre depuis son téléphone. En appel, le
        // roster doit montrer une ligne par identité exacte ; hors appel, la
        // projection Matrix agrégée d'une ligne par compte.
        #[cfg(feature = "native-voice")]
        if scenario.starts_with("parity-voice-devices") {
            let room = self
                .rooms
                .iter_mut()
                .find(|room| room.id == "!preview-3:sion.test")
                .unwrap();
            let appareil = |id: &str, muted: bool, deafened: bool, mobile: bool| {
                sion_matrix::AppareilVocal {
                    id: id.into(),
                    muted,
                    deafened,
                    mobile,
                    membership_ts: 0,
                    origin_server_ts: 0,
                }
            };
            room.voice_users = vec![
                sion_matrix::UtilisateurVocal {
                    id: "@picsou:sion.test".into(),
                    name: "Picsou".into(),
                    role: "user",
                    avatar_url: None,
                    speaking: false,
                    muted: false,
                    deafened: false,
                    devices: vec![
                        appareil("PC", false, false, false),
                        appareil("TEL", true, false, true),
                    ],
                    mobile_only: false,
                },
                sion_matrix::UtilisateurVocal {
                    id: "@lou:sion.test".into(),
                    name: "Lou".into(),
                    role: "user",
                    avatar_url: None,
                    speaking: false,
                    muted: false,
                    deafened: true,
                    devices: vec![appareil("MOBILE", false, true, true)],
                    mobile_only: true,
                },
            ];
            self.expanded_voice_rooms
                .insert("!preview-3:sion.test".into());
            if scenario != "parity-voice-devices-aggregate" {
                self.voice.room = Some("!preview-3:sion.test".into());
                self.voice.connected = true;
                self.voice.local_identity = Some("@apercu:sion.test:PC-LOCAL".into());
                self.voice.participants = vec![
                    "@picsou:sion.test:PC".into(),
                    "@picsou:sion.test:TEL".into(),
                    "@lou:sion.test:MOBILE".into(),
                ];
                // Le PC de Picsou parle ; son téléphone est micro coupé ; Lou
                // est en AFK annoncé depuis son téléphone.
                self.voice.speakers = vec!["@picsou:sion.test:PC".into()];
                self.voice.afk = vec!["@lou:sion.test:MOBILE".into()];
                // Son en cours sur le PC seulement : la pastille ne doit pas
                // apparaître sur la ligne du téléphone.
                self.voice.sound_badges = vec![crate::voice::SoundBadge {
                    identity: "@picsou:sion.test:PC".into(),
                    emoji: "🎉".into(),
                    until: Instant::now() + Duration::from_secs(120),
                }];
            }
            if scenario == "parity-voice-devices-rail" {
                // Cas utilisateur exact : les TROIS appareils du compte local
                // `@apercu` — ce PC (identité locale), un autre PC et un
                // téléphone — plus un autre compte. La carte de survol doit
                // montrer quatre lignes et les statuts de chaque appareil.
                room.voice_users = vec![
                    sion_matrix::UtilisateurVocal {
                        id: "@apercu:sion.test".into(),
                        name: "Aperçu".into(),
                        role: "user",
                        avatar_url: None,
                        speaking: false,
                        muted: false,
                        deafened: false,
                        devices: vec![
                            appareil("PC", false, false, false),
                            appareil("TEL", true, false, true),
                        ],
                        mobile_only: false,
                    },
                    sion_matrix::UtilisateurVocal {
                        id: "@lou:sion.test".into(),
                        name: "Lou".into(),
                        role: "user",
                        avatar_url: None,
                        speaking: false,
                        muted: false,
                        deafened: true,
                        devices: vec![appareil("MOBILE", false, true, true)],
                        mobile_only: true,
                    },
                ];
                self.voice.local_identity = Some("@apercu:sion.test:PC-LOCAL".into());
                self.voice.participants = vec![
                    "@apercu:sion.test:PC".into(),
                    "@apercu:sion.test:TEL".into(),
                    "@lou:sion.test:MOBILE".into(),
                ];
                self.voice.speakers = vec![];
                self.voice.afk = vec!["@lou:sion.test:MOBILE".into()];
                self.voice.sound_badges = vec![crate::voice::SoundBadge {
                    identity: "@apercu:sion.test:PC".into(),
                    emoji: "🎉".into(),
                    until: Instant::now() + Duration::from_secs(120),
                }];
            }
            if scenario.ends_with("-rail") {
                self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Rail;
            }
        }
        #[cfg(feature = "native-voice")]
        if scenario == "parity-wave" {
            self.preferences.panels = vec!["members".into()];
            self.preferences
                .panel_positions
                .insert("members".into(), "right".into());
            self.voice.room = Some("!preview-3:sion.test".into());
            self.voice.local_speaking = true;
            self.voice.speakers = vec!["@camille:sion.test".into()];
        }
        let preview_details = || {
            Arc::new(DetailsSalon {
                membres: [
                    ("Camille", 100, "online"),
                    ("Alex", 50, "online"),
                    ("Aperçu", 0, "online"),
                    ("Lou", 0, "unavailable"),
                    ("Sam", 0, "offline"),
                ]
                .into_iter()
                .map(|(name, power, presence)| sion_matrix::MembreSalon {
                    // Le compte de l'aperçu est `@apercu` (sans cédille) :
                    // sa ligne doit ouvrir son propre menu, pas celui d'un
                    // homonyme.
                    user_id: if name == "Aperçu" {
                        "@apercu:sion.test".into()
                    } else {
                        format!("@{}:sion.test", name.to_lowercase())
                    },
                    display_name: name.into(),
                    avatar_url: None,
                    power_level: power,
                    presence: Some(presence.into()),
                })
                .collect(),
                adhesions: None,
                moi: 100,
                niveau_etat: 50,
                niveau_invitation: 0,
                niveau_suppression: 50,
                peut_ecrire: true,
                regle_acces: Some("invite".into()),
                encryption: None,
            })
        };
        self.details.insert(room.clone(), preview_details());
        // Menu de message : les détails du salon actif sont remplacés par la
        // réponse du moteur (client non authentifié : `moi = 0`). Le scénario
        // injecte donc son niveau de suppression par commande, ce qui permet
        // aussi de perdre la permission entre l'armement et le clic final.
        if scenario == "parity-message-delete" || scenario == "parity-message-delete-norights" {
            let command = self
                .backend
                .directory
                .join("preview-message-delete-command.json");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let Ok(bytes) = std::fs::read(&command) else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                        continue;
                    };
                    let _ = std::fs::remove_file(&command);
                    if view
                        .update_in(cx, |this, _window, cx| {
                            if let Some(power) = value["power"].as_i64() {
                                this.preview_message_delete_power(power);
                            }
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        // La liste vocale déployée tire la couronne/le bouclier des niveaux de
        // ses membres : ses détails sont chargés comme ceux du salon actif,
        // sinon le rôle retombe sur « user » et le badge ne peint jamais.
        if matches!(
            scenario,
            "parity-voice-roster"
                | "parity-member-menu-admin"
                | "parity-voice-badges"
                | "parity-voice-badges-clear"
                | "parity-voice-badges-rail"
                | "parity-voice-devices"
                | "parity-voice-devices-rail"
                | "parity-voice-devices-aggregate"
        ) {
            let mut details = preview_details();
            if scenario == "parity-voice-roster" {
                // Membre ordinaire : `check-gpui-controls.py` exige que le menu
                // du participant ne propose ni expulsion ni bannissement. Le
                // scénario `-admin` garde les droits de `preview_details`.
                Arc::make_mut(&mut details).moi = 0;
            }
            self.details
                .insert("!preview-3:sion.test".into(), details);
        }
        for (index, label, category, emoji) in [
            (0, "C'est pas faux", "Films/Kaamelott", "🏰"),
            (1, "Bravo !", "Réactions", "👏"),
            (2, "Mission accomplie", "Jeux", "🎮"),
            (3, "Coucou", "Réactions", "👋"),
            (4, "La fête", "Musique", "🎉"),
            (5, "Suspense", "Films", "🎬"),
        ] {
            self.sounds.push(Son {
                event_id: format!("$sound-{index}"),
                mxc_url: format!("mxc://sion.test/sound-{index}"),
                label: label.into(),
                category: category.into(),
                emoji: Some(emoji.into()),
                body: format!("sound-{index}.ogg"),
                mimetype: "audio/ogg".into(),
                size: 42000,
                duration: Some(2400),
                sender_id: "@apercu:sion.test".into(),
                timestamp,
                gain: 1.,
                ref_text: None,
                avatar_url: None,
                kind: "sound",
                tts_model: None,
            });
        }
        self.preferences.panels = vec!["soundboard".into()];
        self.preferences.panel_positions.clear();
        self.board = Some("!preview-board:sion.test".into());
        self.board_can_upload = true;
        // Galerie Voix : portraits et repli emoji, modèles lisibles, largeur
        // réelle du panneau (280 px = une colonne, 475 px = deux colonnes).
        // Le portrait est un PNG synthétique écrit sous cache/imports et lu
        // par le vrai chargeur d'images local ; aucune donnée privée.
        if scenario.starts_with("parity-board-voices") {
            // `panel_visible` (panels.rs) exige un salon vocal pour montrer
            // les modules de boards, même en aperçu.
            #[cfg(feature = "native-voice")]
            {
                self.voice.room = Some("!preview-3:sion.test".into());
            }
            let portrait_path = self
                .backend
                .directory
                .join("cache/imports/voice-portrait.png");
            std::fs::create_dir_all(portrait_path.parent().unwrap()).unwrap();
            std::fs::write(
                &portrait_path,
                include_bytes!("../../assets/fixtures/voice-portrait.png"),
            )
            .unwrap();
            let portrait = portrait_path.to_string_lossy().into_owned();
            for (index, (label, model, emoji, avatar, reference)) in [
                (
                    "Camille",
                    Some("chatterbox"),
                    Some("🎙️"),
                    Some(portrait.as_str()),
                    Some("Bonjour"),
                ),
                // Deux extraits synthétiques distincts : le harnais prouve que
                // la transcription suit la voix ouverte, sans jamais réutiliser
                // celle d'un autre extrait.
                ("Voix grave", Some("qwen3_tts"), Some("🎧"), None, Some("Bonjour")),
                ("Chuchotement", None, None, None, Some("Bonjour")),
                ("Écho", Some("higgs_v3"), Some("🔊"), None, Some("Bonsoir")),
                ("Voix douce", None, Some("🌙"), None, Some("Bonjour")),
                ("Voix claire", None, Some("☀️"), None, Some("Bonjour")),
                // Variante sans transcription : le champ doit s'ouvrir avant
                // le texte et rester peint pendant la saisie.
                ("Souffle", None, None, None, None),
                ("Aiguë", None, None, None, Some("Bonjour")),
            ]
            .into_iter()
            .enumerate()
            {
                self.sounds.push(Son {
                    event_id: format!("$voice-{index}"),
                    mxc_url: format!("mxc://sion.test/voice-{index}"),
                    label: label.into(),
                    category: "Voix".into(),
                    emoji: emoji.map(str::to_owned),
                    body: format!("voice-{index}.wav"),
                    mimetype: "audio/wav".into(),
                    size: 42000,
                    duration: Some(3000),
                    sender_id: "@apercu:sion.test".into(),
                    timestamp,
                    gain: 1.,
                    ref_text: reference.map(str::to_owned),
                    avatar_url: avatar.map(str::to_owned),
                    kind: "voice",
                    tts_model: model.map(str::to_owned),
                });
            }
            self.preferences.panel_positions.clear();
            if scenario.contains("-bottom") {
                // Zone haute/basse : la barre d'onglets doit rester montée
                // quand Voix est ouverte, sinon plus de retour vers Sons.
                self.preferences
                    .panel_positions
                    .insert("soundboard".into(), "bottom".into());
                self.preferences.layout.set_size("bottom", 300.);
            } else {
                // La zone droite est bornée à 300 px par `layout.rs` ; le
                // module mesure alors ~286 px, l'étroit ~280 px de la capture.
                // 475 px reproduit la largeur pleine où deux colonnes tiennent.
                self.preferences.layout.set_size(
                    "right",
                    if scenario.contains("-280") { 300. } else { 475. },
                );
            }
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
        }
        // Volet Voix : canal DÉMO borné au seul scénario galerie et à une
        // demande explicite (`SION_PREVIEW_VOICE_PANEL=1`). Le harnais fournit
        // les réponses (catalogue, résultat local) ; le formulaire, lui, est
        // le vrai. Aucune synthèse, aucun réseau, aucune Matrix.
        if scenario.starts_with("parity-board-voices")
            && std::env::var("SION_PREVIEW_VOICE_PANEL").as_deref() == Ok("1")
        {
            let trace = self.backend.directory.join("preview-voice-panel-trace.json");
            let _ = std::fs::write(
                &trace,
                json!({"native": [], "opened": 0, "closed": 0, "cancel": [], "late": 0, "failed": 0, "progress": 0, "player": 0})
                    .to_string(),
            );
            let command = self.backend.directory.join("preview-voice-panel-command.json");
            cx.spawn_in(window, async move |view, cx| {
                let mut recues = 0u32;
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let Ok(bytes) = std::fs::read(&command) else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                        continue;
                    };
                    let _ = std::fs::remove_file(&command);
                    recues += 1;
                    if recues > 9 {
                        continue;
                    }
                    if view
                        .update_in(cx, |this, window, cx| {
                            this.preview_voice_panel_command(&value, window, cx);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        // Sion : lien long sous les modales (branche `--modal-links-only`).
        // Un seul message dont tout le texte est un lien de plusieurs lignes
        // couvre la zone des boutons « Annuler » / « Démarrer » : un clic sur
        // la modale ne doit jamais ouvrir l'URL peinte derrière.
        if std::env::var("SION_PREVIEW_MODAL_LINK").as_deref() == Ok("1") {
            let url = std::env::var("SION_PREVIEW_MODAL_LINK_URL")
                .unwrap_or_else(|_| "https://sion.example.org/lien-sous-modale".into());
            let label = "Un lien de test très long posé sous la modale ".repeat(80);
            let mut message = self.timelines[&room].messages[0].clone();
            message.id = "modal-link-0".into();
            message.event_id = "$modal-link-0".into();
            message.sender_id = "@camille:sion.test".into();
            message.user = "Camille".into();
            message.text = format!("[{label}]({url})");
            message.formatted_body = None;
            message.attachments = None;
            message.poll = None;
            message.reactions = None;
            message.reply_to = None;
            self.timelines.get_mut(&room).unwrap().messages = vec![message];
            // Aucune requête réseau : l'URL est déjà dans le cache (sans
            // aperçu), donc `maybe_request_link_preview` ne la demande pas.
            self.link_previews.insert(url, None);
            self.refresh_list();
        }
        self.refresh_list();
        #[cfg(feature = "native-voice")]
        if scenario == "parity-share-stream" {
            self.preview_share_stream(window, cx);
        }
        // Fenêtre d'options de partage : salon vocal connecté pour que
        // l'en-tête affiche caméra / partage. Aucune session LiveKit réelle :
        // « Démarrer » et « Appliquer » écrivent l'état attendu dans le rapport
        // du harnais (voir `preview_share_started`).
        #[cfg(feature = "native-voice")]
        if scenario.starts_with("parity-share-options") {
            self.voice.room = Some(room.clone());
            self.voice.connected = true;
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
        }
        // Modale caméra : salon vocal connecté, aucune webcam ni session
        // LiveKit réelles. Les trames et la publication sont simulées par
        // `preview_camera_*` et consignées dans `preview-camera.json`.
        #[cfg(feature = "native-voice")]
        if scenario == "parity-camera" || scenario == "parity-camera-en" {
            self.voice.room = Some(room.clone());
            self.voice.connected = true;
            self.preferences.camera_device.clear();
            self.camera_modal = None;
            self.camera_image = None;
            self.camera_devices.clear();
            self.preview_camera_counts = [0; 3];
            self.camera_effects = crate::camera_effects_service::EffectsFlow::new(
                self.preferences.camera_settings.clone(),
            );
            self.camera_effects_ready = true;
            self.camera_effects_apply_error = None;
            self.camera_effects_status_error = None;
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
        }
        // Bande caméra L3/L4 : deux caméras + un partage, pilotés par le canal
        // `preview-camera-strip-command.json`. Aucune webcam ni session.
        #[cfg(all(debug_assertions, feature = "native-voice"))]
        if scenario == "parity-camera-strip" || scenario == "parity-camera-strip-en" {
            self.voice.room = Some(room.clone());
            self.voice.connected = true;
            self.preferences.layout.share_floating = false;
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
            self.preview_camera_strip(window, cx);
        }
        // Réunion L7a : deux caméras et quatre partages, pilotés par
        // `preview-meeting-command.json`. Aucune webcam ni session.
        #[cfg(all(debug_assertions, feature = "native-voice"))]
        if scenario == "parity-camera-meeting" || scenario == "parity-camera-meeting-en" {
            self.preferences.layout.share_floating = false;
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
            self.preview_camera_meeting(window, cx);
        }
        // L7b : neuf flux au catalogue, deux sans pixels (dont un 9e item
        // cliquable), pilotés par `preview-suspended-command.json`. Le
        // catalogue vient de `VoiceSnapshot.video_streams`, jamais de `videos`.
        #[cfg(all(debug_assertions, feature = "native-voice"))]
        if scenario == "parity-camera-suspended" || scenario == "parity-camera-suspended-en" {
            self.preferences.layout.share_floating = false;
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
            self.preview_camera_suspended(window, cx);
        }
        if let Some(zone) = scenario.strip_prefix("nav-") {
            self.preferences.layout.navigation_position = zone.into();
        }
        match scenario {
            "rail" => self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Rail,
            "hidden" => self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Hidden,
            "amoled" => {
                self.preferences.theme_id = "sion-amoled".into();
                self.palette = Palette::new(&self.preferences);
                component_theme(&self.preferences, cx);
            }
            "layout-many" => {
                self.preferences.panels = crate::layout::PANELS
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                for (key, zone) in [
                    ("members", "left"),
                    ("soundboard", "bottom"),
                    ("memeboard", "bottom"),
                    ("pins", "right"),
                    ("transcription", "top"),
                ] {
                    self.preferences
                        .panel_positions
                        .insert(key.into(), zone.into());
                }
                self.preferences.layout.set_size("top", 160.);
                self.preferences.layout.set_size("bottom", 240.);
            }
            // Cinq modules dans la même colonne : 5 × 180 + 4 × 12 = 948 px
            // pour une zone de ~852 px, le cas du P0 de l'audit disposition.
            "layout-stack" => {
                self.preferences.panels = crate::layout::PANELS
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                for key in crate::layout::PANELS {
                    self.preferences
                        .panel_positions
                        .insert(key.into(), "right".into());
                }
                self.preferences.layout.set_size("right", 360.);
            }
            "background"
            | "parity-background-focus"
            | "parity-video-performance"
            | "parity-atlas-stall"
            | "parity-backgrounds-all"
            | "parity-settings"
            | "parity-settings-en" => {
                let file = self.backend.directory.join("background-preview.png");
                let (width, height) = if scenario == "parity-atlas-stall" {
                    (1024, 576)
                } else {
                    (240, 160)
                };
                image::RgbaImage::from_fn(width, height, |x, y| {
                    image::Rgba([(x * 255 / width) as u8, (y * 255 / height) as u8, 100, 255])
                })
                .save(&file)
                .unwrap();
                let file = if scenario == "parity-video-performance" {
                    let path = std::env::var_os("SION_GPUI_PREVIEW_VIDEO")
                        .expect("fixture vidéo locale requise");
                    let path = std::path::PathBuf::from(path);
                    assert!(
                        path.is_file()
                            && std::fs::metadata(&path).unwrap().len() < 100 * 1024 * 1024
                    );
                    let fixture = self.backend.directory.join("video-performance.mkv");
                    std::fs::copy(path, &fixture).unwrap();
                    fixture
                } else if scenario == "parity-background-focus" {
                    let gif = self.backend.directory.join("animated-background.gif");
                    let mut encoder =
                        image::codecs::gif::GifEncoder::new(std::fs::File::create(&gif).unwrap());
                    encoder
                        .set_repeat(image::codecs::gif::Repeat::Infinite)
                        .unwrap();
                    encoder
                        .encode_frames([[230, 60, 40, 255], [40, 160, 230, 255]].into_iter().map(
                            |color| {
                                image::Frame::from_parts(
                                    image::RgbaImage::from_pixel(128, 96, image::Rgba(color)),
                                    0,
                                    0,
                                    image::Delay::from_numer_denom_ms(150, 1),
                                )
                            },
                        ))
                        .unwrap();
                    gif
                } else {
                    file
                };
                self.preferences.layout.backgrounds.insert(
                    "chat".into(),
                    crate::layout::Background {
                        path: file.to_string_lossy().into(),
                        opacity: 0.5,
                        ..Default::default()
                    },
                );
                if scenario == "parity-backgrounds-all" {
                    let background = self.preferences.layout.backgrounds["chat"].clone();
                    for scope in [
                        "channels",
                        "members",
                        "soundboard",
                        "memeboard",
                        "transcription",
                        "pins",
                    ] {
                        self.preferences
                            .layout
                            .backgrounds
                            .insert(scope.into(), background.clone());
                    }
                }
            }
            #[cfg(feature = "native-voice")]
            "share" | "share-floating" => {
                self.preferences.layout.share_floating = scenario == "share-floating";
                let image = image::RgbaImage::from_fn(640, 360, |x, y| {
                    image::Rgba([80, (y * 180 / 360) as u8, (x * 180 / 640) as u8, 255])
                });
                self.videos.insert(
                    "Partage fictif".into(),
                    Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
                );
            }
            _ => {}
        }
        match scenario {
            "parity-settings" | "parity-settings-en" => {
                if scenario.ends_with("-en") {
                    self.preferences.language = "en".into();
                    crate::i18n::apply("en");
                }
                self.preferences.panels.clear();
                self.timelines
                    .get_mut(&room)
                    .unwrap()
                    .messages
                    .last_mut()
                    .unwrap()
                    .text
                    .push_str("\nhttps://sion.example.org/test");
                self.link_previews.insert(
                    "https://sion.example.org/test".into(),
                    Some(crate::links::Preview {
                        title: "Un aperçu de lien".into(),
                        description:
                            "Le lien et sa description restent dans la bulle, avec le style Sion."
                                .into(),
                        site: "Sion".into(),
                        image: None,
                    }),
                );
                self.open_page(Page::Appearance, window, cx);
            }
            "parity-backgrounds-all" => {
                self.preferences.panels.clear();
                self.open_page(Page::Appearance, window, cx);
            }
            "parity-models-installed" | "parity-models-loading" => {
                self.preferences.panels.clear();
                let inventory = if scenario.ends_with("loading") {
                    Value::Null
                } else {
                    let own = self
                        .backend
                        .directory
                        .join("models/whisper-base-Q5_K_M.gguf");
                    let shared = self.backend.directory.with_extension("shared-models");
                    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
                    std::fs::create_dir_all(&shared).unwrap();
                    std::fs::write(&own, b"fixture own model").unwrap();
                    let custom = shared.join("parakeet-tdt-0.6b-v3-Q5_K_M.gguf");
                    std::fs::write(&custom, b"fixture shared model").unwrap();
                    let tts = shared.join("chatterbox");
                    std::fs::create_dir_all(&tts).unwrap();
                    std::fs::write(tts.join("model.bin"), b"fixture TTS").unwrap();
                    self.preferences.transcription_model = Some(custom.display().to_string());
                    self.preferences.transcription_preset = "parakeet-v3".into();
                    json!({"models_ready":true,"models_supported":true,"asr":[{"id":"whisper-base","path":own},{"id":"whisper-small","path":null},{"id":"whisper-medium","path":null},{"id":"parakeet-v3","path":custom}],"tts":[{"id":"chatterbox","installed":true,"path":tts},{"id":"qwen3_tts","installed":false,"path":null}],"summary":{"llama":null,"model":own},"tts_engine":null})
                };
                std::fs::write(
                    self.backend.directory.join("preview-model-inventory.json"),
                    inventory.to_string(),
                )
                .unwrap();
                // Les états de modèle se lisent dans « Transcription et IA ».
                self.open_settings_section(settings_window::SettingsSection::Transcription, window, cx);
            }
            "parity-onboarding" | "parity-onboarding-en" => {
                // Juste après une inscription : profil vide, assistant ouvert
                // avec le mot de passe de l'inscription.
                if scenario.ends_with("-en") {
                    self.preferences.language = "en".into();
                    crate::i18n::apply("en");
                }
                self.preferences.panels.clear();
                self.profile_name = None;
                self.profile_avatar = None;
                self.preferences.knocked.clear();
                self.open_onboarding(
                    Some(super::onboarding::HeldPassword::new("apercu-mot-de-passe".into())),
                    window,
                    cx,
                );
            }
            "parity-account" | "parity-account-en" => {
                if scenario.ends_with("-en") {
                    self.preferences.language = "en".into();
                    crate::i18n::apply("en");
                }
                self.preferences.panels.clear();
                self.profile_name = Some("Aperçu".into());
                self.open_page(Page::Profile, window, cx);
            }
            "parity-room-management" | "parity-room-management-en" => {
                if scenario.ends_with("-en") {
                    self.preferences.language = "en".into();
                    crate::i18n::apply("en");
                }
                // La fenêtre remplace la page de boutons : même point d'entrée
                // pour l'éditeur de logo (vérification de l'image).
                self.preferences.panels.clear();
                self.open_room_dialog(room.clone(), room_settings::RoomTab::General, window, cx);
            }
            "parity-room-settings" | "parity-room-settings-en" => {
                if scenario.ends_with("-en") {
                    self.preferences.language = "en".into();
                    crate::i18n::apply("en");
                }
                // Un salon sans droits et deux conversations privées vides :
                // le menu, la fenêtre et le nettoyage se vérifient sans serveur.
                let mut no_rights = self.rooms[0].clone();
                no_rights.id = "!preview-room-member:sion.test".into();
                no_rights.name = "Salon sans droits".into();
                no_rights.topic = Some("Lecture seule pour ce compte".into());
                no_rights.created_at = 90;
                self.rooms.push(no_rights.clone());
                let mut dm = self.rooms[0].clone();
                dm.id = "!preview-dm:sion.test".into();
                dm.name = "Camille".into();
                dm.topic = None;
                dm.is_dm = true;
                dm.has_voice = false;
                dm.created_at = 91;
                let mut empty = dm.clone();
                empty.id = "!preview-dm-empty:sion.test".into();
                empty.name = "Conversation vide".into();
                empty.created_at = 92;
                self.rooms.push(dm);
                self.rooms.push(empty);
                // La demande de Paul (onglet Accès du salon administré) se voit
                // aussi sur la ligne du salon.
                self.rooms[0].knock_requests = 1;
                if let Some(space) = self
                    .rooms
                    .iter_mut()
                    .find(|candidate| candidate.id == "!preview-space:sion.test")
                {
                    space.space_children.push(no_rights.id.clone());
                }
                self.details.insert(
                    "!preview-room-member:sion.test".into(),
                    Arc::new(DetailsSalon {
                        membres: vec![
                            sion_matrix::MembreSalon {
                                user_id: "@camille:sion.test".into(),
                                display_name: "Camille".into(),
                                avatar_url: None,
                                power_level: 100,
                                presence: Some("online".into()),
                            },
                            sion_matrix::MembreSalon {
                                user_id: "@apercu:sion.test".into(),
                                display_name: "Aperçu".into(),
                                avatar_url: None,
                                power_level: 0,
                                presence: Some("online".into()),
                            },
                        ],
                        adhesions: None,
                        moi: 0,
                        niveau_etat: 50,
                        niveau_invitation: 50,
                        niveau_suppression: 50,
                        peut_ecrire: true,
                        regle_acces: Some("invite".into()),
                        encryption: None,
                    }),
                );
                for id in ["!preview-dm:sion.test", "!preview-dm-empty:sion.test"] {
                    self.details.insert(
                        id.into(),
                        Arc::new(DetailsSalon {
                            membres: vec![sion_matrix::MembreSalon {
                                user_id: "@apercu:sion.test".into(),
                                display_name: "Aperçu".into(),
                                avatar_url: None,
                                power_level: 0,
                                presence: Some("online".into()),
                            }],
                            adhesions: None,
                            moi: 0,
                            niveau_etat: 50,
                            niveau_invitation: 50,
                            niveau_suppression: 50,
                            peut_ecrire: true,
                            regle_acces: Some("invite".into()),
                            encryption: None,
                        }),
                    );
                }
                self.preferences.panels.clear();
            }
            "parity-audio" => {
                self.preferences.panels.clear();
                self.open_page(Page::Audio, window, cx);
            }
            "parity-shortcuts" => {
                self.preferences.panels.clear();
                self.open_page(Page::Shortcuts, window, cx);
            }
            "parity-edit-sound" => {
                self.sounds[0].gain = 0.35;
                let target = self.sounds[0].event_id.clone();
                self.open_form(FormKind::EditSound, target, window, cx);
            }
            "parity-edit-meme" => {
                self.memes.push(Meme {
                    event_id: "$meme-edit".into(),
                    mxc_url: "mxc://sion.test/meme-edit".into(),
                    apercu_mxc: None,
                    label: "Ça alors !".into(),
                    category: "Réactions".into(),
                    emoji: Some("🤣".into()),
                    gain: 1.,
                    duration_ms: Some(3000),
                    largeur: Some(256),
                    hauteur: Some(256),
                    sender_id: "@apercu:sion.test".into(),
                    timestamp,
                });
                let target = self.memes[0].event_id.clone();
                self.open_form(FormKind::EditMeme, target, window, cx);
            }
            "settings" => self.open_page(Page::Appearance, window, cx),
            "audio" => self.open_page(Page::Audio, window, cx),
            "camera" => self.open_page(Page::Camera, window, cx),
            "models" => self.open_page(Page::Models, window, cx),
            "emoji" => self.act(UiAction::EmojiPicker(String::new()), window, cx),
            "notifications" => self.open_page(Page::Notifications, window, cx),
            // Fenêtres de modération ouvertes depuis le menu d'un membre (le
            // menu de l'aperçu n'ouvre pas de formulaire).
            "moderation-voice-kick" | "moderation-kick" | "moderation-ban" => {
                let kind = match scenario {
                    "moderation-voice-kick" => FormKind::VoiceKick,
                    "moderation-kick" => FormKind::Kick,
                    _ => FormKind::Ban,
                };
                self.open_form(kind, "@lou:sion.test".into(), window, cx);
                if let Some(overlay) = &mut self.overlay {
                    overlay.data = json!({"name": "Lou"});
                }
            }
            "import-sound" => self.open_form(FormKind::ImportSound, String::new(), window, cx),
            "import-video" => self.open_form(FormKind::ImportMeme, String::new(), window, cx),
            "admin" => {
                self.open_page(Page::Admin, window, cx);
                if let Some(overlay) = &mut self.overlay {
                    overlay.request = None;
                    overlay.data = json!({"admins": ["@apercu:sion.test"], "accounts": [{"id": "@camille:sion.test", "admin": false, "suspended": true, "isolated": true}, {"id": "@alex:sion.test", "admin": true, "suspended": false, "isolated": false}]});
                }
            }
            "poll" => self.preview_poll_form(window, cx),
            "parity-poll-form" => self.preview_poll_form(window, cx),
            "parity-spaces" => self.preview_spaces("fr", window, cx),
            "parity-spaces-en" => self.preview_spaces("en", window, cx),
            "parity-add-space" => self.preview_add_space(false, "fr", window, cx),
            "parity-add-space-en" => self.preview_add_space(false, "en", window, cx),
            "parity-add-space-first" => self.preview_add_space(true, "fr", window, cx),
            "parity-add-space-first-en" => self.preview_add_space(true, "en", window, cx),
            "members" => self.preferences.panels = vec!["members".into()],
            "light" => {
                self.preferences.dark = false;
                self.preferences.accent = 0x7553bf;
                self.palette = Palette::new(&self.preferences);
                Theme::change(ThemeMode::Light, Some(window), cx);
                component_theme(&self.preferences, cx);
            }
            _ => {}
        }
        self.notice = Some((
            "Aperçu de développement · données fictives, aucune session ouverte".into(),
            Instant::now(),
        ));
        // Transcription : deux sessions terminées, une session live, des
        // segments sans session (clients d'avant les marqueurs) et un état
        // « en attente d'un 2e participant ». Aucun micro, aucun réseau.
        #[cfg(feature = "native-voice")]
        if scenario.starts_with("parity-transcript") {
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
            let room = "!preview-3:sion.test";
            let session_live = "!preview-session:sion.test";
            let session_yesterday = "!preview-session-yesterday:sion.test";
            let session_other = "!preview-session-other:sion.test";
            let other_voice = "!preview-4:sion.test";
            let now_seed = chrono::Utc::now().timestamp_millis();
            let template = self
                .rooms
                .iter()
                .find(|candidate| candidate.id == room)
                .cloned();
            if let Some(template) = template {
                for (id, name, parent, created) in [
                    (session_live, "Session live", room, now_seed - 6 * 60_000),
                    (
                        session_yesterday,
                        "Session d'hier",
                        room,
                        now_seed - 26 * 3600_000,
                    ),
                    // Lié à un AUTRE vocal : ne doit jamais apparaître dans
                    // l'historique de ce salon.
                    (session_other, "Session ailleurs", other_voice, now_seed),
                ] {
                    let mut session = template.clone();
                    session.id = id.into();
                    session.name = name.into();
                    session.has_voice = false;
                    session.is_transcript = true;
                    session.transcript_parent = Some(parent.into());
                    session.created_at = created;
                    self.rooms.push(session);
                }
            }
            self.voice.room = Some(room.into());
            self.voice.connected = true;
            self.voice.local_identity = Some("@apercu:sion.test:PC-LOCAL".into());
            self.voice.participants = vec![
                "@camille:sion.test".into(),
                "@alex:sion.test".into(),
                "@lou:sion.test".into(),
            ];
            // Le ruban vit dans le chat du vocal : ces deux scénarios ouvrent
            // justement ce salon, les autres gardent « Général » pour prouver
            // son absence ailleurs.
            if scenario.ends_with("-invite") || scenario.ends_with("-active-banner") {
                self.preferences.active_room = Some(room.into());
            }
            if let Some(channel) = self
                .rooms
                .iter_mut()
                .find(|candidate| candidate.id == room)
            {
                channel.voice_users = [
                    ("Camille", "@camille:sion.test"),
                    ("Alex", "@alex:sion.test"),
                    ("Lou", "@lou:sion.test"),
                ]
                .into_iter()
                .map(|(name, id)| sion_matrix::UtilisateurVocal {
                    id: id.into(),
                    name: name.into(),
                    role: "user",
                    avatar_url: None,
                    speaking: false,
                    muted: false,
                    deafened: false,
                    devices: vec![],
                    mobile_only: false,
                })
                .collect();
            }
            self.voice.armed_peers.clear();
            self.voice.transcribing = false;
            self.voice.transcription_armed = scenario.ends_with("-armed");
            // Fixtures de suppression : le starter a 100, un simple membre 0
            // (« Supprimer la session » absent du rendu).
            #[cfg(debug_assertions)]
            {
                self.preview_delete_power = if scenario.ends_with("-delete-member") {
                    0
                } else {
                    100
                };
            }
            // La session live est liée et mon ASR tourne : la suppression ou
            // un tombstone doivent l'arrêter localement.
            if scenario.contains("-delete") || scenario.ends_with("-delete-tombstone") {
                self.voice.transcript_link = Some(crate::transcription::LinkedSession {
                    id: "session-live".into(),
                    room: session_live.into(),
                    parent: room.into(),
                    order: (
                        chrono::Utc::now().timestamp_millis() - 6 * 60_000 + 1_500,
                        "$live-v2-link".into(),
                    ),
                });
                self.voice.transcript_member = true;
                self.voice.transcription_armed = true;
                self.voice.transcribing = true;
            }
            // Retardataire : session v2 liée, pas encore membre du salon de
            // session. Le clic « Rejoindre » doit demander une invitation et
            // peindre « En attente d'un participant… », sans armer le micro.
            if scenario.ends_with("-late") {
                self.voice.transcript_link = Some(crate::transcription::LinkedSession {
                    id: "session-live".into(),
                    room: "!preview-session:sion.test".into(),
                    parent: room.into(),
                    order: (
                        chrono::Utc::now().timestamp_millis() - 6 * 60_000 + 1_500,
                        "$live-v2-link".into(),
                    ),
                });
                self.voice.transcript_member = false;
                self.voice.transcript_waiting = false;
                self.voice.transcript_wait_retry = false;
                self.voice.transcript_joined_at = None;
            }
            // Le résolveur réel `model_storage::asr_path` exige un fichier
            // existant pour le preset : l'aperçu crée donc un petit actif de
            // fixture au lieu d'un chemin symbolique. Le scénario « attente »
            // garde volontairement aucun modèle pour peindre le choix manuel.
            self.preferences.transcription_preset = "parakeet-v3".into();
            let fixture_model = self.backend.directory.join("parakeet-v3-fixture.gguf");
            let _ = std::fs::write(&fixture_model, b"fixture ASR model (preview only)");
            self.preferences.transcription_model = if scenario.ends_with("-armed") {
                None
            } else {
                Some(fixture_model.display().to_string())
            };
            let now = chrono::Utc::now().timestamp_millis();
            let marker = |id: &str, action: &str, session: &str, ts: i64, sender: &str| {
                sion_matrix::EvenementSion {
                    salon: room.into(),
                    event_id: id.into(),
                    type_: transcripts::SESSION_TYPE.into(),
                    sender: sender.into(),
                    ts,
                    content: json!({"action": action, "id": session, "ts": ts, "v": 1}),
                }
            };
            // Marqueur v2 du salon vocal : start sans salon, puis link
            // autoritaire. La projection v1 ci-dessous est ce que l'UI
            // affiche (bannière), elle ne vient jamais du moteur.
            let marker_v2 =
                |id: &str, action: &str, session: &str, target: Option<&str>, ts: i64, sender: &str| {
                    let mut content = json!({"action": action, "id": session, "ts": ts, "v": 1});
                    if let Some(target) = target {
                        content["room"] = json!(target);
                        content["parent"] = json!(room);
                    }
                    sion_matrix::EvenementSion {
                        salon: room.into(),
                        event_id: id.into(),
                        type_: crate::transcription::V2_MARKER_EVENT_TYPE.into(),
                        sender: sender.into(),
                        ts,
                        content,
                    }
                };
            let segment = |id: &str, session: Option<&str>, sender: &str, t0: i64, text: &str| {
                let mut content = json!({"text": text, "t0": t0, "t1": t0 + 2400, "v": 1});
                if let Some(session) = session {
                    content["session"] = json!(session);
                }
                sion_matrix::EvenementSion {
                    salon: room.into(),
                    event_id: id.into(),
                    type_: transcripts::TRANSCRIPT_TYPE.into(),
                    sender: sender.into(),
                    ts: t0,
                    content,
                }
            };
            let mut events = Vec::new();
            if scenario.ends_with("-retry") {
                // Un segment déjà reçu en direct doit rester lisible pendant
                // l'échec de la demande d'historique.
                events.push(marker(
                    "$retry-start",
                    "start",
                    "session-retry-live",
                    now - 60 * 60_000,
                    "@camille:sion.test",
                ));
                events.push(segment(
                    "$retry-live",
                    Some("session-retry-live"),
                    "@camille:sion.test",
                    now - 50 * 60_000,
                    "Segment reçu avant l'échec.",
                ));
            } else if scenario.ends_with("-invite") {
                // Aucune réunion en cours : un ancien participant attend un
                // second micro, le ruban du chat doit le nommer et « Rejoindre »
                // ouvrir le module en attente.
                let old = now - 26 * 3600_000;
                events.push(marker(
                    "$invite-old-start",
                    "start",
                    "session-invite-old",
                    old,
                    "@lou:sion.test",
                ));
                events.push(segment(
                    "$invite-old-1",
                    Some("session-invite-old"),
                    "@lou:sion.test",
                    old + 60_000,
                    "Ancienne réunion terminée.",
                ));
                events.push(marker(
                    "$invite-old-end",
                    "end",
                    "session-invite-old",
                    old + 20 * 60_000,
                    "@lou:sion.test",
                ));
                for (index, sender, text, hours) in [
                    ("$invite-legacy-1", "@lou:sion.test", "Ligne isolée 1.", 4),
                    ("$invite-legacy-2", "@camille:sion.test", "Ligne isolée 2.", 3),
                    ("$invite-legacy-3", "@alex:sion.test", "Ligne isolée 3.", 2),
                ] {
                    events.push(segment(
                        index,
                        None,
                        sender,
                        now - hours * 3600_000,
                        text,
                    ));
                }
                self.voice.armed_peers = vec!["@alex:sion.test".into()];
            } else if !scenario.ends_with("-armed") {
                events.push(marker_v2(
                    "$live-v2-start",
                    "start",
                    "session-live",
                    None,
                    now - 6 * 60_000,
                    "@camille:sion.test",
                ));
                events.push(marker_v2(
                    "$live-v2-link",
                    "link",
                    "session-live",
                    Some("!preview-session:sion.test"),
                    now - 6 * 60_000 + 1_500,
                    "@camille:sion.test",
                ));
                // Projection d'affichage du lien, identique à ce que produit
                // `marker_as_session_event` sur le flux live.
                events.push(marker(
                    "$live-start",
                    "start",
                    "session-live",
                    now - 6 * 60_000 + 1_500,
                    "@camille:sion.test",
                ));
                events.push(segment(
                    "$live-1",
                    Some("session-live"),
                    "@camille:sion.test",
                    now - 5 * 60_000,
                    "Ouverture de la réunion et tour de table.",
                ));
                events.push(segment(
                    "$live-2",
                    Some("session-live"),
                    "@alex:sion.test",
                    now - 4 * 60_000,
                    "Le point sur les invitations est prêt.",
                ));
                events.push(segment(
                    "$live-3",
                    Some("session-live"),
                    "@camille:sion.test",
                    now - 3 * 60_000,
                    "Prochaine étape : relire le compte-rendu.",
                ));
                // Scénarios de suppression : un segment et un résumé qui
                // m'appartiennent, pour prouver que « Retirer ma
                // participation » ne redacte que mes ids.
                if scenario.contains("-delete") {
                    events.push(segment(
                        "$live-mine",
                        Some("session-live"),
                        "@apercu:sion.test",
                        now - 2 * 60_000,
                        "Mon propre segment à retirer.",
                    ));
                    events.push(sion_matrix::EvenementSion {
                        salon: room.into(),
                        event_id: "$live-mine-summary".into(),
                        type_: "com.sion.transcript.summary".into(),
                        sender: "@apercu:sion.test".into(),
                        ts: now - 90_000,
                        content: json!({
                            "session": "session-live",
                            "text": "Mon résumé à retirer.",
                            "lang": "fr",
                            "complete": true,
                            "from_ts": now - 6 * 60_000,
                            "to_ts": now,
                            "generated_at": now - 90_000,
                            "v": 1,
                        }),
                    });
                }
                // Session terminée hier.
                let yesterday = now - 26 * 3600_000;
                events.push(marker(
                    "$yesterday-start",
                    "start",
                    "session-yesterday",
                    yesterday,
                    "@lou:sion.test",
                ));
                events.push(segment(
                    "$yesterday-1",
                    Some("session-yesterday"),
                    "@lou:sion.test",
                    yesterday + 60_000,
                    "Discussion sur les priorités de la semaine.",
                ));
                events.push(segment(
                    "$yesterday-2",
                    Some("session-yesterday"),
                    "@camille:sion.test",
                    yesterday + 120_000,
                    "Deux décisions sont retenues.",
                ));
                events.push(marker(
                    "$yesterday-end",
                    "end",
                    "session-yesterday",
                    yesterday + 40 * 60_000,
                    "@lou:sion.test",
                ));
                // Cette session est en réalité un salon de session lié : les
                // marqueurs v2 du vocal portent son id et son salon.
                events.push(marker_v2(
                    "$yesterday-v2-start",
                    "start",
                    "session-yesterday",
                    None,
                    yesterday,
                    "@lou:sion.test",
                ));
                events.push(marker_v2(
                    "$yesterday-v2-link",
                    "link",
                    "session-yesterday",
                    Some(session_yesterday),
                    yesterday + 500,
                    "@lou:sion.test",
                ));
                events.push(marker_v2(
                    "$yesterday-v2-end",
                    "end",
                    "session-yesterday",
                    Some(session_yesterday),
                    yesterday + 40 * 60_000,
                    "@lou:sion.test",
                ));
                // Session terminée avant-hier.
                let old = now - 2 * 86_400_000;
                events.push(marker(
                    "$old-start",
                    "start",
                    "session-old",
                    old,
                    "@alex:sion.test",
                ));
                events.push(segment(
                    "$old-1",
                    Some("session-old"),
                    "@alex:sion.test",
                    old + 60_000,
                    "Présentation du prototype.",
                ));
                events.push(segment(
                    "$old-2",
                    Some("session-old"),
                    "@lou:sion.test",
                    old + 90_000,
                    "Questions sur le calendrier.",
                ));
                events.push(marker(
                    "$old-end",
                    "end",
                    "session-old",
                    old + 20 * 60_000,
                    "@alex:sion.test",
                ));
                // Anciennes lignes sans session : visibles uniquement dans le
                // groupe « Anciennes transcriptions » de l'Historique, jamais
                // attribuées à la réunion en cours.
                events.push(segment(
                    "$legacy-1",
                    None,
                    "@lou:sion.test",
                    now - 4 * 3600_000,
                    "Ancien segment sans session 1.",
                ));
                events.push(segment(
                    "$legacy-2",
                    None,
                    "@camille:sion.test",
                    now - 3 * 3600_000 - 30 * 60_000,
                    "Ancien segment sans session 2.",
                ));
                events.push(segment(
                    "$legacy-3",
                    None,
                    "@alex:sion.test",
                    now - 3 * 3600_000,
                    "Ancien segment sans session 3.",
                ));
            } else {
                events.push(segment(
                    "$armed-legacy",
                    None,
                    "@lou:sion.test",
                    now - 30 * 60_000,
                    "Segment isolé sans session.",
                ));
            }
            // Répartition : les segments/sessions d'une réunion v2 vivent dans
            // leur salon de session ; le vocal ne garde que les marqueurs v2 et
            // le legacy v1 (lecture seule).
            let mut voice_events = Vec::new();
            let mut live_events = Vec::new();
            let mut yesterday_events = Vec::new();
            for mut event in events {
                if event.type_ == crate::transcription::V2_MARKER_EVENT_TYPE {
                    voice_events.push(event);
                    continue;
                }
                if event.event_id == "$live-start" {
                    event.content["com.sion.transcript.room"] = json!(session_live);
                    // Projection d'affichage du vocal : elle reste dans son
                    // cache, comme le fait `Event::Sion` en direct.
                    voice_events.push(event);
                    continue;
                }
                let session = event.content["session"]
                    .as_str()
                    .or_else(|| event.content["id"].as_str())
                    .unwrap_or_default();
                match session {
                    "session-live" => live_events.push(event),
                    "session-yesterday" => yesterday_events.push(event),
                    _ => voice_events.push(event),
                }
            }
            // Projection du lien d'hier, comme `marker_as_session_event` :
            // l'id et le salon restent connus sans charger le salon.
            voice_events.push(sion_matrix::EvenementSion {
                salon: room.into(),
                event_id: "$yesterday-link-projection".into(),
                type_: transcripts::SESSION_TYPE.into(),
                sender: "@lou:sion.test".into(),
                ts: now - 26 * 3600_000 + 500,
                content: json!({
                    "action": "start",
                    "id": "session-yesterday",
                    "ts": now - 26 * 3600_000,
                    "v": 1,
                    "com.sion.transcript.room": session_yesterday,
                }),
            });
            // Résumé publié partiel : il doit s'afficher avec son badge et
            // entrer dans l'export Markdown, sans jamais passer par le chat.
            yesterday_events.push(sion_matrix::EvenementSion {
                salon: session_yesterday.into(),
                event_id: "$yesterday-summary".into(),
                type_: "com.sion.transcript.summary".into(),
                sender: "@lou:sion.test".into(),
                ts: now - 25 * 3600_000,
                content: json!({
                    "session": "session-yesterday",
                    "text": "## Résumé publié\n\nDécisions de la réunion d'hier.",
                    "lang": "fr",
                    "complete": false,
                    "from_ts": now - 26 * 3600_000,
                    "to_ts": now - 25 * 3600_000,
                    "generated_at": now - 25 * 3600_000,
                    "v": 1,
                }),
            });
            self.transcripts.insert(room.into(), voice_events);
            self.transcripts.insert(session_live.into(), live_events);
            self.transcripts
                .insert(session_yesterday.into(), yesterday_events);
            self.transcript_history.clear();
        }
        if let Some(scenario) = scenario.strip_prefix("parity-") {
            self.preferences.panels.clear();
            self.notice = None;
            // Module Transcription : le même renderer sert la colonne de
            // 280 px et la bande courte du haut ; le menu ⋯ doit sortir de la
            // bande.
            if scenario.starts_with("transcript")
                && !scenario.ends_with("-invite")
                && !scenario.ends_with("-active-banner")
            {
                self.preferences.panels = vec!["transcription".into()];
                let (zone, size) = if scenario.contains("band") {
                    ("top", 100.)
                } else {
                    ("right", 280.)
                };
                self.preferences
                    .panel_positions
                    .insert("transcription".into(), zone.into());
                self.preferences.layout.set_size(zone, size);
            }
            // Galerie Voix : le bloc de fixture plus haut a posé les sons, la
            // position et la taille du module ; ce `clear()` générique les
            // retirait, donc l'onglet Voix et la galerie n'étaient jamais
            // montés. On remet uniquement le module.
            if scenario.starts_with("board-voices") {
                self.preferences.panels = vec!["soundboard".into()];
            }
            // Autocomplétion du composeur : mêmes données que les autres
            // scénarios de conversation (membres Camille, Alex, Aperçu, Lou,
            // Sam), composeur vide et focalisable par le harnais.
            if scenario.starts_with("autocomplete") && scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
            // Deux modules empilés dans une colonne latérale à sa largeur
            // minimale (300 px) : c'est là que l'en-tête doit céder par
            // ellipse du titre et non se peindre par-dessus le compteur.
            let top_boards = matches!(scenario, "boards-top" | "boards-top-en");
            if top_boards || matches!(scenario, "boards-stack" | "boards-stack-en") {
                if scenario.ends_with("-en") {
                    self.preferences.language = "en".into();
                    crate::i18n::apply("en");
                }
                #[cfg(feature = "native-voice")]
                {
                    self.voice.room = Some("!preview-3:sion.test".into());
                }
                self.preferences.panels = vec!["soundboard".into(), "memeboard".into()];
                let zone = if top_boards { "top" } else { "right" };
                for panel in ["soundboard", "memeboard"] {
                    self.preferences
                        .panel_positions
                        .insert(panel.into(), zone.into());
                }
                self.preferences
                    .layout
                    .set_size(zone, if top_boards { 164. } else { 300. });
                self.board_can_upload = true;
                // Autant d'entrées que dans la capture qui a révélé le défaut :
                // la pastille doit être large pour que le titre doive céder.
                self.sounds = (0..225)
                    .map(|index| Son {
                        event_id: format!("$sound-stack-{index}"),
                        mxc_url: format!("mxc://sion.test/sound-stack-{index}"),
                        label: format!("Son {index}"),
                        category: if index % 2 == 0 { "Réactions" } else { "Jeux" }.into(),
                        emoji: Some("🔊".into()),
                        body: format!("sound-stack-{index}.ogg"),
                        mimetype: "audio/ogg".into(),
                        size: 42000,
                        duration: Some(2400),
                        sender_id: "@apercu:sion.test".into(),
                        timestamp: 1793952000000,
                        gain: 1.,
                        ref_text: None,
                        avatar_url: None,
                        kind: "sound",
                        tts_model: None,
                    })
                    .collect();
                self.memes = (0..153)
                    .map(|index| Meme {
                        event_id: format!("$meme-stack-{index}"),
                        mxc_url: format!("mxc://sion.test/meme-stack-{index}"),
                        apercu_mxc: None,
                        label: format!("Mème {index}"),
                        category: if index % 2 == 0 { "Réactions" } else { "Jeux" }.into(),
                        emoji: Some("🎬".into()),
                        gain: 1.,
                        duration_ms: Some(3000),
                        largeur: Some(256),
                        hauteur: Some(256),
                        sender_id: "@apercu:sion.test".into(),
                        timestamp: 1793952000000,
                    })
                    .collect();
            }
            // Raccourcis des sons et des mèmes (board_shortcuts.rs) : deux
            // modules à droite, quatre raccourcis posés, celui d'un mème
            // refusé par le système, Couper la soundboard sur Ctrl+F7.
            // Données fictives.
            if scenario == "board-shortcuts" || scenario == "board-shortcuts-en" {
                if scenario.ends_with("-en") {
                    self.preferences.language = "en".into();
                    crate::i18n::apply("en");
                }
                #[cfg(feature = "native-voice")]
                {
                    self.voice.room = Some("!preview-3:sion.test".into());
                }
                self.preferences.panels = vec!["soundboard".into(), "memeboard".into()];
                // Soundboard seule à droite (toutes ses cartes visibles),
                // memeboard dans la bande du bas.
                self.preferences
                    .panel_positions
                    .insert("soundboard".into(), "right".into());
                self.preferences
                    .panel_positions
                    .insert("memeboard".into(), "bottom".into());
                self.preferences.layout.set_size("right", 380.);
                self.board_can_upload = true;
                let sounds = [
                    ("Applaudissements", "👏"),
                    ("Bravo !", "🎉"),
                    ("Mission accomplie", "🏁"),
                    ("Roulement de tambour", "🥁"),
                    ("Fanfare", "🎺"),
                    ("Rires", "😂"),
                ];
                self.sounds = sounds
                    .iter()
                    .enumerate()
                    .map(|(index, (label, emoji))| Son {
                        event_id: format!("$sound-sc-{index}"),
                        mxc_url: format!("mxc://sion.test/sound-sc-{index}"),
                        label: (*label).into(),
                        category: "Réactions".into(),
                        emoji: Some((*emoji).into()),
                        body: format!("sound-sc-{index}.ogg"),
                        mimetype: "audio/ogg".into(),
                        size: 42000,
                        duration: Some(2400),
                        sender_id: "@apercu:sion.test".into(),
                        timestamp: 1793952000000,
                        gain: 1.,
                        ref_text: None,
                        avatar_url: None,
                        kind: "sound",
                        tts_model: None,
                    })
                    .collect();
                let memes = [("Ça alors !", "😮"), ("Victoire", "🏆"), ("Bof", "😐"), ("Oups", "🙈")];
                self.memes = memes
                    .iter()
                    .enumerate()
                    .map(|(index, (label, emoji))| Meme {
                        event_id: format!("$meme-sc-{index}"),
                        mxc_url: format!("mxc://sion.test/meme-sc-{index}"),
                        apercu_mxc: None,
                        label: (*label).into(),
                        category: "Réactions".into(),
                        emoji: Some((*emoji).into()),
                        gain: 1.,
                        duration_ms: Some(3000),
                        largeur: Some(256),
                        hauteur: Some(256),
                        sender_id: "@apercu:sion.test".into(),
                        timestamp: 1793952000000,
                    })
                    .collect();
                let shortcut = |id: &str, meme: bool, key: &str, label: &str| {
                    crate::config::BoardShortcut {
                        id: id.into(),
                        meme,
                        key: key.into(),
                        label: label.into(),
                    }
                };
                self.preferences.board_shortcuts = vec![
                    shortcut("$sound-sc-0", false, "ctrl-1", "Applaudissements"),
                    shortcut("$sound-sc-1", false, "ctrl-2", "Bravo !"),
                    shortcut("$sound-sc-2", false, "f6", "Mission accomplie"),
                    shortcut("$meme-sc-1", true, "ctrl-4", "Victoire"),
                ];
                self.preferences.soundboard_shortcut = "ctrl-f7".into();
                self.refused_shortcuts =
                    vec![crate::shortcuts::board_action(true, "$meme-sc-1")];
            }
            #[cfg(feature = "native-voice")]
            if scenario.starts_with("soundboard") || scenario.starts_with("memeboard") {
                self.voice.room = Some("!preview-3:sion.test".into());
                let panel = if scenario.starts_with("memeboard") {
                    "memeboard"
                } else {
                    "soundboard"
                };
                self.preferences.panels = vec![panel.into()];
                self.preferences.panel_positions.insert(
                    panel.into(),
                    if scenario.ends_with("bottom") {
                        "bottom"
                    } else {
                        "right"
                    }
                    .into(),
                );
                self.preferences.meme_volume = 0.5;
                self.board_sliders[1].update(cx, |slider, cx| slider.set_value(0.5, window, cx));
                let thumbnail = "mxc://sion.test/meme-preview";
                let mut image =
                    image::load_from_memory(include_bytes!("../../../public/branding/favicon.png"))
                        .unwrap()
                        .into_rgba8();
                for pixel in image.pixels_mut() {
                    pixel.0.swap(0, 2);
                }
                self.images.insert(
                    thumbnail.into(),
                    Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
                );
                for (i, label) in ["Ça alors !", "Victoire", "On y va", "Pause café"]
                    .into_iter()
                    .enumerate()
                {
                    self.memes.push(Meme {
                        event_id: format!("$meme-{i}"),
                        mxc_url: format!("mxc://sion.test/meme-{i}"),
                        apercu_mxc: Some(thumbnail.into()),
                        label: label.into(),
                        category: if i % 2 == 1 { "Jeux" } else { "Réactions" }.into(),
                        emoji: Some("🎬".into()),
                        gain: 1.,
                        duration_ms: Some(3000),
                        largeur: Some(256),
                        hauteur: Some(256),
                        sender_id: "@apercu:sion.test".into(),
                        timestamp: 1793952000000,
                    });
                }
                self.preferences.sound_volume = 0.2;
                self.board_sliders[0].update(cx, |slider, cx| slider.set_value(0.2, window, cx));
            }
            if let Some(details) = self.details.get_mut(&room) {
                Arc::make_mut(details).moi = 0;
            }
            // Les captures de conversation montrent un membre ordinaire ; les
            // deux scénarios de gestion du salon, eux, exigent les droits que
            // la page et la fenêtre vérifient.
            if matches!(
                scenario,
                "room-management" | "room-management-en" | "room-settings" | "room-settings-en"
            ) {
                if let Some(details) = self.details.get_mut(&room) {
                    Arc::make_mut(details).moi = 100;
                }
            }
            self.composer.update(cx, |input, cx| {
                input.set_placeholder("Message #Général", window, cx)
            });
            // `parity-threads-dive` : le fil de Camille ouvert dès le départ,
            // comme s'il l'avait été avant le message de Sam (la pastille
            // « 1 nouveau message dans … » le montre).
            if scenario == "threads-dive" {
                self.open_thread("$threads-0".into(), false, window, cx);
                self.thread_panel.room_seen = Some("$threads-3".into());
            }
            match scenario {
                "rail" => self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Rail,
                "hidden" => {
                    self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Hidden
                }
                "sidebar-right" => self.preferences.layout.sidebar_side = "right".into(),
                // Les réglages de disposition vivent désormais dans
                // Paramètres → Général : le scénario ouvre cet onglet.
                "disposition" | "disposition-en" => {
                    if scenario.ends_with("-en") {
                        self.preferences.language = "en".into();
                        crate::i18n::apply("en");
                    }
                    self.open_page(Page::Appearance, window, cx);
                }
                _ => {}
            }
            if let Some(zone) = scenario.strip_prefix("nav-") {
                self.preferences.layout.navigation_position = zone.into();
            }
        }
        #[cfg(feature = "native-voice")]
        if !scenario.starts_with("parity-")
            && self
                .preferences
                .panels
                .iter()
                .any(|panel| matches!(panel.as_str(), "soundboard" | "memeboard"))
        {
            self.voice.room = Some("!preview-3:sion.test".into());
        }
        if scenario == "parity-image-load" {
            let origin =
                std::env::var("SION_GPUI_TEST_IMAGE_ORIGIN").expect("serveur local de test");
            assert!(origin.starts_with("http://127.0.0.1:"));
            self.notice = None;
            self.preferences.panels = vec!["memeboard".into()];
            #[cfg(feature = "native-voice")]
            {
                self.voice.room = Some("!preview-3:sion.test".into());
            }
            for (i, room) in self.rooms.iter_mut().enumerate() {
                room.icon = Some(format!("{origin}/avatar-{i}.webp"));
            }
            self.profile_avatar = Some(format!("{origin}/profile.webp"));
            let entry_count = std::env::var("SION_GPUI_TEST_BOARD_ENTRIES")
                .ok()
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(160)
                .clamp(1, 10_000);
            self.memes = (0..entry_count)
                .map(|i| Meme {
                    event_id: format!("$load-{i}"),
                    mxc_url: format!("{origin}/movie-{i}.webm"),
                    apercu_mxc: Some(format!("{origin}/thumbnail-{i}.webp")),
                    label: if i % 4 == 0 {
                        "WATER SPRAY CHALLENGE 🦜 #FunnyBird #BirdPARTY un titre très long avec beaucoup de mots".into()
                    } else if i % 4 == 1 {
                        "UnTitreExtrêmementLongSansEspacePourVérifierLeRetourALaLigneEtLaLimiteDeDeuxLignes".into()
                    } else { format!("Image {i}") },
                    category: "Images".into(),
                    emoji: Some("🎬".into()),
                    gain: 1.,
                    duration_ms: Some(3000),
                    largeur: Some(1280),
                    hauteur: Some(720),
                    sender_id: "@apercu:sion.test".into(),
                    timestamp: 1793952000000,
                })
                .collect();
        }
        if matches!(
            scenario,
            "parity-large-members"
                | "parity-members-band-large"
                | "parity-members-band-large-bottom"
                | "parity-members-columns-large"
        ) {
            self.notice = None;
            self.preferences.panels = vec!["members".into()];
            let details = Arc::make_mut(self.details.get_mut(&room).unwrap());
            details.moi = 0;
            details.membres = (0..1500)
                .map(|i| sion_matrix::MembreSalon {
                    user_id: format!("@member-{i:04}:sion.test"),
                    display_name: format!("Membre {i:04}"),
                    avatar_url: None,
                    power_level: 0,
                    presence: Some(if i % 3 == 0 { "online" } else { "offline" }.into()),
                })
                .collect();
        }
        if scenario == "parity-large-members" {
            let event = self.timelines[&room]
                .messages
                .last()
                .unwrap()
                .event_id
                .clone();
            self.receipts.insert(
                room.clone(),
                LecturesSalon {
                    salon: room.clone(),
                    lectures: BTreeMap::from([(
                        event,
                        (0..1500)
                            .map(|i| sion_matrix::Personne {
                                id: format!("@reader-{i}:sion.test"),
                                nom: format!("Lecteur {i}"),
                                avatar: None,
                            })
                            .collect(),
                    )]),
                },
            );
        }
        if scenario == "parity-member-menu-admin" {
            Arc::make_mut(self.details.get_mut(&room).unwrap()).moi = 100;
        }
        if scenario == "parity-member-menu-admin" || scenario.starts_with("parity-members-band") {
            // Bannière 1500×500 (sortie de l'éditeur) : le menu doit la
            // montrer en 3:1 exact, sans que sa taille propre l'agrandisse.
            let bitmap = image::RgbaImage::from_fn(1500, 500, |x, y| {
                image::Rgba([(40 + x / 8) as u8, (60 + y / 4) as u8, 150, 255])
            });
            self.images.insert(
                super::member_menu::PREVIEW_BANNER.into(),
                Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)])),
            );
        }
        if scenario.starts_with("parity-members-band") || scenario == "parity-wave" {
            self.notice = None;
            self.preferences.panels = vec!["members".into()];
            let zone = if scenario.ends_with("bottom") {
                "bottom"
            } else {
                "top"
            };
            self.preferences
                .panel_positions
                .insert("members".into(), zone.into());
            self.preferences.layout.set_size(zone, 100.);
            self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Rail;
            #[cfg(feature = "native-voice")]
            {
                self.voice.room = Some("!preview-3:sion.test".into());
            }
        }
        // Un groupe tient dans sa colonne, les autres débordent : la barre ne
        // doit apparaître que sur ceux qui ont réellement du contenu dehors.
        if scenario == "parity-members-band-mixed" {
            let details = Arc::make_mut(self.details.get_mut(&room).unwrap());
            details.moi = 0;
            let mut membres = Vec::new();
            for name in ["Camille", "Alex", "Lou"] {
                membres.push(sion_matrix::MembreSalon {
                    user_id: format!("@{}:sion.test", name.to_lowercase()),
                    display_name: name.into(),
                    avatar_url: None,
                    power_level: 0,
                    presence: Some("online".into()),
                });
            }
            for i in 0..2 {
                membres.push(sion_matrix::MembreSalon {
                    user_id: format!("@online-{i}:sion.test"),
                    display_name: format!("En ligne {i}"),
                    avatar_url: None,
                    power_level: 0,
                    presence: Some("online".into()),
                });
            }
            for i in 0..295 {
                membres.push(sion_matrix::MembreSalon {
                    user_id: format!("@offline-{i}:sion.test"),
                    display_name: format!("Hors ligne {i:03}"),
                    avatar_url: None,
                    power_level: 0,
                    presence: Some("offline".into()),
                });
            }
            details.membres = membres;
        }
        // Quatre colonnes verticales : la zone haute dépasse le seuil de la
        // bande compacte (160 px), chaque groupe défile séparément.
        if scenario == "parity-members-columns-large" {
            self.notice = None;
            self.preferences.panels = vec!["members".into()];
            self.preferences
                .panel_positions
                .insert("members".into(), "top".into());
            self.preferences.layout.set_size("top", 320.);
        }
        if scenario == "parity-empty-history" {
            self.notice = None;
            self.preferences.panels.clear();
            self.timelines.get_mut(&room).unwrap().messages.clear();
            self.preferences.active_room = None;
            self.select_room(room.clone(), window, cx);
        }
        if scenario == "parity-poll" {
            self.notice = None;
            self.preferences.panels.clear();
            let template = self.timelines[&room].messages[0].clone();
            let vote = |sender: &str, answers: &[&str]| {
                (
                    sender.to_owned(),
                    answers
                        .iter()
                        .map(|answer| json!(answer))
                        .collect::<Vec<Value>>(),
                )
            };
            let answers = |entries: &[(&str, &str)]| {
                entries
                    .iter()
                    .map(|(id, text)| sion_matrix::ReponseSondage {
                        id: (*id).into(),
                        text: (*text).into(),
                    })
                    .collect::<Vec<_>>()
            };
            // 1. Ouvert, choix multiple, résultats en direct, échéance future.
            let mut ouvert = template.clone();
            ouvert.id = "poll-open".into();
            ouvert.event_id = "$poll-open".into();
            ouvert.sender_id = "@camille:sion.test".into();
            ouvert.user = "Camille".into();
            ouvert.msgtype = Some("m.poll".into());
            ouvert.attachments = None;
            ouvert.reactions = None;
            ouvert.reply_to = None;
            ouvert.poll = Some(sion_matrix::Sondage {
                question: "Quel jour pour la session ?".into(),
                kind: "disclosed",
                max_selections: 3,
                answers: answers(&[
                    ("0", "Vendredi soir"),
                    ("1", "Samedi après-midi"),
                    ("2", "Samedi soir"),
                    ("3", "Dimanche"),
                ]),
                votes: [
                    vote("@camille:sion.test", &["0", "2"]),
                    vote("@alex:sion.test", &["1"]),
                    vote("@apercu:sion.test", &["0"]),
                    vote("@lou:sion.test", &["2"]),
                    vote("@sam:sion.test", &["1"]),
                    vote("@nina:sion.test", &["0"]),
                ]
                .into_iter()
                .collect(),
                ended: false,
                ends_ts: Some(chrono::Utc::now().timestamp_millis() + 86_400_000),
            });
            ouvert.text = "Quel jour pour la session ?".into();
            // 2. Clos et masqué : six votants sur une réponse, donc « +1 ».
            let mut clos = template.clone();
            clos.id = "poll-closed".into();
            clos.event_id = "$poll-closed".into();
            clos.sender_id = "@camille:sion.test".into();
            clos.user = "Camille".into();
            clos.ts = template.ts + 60_000;
            clos.msgtype = Some("m.poll".into());
            clos.attachments = None;
            clos.reactions = None;
            clos.reply_to = None;
            clos.text = "On garde le thème sombre ?".into();
            clos.poll = Some(sion_matrix::Sondage {
                question: "On garde le thème sombre ?".into(),
                kind: "undisclosed",
                max_selections: 1,
                answers: answers(&[("0", "Oui"), ("1", "Non")]),
                votes: [
                    vote("@camille:sion.test", &["0"]),
                    vote("@alex:sion.test", &["0"]),
                    vote("@apercu:sion.test", &["0"]),
                    vote("@lou:sion.test", &["0"]),
                    vote("@sam:sion.test", &["0"]),
                    vote("@nina:sion.test", &["0"]),
                ]
                .into_iter()
                .collect(),
                ended: true,
                ends_ts: Some(template.ts),
            });
            // 3. Écho local en attente : aucun vote ni clôture possible.
            let mut echo = template.clone();
            echo.id = "poll-echo".into();
            echo.event_id = "~poll-echo".into();
            echo.transaction_id = Some("~poll-echo".into());
            echo.sender_id = "@apercu:sion.test".into();
            echo.user = "Aperçu".into();
            echo.ts = template.ts + 120_000;
            echo.msgtype = Some("m.poll".into());
            echo.attachments = None;
            echo.reactions = None;
            echo.reply_to = None;
            echo.text = "Sondage en cours d'envoi".into();
            echo.poll = Some(sion_matrix::Sondage {
                question: "Sondage en cours d'envoi".into(),
                kind: "disclosed",
                max_selections: 1,
                answers: answers(&[("0", "Oui"), ("1", "Non")]),
                votes: Default::default(),
                ended: false,
                ends_ts: None,
            });
            self.timelines.get_mut(&room).unwrap().messages = vec![ouvert, clos, echo];
        }
        if scenario == "parity-chat-attachments" {
            let origin =
                std::env::var("SION_GPUI_TEST_IMAGE_ORIGIN").expect("serveur d’images local");
            assert!(origin.starts_with("http://127.0.0.1:"));
            self.notice = None;
            self.rooms[0].has_voice = true;
            #[cfg(feature = "native-voice")]
            {
                self.voice.room = None;
            }
            self.preferences.panels = vec!["members".into()];
            let template = self.timelines[&room].messages[0].clone();
            self.timelines.get_mut(&room).unwrap().messages = (0..8)
                .map(|i| {
                    let mut message = template.clone();
                    message.id = format!("attachmentcase-{i}");
                    message.event_id = format!("$attachmentcase-{i}");
                    message.ts += i * 360_000;
                    message.text = if i % 2 == 0 {
                        String::new()
                    } else {
                        "Un message après une image, qui doit garder sa propre place.".into()
                    };
                    if i % 2 == 0 {
                        message.attachments = Some(vec![sion_matrix::PieceJointe {
                            id: format!("photo-{i}"),
                            name: "image.png".into(),
                            size: 680_000,
                            mime_type: "image/webp".into(),
                            url: format!("{origin}/attachment-{i}.webp"),
                            thumbnail_url: None,
                            width: Some(1280),
                            height: Some(720),
                        }]);
                    }
                    message
                })
                .collect();
        }
        if matches!(
            scenario,
            "parity-chat-albums"
                | "parity-chat-albums-async"
                | "parity-emoji-reaction-authors-album"
        ) {
            self.notice = None;
            self.preferences.panels.clear();
            let template = self.timelines[&room].messages[0].clone();
            let mut messages = vec![];
            for index in 0..18 {
                let mut message = template.clone();
                message.id = format!("album-{index}");
                message.event_id = format!("$album-{index}");
                message.ts = template.ts + index * 1000;
                message.sender_id = if index < 3 || index > 6 {
                    "@camille:sion.test"
                } else {
                    "@apercu:sion.test"
                }
                .into();
                message.user = if index < 3 || index > 6 {
                    "Camille"
                } else {
                    "Aperçu"
                }
                .into();
                message.text = match index {
                    0 => "Deux images, **une légende** et leurs actions indépendantes.",
                    2 | 6 => "Un message séparé de l'album.",
                    3 => "Portraits et paysages dans la même mosaïque.",
                    _ => "",
                }
                .into();
                message.attachments = None;
                message.reactions = None;
                message.reply_to = None;
                message.poll = None;
                if !matches!(index, 2 | 6) {
                    let (width, height) = match index % 3 {
                        0 => (800, 450),
                        1 => (450, 800),
                        _ => (400, 400),
                    };
                    let mut url = format!("mxc://sion.test/album-{index}");
                    let bitmap = image::RgbaImage::from_fn(width, height, |x, y| {
                        image::Rgba([
                            (45 + (index * 25) % 170) as u8,
                            (75 + (x / 8) % 140) as u8,
                            (50 + (y / 8) % 160) as u8,
                            255,
                        ])
                    });
                    // Copie réelle sous Xvfb : une image du profil traverse
                    // `Action::CopyImage` sans session Matrix (`local:`), donc
                    // le libellé de confirmation est vérifiable. Les autres
                    // images restent des `mxc://` pour la galerie.
                    if index == 1 && !scenario.ends_with("-async") {
                        let dossier = self.backend.directory.join("cache/imports");
                        std::fs::create_dir_all(&dossier).unwrap();
                        let chemin = dossier.join("album-copy-1.png");
                        bitmap.save(&chemin).unwrap();
                        url = format!("local:{}", chemin.display());
                    }
                    self.images.insert(
                        url.clone(),
                        Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)])),
                    );
                    message.attachments = Some(vec![sion_matrix::PieceJointe {
                        id: format!("album-image-{index}"),
                        name: format!("Image {index}.png"),
                        size: 30_000,
                        mime_type: "image/png".into(),
                        url,
                        thumbnail_url: None,
                        width: Some(width.into()),
                        height: Some(height.into()),
                    }]);
                    if scenario.ends_with("-async") {
                        let origin = std::env::var("SION_GPUI_TEST_IMAGE_ORIGIN")
                            .expect("serveur local d'images");
                        assert!(origin.starts_with("http://127.0.0.1:"));
                        let image = &mut message.attachments.as_mut().unwrap()[0];
                        image.thumbnail_url = Some(image.url.clone());
                        image.url = format!("{origin}/album-{index}.png");
                    }
                    if index == 1 {
                        message.reactions = Some(if scenario
                            == "parity-emoji-reaction-authors-album"
                        {
                            vec![
                                sion_matrix::Reaction {
                                    emoji: "🎉".into(),
                                    count: 2,
                                    user_ids: vec![
                                        "@camille:sion.test".into(),
                                        "@fantome:sion.test".into(),
                                    ],
                                    event_ids: BTreeMap::new(),
                                },
                                sion_matrix::Reaction {
                                    emoji: "🤣".into(),
                                    count: 2,
                                    user_ids: vec![
                                        "@apercu:sion.test".into(),
                                        "@inconnu:sion.test".into(),
                                    ],
                                    event_ids: BTreeMap::new(),
                                },
                            ]
                        } else {
                            vec![sion_matrix::Reaction {
                                emoji: "🎉".into(),
                                count: 2,
                                user_ids: vec![
                                    "@camille:sion.test".into(),
                                    "@apercu:sion.test".into(),
                                ],
                                event_ids: BTreeMap::new(),
                            }]
                        });
                    }
                }
                messages.push(message);
            }
            self.timelines.get_mut(&room).unwrap().messages = messages;
            self.receipts.insert(
                room.clone(),
                LecturesSalon {
                    salon: room.clone(),
                    lectures: BTreeMap::from([(
                        "$album-1".into(),
                        vec![sion_matrix::Personne {
                            id: "@alex:sion.test".into(),
                            nom: "Alex".into(),
                            avatar: None,
                        }],
                    )]),
                },
            );
            cx.bind_keys([
                KeyBinding::new("f2", PreviewAlbumJump, Some("Sion")),
                KeyBinding::new("f3", PreviewAlbumRemove, Some("Sion")),
                KeyBinding::new("f4", PreviewAlbumEdit, Some("Sion")),
                KeyBinding::new("f5", PreviewAlbumAppend, Some("Sion")),
                KeyBinding::new("f6", PreviewHistory, Some("Sion")),
                KeyBinding::new("f7", PreviewBackgroundTraffic, Some("Sion")),
            ]);
        }
        if scenario == "parity-emoji-reaction-authors" {
            self.notice = None;
            self.preferences.panels.clear();
            let message = self
                .timelines
                .get_mut(&room)
                .unwrap()
                .messages
                .iter_mut()
                .find(|message| message.id == "preview-4")
                .expect("message de contrôle des réactions");
            message.reactions = Some(vec![
                sion_matrix::Reaction {
                    emoji: "🎉".into(),
                    count: 2,
                    user_ids: vec![
                        "@camille:sion.test".into(),
                        "@fantome:sion.test".into(),
                    ],
                    event_ids: BTreeMap::new(),
                },
                sion_matrix::Reaction {
                    emoji: "🤣".into(),
                    count: 2,
                    user_ids: vec![
                        "@apercu:sion.test".into(),
                        "@inconnu:sion.test".into(),
                    ],
                    event_ids: BTreeMap::new(),
                },
            ]);
        }
        if scenario.starts_with("parity-chat-link-preview") {
            self.notice = None;
            self.preferences.panels.clear();
            self.preferences.link_previews = true;
            self.preferences.preview_source = crate::links::PreviewSourceSetting::ServerThenClient;
            if scenario.ends_with("-encrypted") {
                if let Some(details) = self.details.get_mut(&room) {
                    Arc::make_mut(details).encryption = Some("m.megolm.v1.aes-sha2".into());
                }
            }
            let url = std::env::var("SION_PREVIEW_LINK_URL")
                .unwrap_or_else(|_| "https://example.org/apercu".into());
            let mut message = self.timelines[&room].messages[0].clone();
            message.id = "link-preview-0".into();
            message.event_id = "$link-preview-0".into();
            message.text = format!("Un lien à prévisualiser : {url}");
            message.attachments = None;
            message.poll = None;
            message.reactions = None;
            message.reply_to = None;
            self.timelines.get_mut(&room).unwrap().messages = vec![message];
        }
        if scenario == "parity-chat-images" {
            self.notice = None;
            self.preferences.panels.clear();
            let template = self.timelines[&room].messages[0].clone();
            let mut messages = vec![];
            for (index, (width, height, metadata)) in [
                (1200, 300, Some((1200, 300))),
                (300, 1200, Some((300, 1200))),
                (120, 60, Some((120, 60))),
                (400, 400, None),
                (400, 400, Some((0, -2))),
            ]
            .into_iter()
            .enumerate()
            {
                let url = format!("mxc://sion.test/compact-{index}");
                let bitmap = image::RgbaImage::from_fn(width, height, |x, y| {
                    image::Rgba([
                        (70 + (x / 8) % 120) as u8,
                        (95 + (y / 8) % 100) as u8,
                        165,
                        255,
                    ])
                });
                self.images.insert(
                    url.clone(),
                    Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)])),
                );
                let mut message = template.clone();
                message.id = format!("compact-{index}");
                message.event_id = format!("$compact-{index}");
                message.ts += index as i64 * 360_000;
                message.sender_id = if index % 2 == 0 {
                    "@apercu:sion.test"
                } else {
                    "@camille:sion.test"
                }
                .into();
                message.user = if index % 2 == 0 { "Aperçu" } else { "Camille" }.into();
                message.text = if index == 2 {
                    "Une légende **sous** l'image."
                } else {
                    ""
                }
                .into();
                message.reactions = None;
                message.reply_to = None;
                message.poll = None;
                message.attachments = Some(vec![sion_matrix::PieceJointe {
                    id: format!("compact-image-{index}"),
                    name: format!("photo-{index}.png"),
                    size: 30_000,
                    mime_type: "image/png".into(),
                    url,
                    thumbnail_url: None,
                    width: metadata.map(|(w, _)| w),
                    height: metadata.map(|(_, h)| h),
                }]);
                messages.push(message);
            }
            self.timelines.get_mut(&room).unwrap().messages = messages;
        }
        if matches!(
            scenario,
            "parity-chat-documents" | "parity-history-scroll" | "parity-history-scroll-en"
        ) {
            self.notice = None;
            self.preferences.panels.clear();
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
            let long = scenario.starts_with("parity-history-scroll");
            let template = self.timelines[&room].messages[0].clone();
            self.timelines.get_mut(&room).unwrap().messages = (0..if long {80} else {12}).map(|i| {
                let mut message = template.clone();
                message.id = format!("documents-{i}");
                message.event_id = format!("$documents-{i}");
                message.ts += i * 360_000;
                if i % 2 == 0 { message.sender_id = "@apercu:sion.test".into(); message.user = "Aperçu".into(); }
                message.text = match i % 4 {
                    0 => String::new(),
                    1 => "```rust\nfn main() {\n    println!(\"Un bloc lisible\");\n}\n```\n\nUn paragraphe après le code.".into(),
                    2 => "```\nun_bloc_de_code_sans_langage_avec_une_ligne_très_longue_et_des_caractères_qui_ne_doivent_pas_se_superposer\nDeuxième ligne\n```".into(),
                    _ => "Un message court après un fichier ou un bloc de code.".into(),
                };
                if i % 4 == 0 {
                    message.attachments = Some(vec![sion_matrix::PieceJointe {
                        id: format!("file-{i}"), name: "application-avec-un-nom-long-pour-la-disposition.zip".into(), size: 3_670_000,
                        mime_type: "application/zip".into(), url: "mxc://sion.test/document".into(), thumbnail_url: None, width: None, height: None,
                    }]);
                    message.reactions = Some(vec![sion_matrix::Reaction {
                        emoji: "🤣".into(), count: 1, user_ids: vec!["@camille:sion.test".into()], event_ids: BTreeMap::new(),
                    }]);
                }
                message
            }).collect();
            // F8 servait d'injecteur de message entrant, mais c'est aussi le
            // raccourci de sourdine par défaut (`config.rs` `mute_shortcut`) :
            // sans champ de saisie focalisé, `on_key_down` consomme la touche
            // (`cx.stop_propagation`) et l'action n'arrivait plus. Le canal de
            // commandes de l'aperçu, déjà utilisé par les espaces, les salons
            // et le compte, pilote donc l'injection.
            let command = self.backend.directory.join("preview-chat-command.json");
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let Ok(bytes) = std::fs::read(&command) else {
                        continue;
                    };
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                        continue;
                    };
                    let _ = std::fs::remove_file(&command);
                    if view
                        .update_in(cx, |this, window, cx| {
                            if value["action"] == "incoming" {
                                this.preview_chat_incoming(window, cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
            cx.bind_keys([
                KeyBinding::new("f6", PreviewHistory, Some("Sion")),
                KeyBinding::new("f7", PreviewBackgroundTraffic, Some("Sion")),
            ]);
        }
        if let Some(kind) = scenario.strip_prefix("parity-viewer-") {
            let (width, height) = match kind {
                "portrait" => (500, 2000),
                "landscape" => (2000, 500),
                "small" => (180, 90),
                _ => panic!("viewer fixture"),
            };
            let bitmap = image::RgbaImage::from_fn(width, height, |x, y| {
                image::Rgba([(x % 200) as u8, (y % 200) as u8, 90, 255])
            });
            self.notice = None;
            self.overlay = Some(Overlay {
                title: "Image de test.png".into(),
                kind: OverlayKind::Image {
                    image: Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)])),
                    name: "Image de test.png".into(),
                },
                room: String::new(),
                target: "mxc://sion.test/viewer".into(),
                fields: vec![],
                flags: BTreeMap::new(),
                data: Value::Null,
                request: None,
                error: None,
                success: None,
            });
            let _ = std::fs::write(
                self.backend.directory.join("preview-viewer.json"),
                json!({"width":width,"height":height}).to_string(),
            );
        }
        if scenario.starts_with("parity-chat-formatted") {
            // `formatted_body` Element : le HTML prime sur le texte (règle de
            // `MarkdownRenderer.tsx`), la mention devient une pastille, un
            // HTML vide retombe sur le texte et `mx-reply` disparaît.
            self.notice = None;
            self.preferences.panels.clear();
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
            let template = self.timelines[&room].messages[0].clone();
            let bodies: [(&str, Option<&str>); 5] = [
                (
                    "@picsou : bonjour tout le monde",
                    Some("<p>Bonjour <a href=\"https://matrix.to/#/@picsou:sion.test\">picsou</a>, <strong>tout</strong> le monde <em>ici</em>.</p>"),
                ),
                (
                    "voici le code (texte brut sans bloc)",
                    Some("<p>voici le code :</p><pre><code class=\"language-rust\">fn main() {\n    println!(\"html\");\n}</code></pre>"),
                ),
                ("Texte de repli **gras** quand le HTML est vide.", Some("")),
                (
                    "réponse sans citation",
                    Some("<mx-reply><blockquote><a href=\"https://matrix.to/#/@ancien:sion.test\">ancien</a> citation retirée</blockquote></mx-reply><p>réponse sans citation</p>"),
                ),
                (
                    "liste et lien",
                    Some("<blockquote><p>citation</p></blockquote><ul><li>un</li><li>deux</li></ul><p><a href=\"https://example.com\">lien</a> <script>alert(1)</script>fin</p>"),
                ),
            ];
            self.timelines.get_mut(&room).unwrap().messages = bodies
                .iter()
                .enumerate()
                .map(|(index, (text, html))| {
                    let mut message = template.clone();
                    message.id = format!("formatted-{index}");
                    message.event_id = format!("$formatted-{index}");
                    message.ts += index as i64 * 60_000;
                    message.sender_id = "@camille:sion.test".into();
                    message.user = "Camille".into();
                    message.text = (*text).into();
                    message.formatted_body = html.map(str::to_owned);
                    message.attachments = None;
                    message.reactions = None;
                    message.poll = None;
                    message.reply_to = None;
                    message.edited = None;
                    message
                })
                .collect();
        }
        if matches!(
            scenario,
            "parity-chat-attachments"
                | "parity-chat-images"
                | "parity-chat-albums"
                | "parity-chat-albums-async"
                | "parity-empty-history"
                | "parity-chat-documents"
                | "parity-chat-formatted"
                | "parity-chat-formatted-en"
                | "parity-chat-link-preview"
                | "parity-chat-link-preview-encrypted"
                | "parity-history-scroll"
                | "parity-history-scroll-en"
                | "parity-poll"
                | "parity-emoji-reaction-authors"
                | "parity-emoji-reaction-authors-album"
        ) {
            self.refresh_list();
        }
        if scenario == "parity-edit-meme" {
            let mut other = self.memes[0].clone();
            other.event_id = "$other-meme".into();
            other.category = "Films".into();
            self.memes.push(other);
        }
        if scenario.starts_with("parity-emoji-") {
            self.preferences.recent_emojis = ["😆", "🐣", "🖕", "📈", "🎉", "🕺", "🚫", "💩"]
                .into_iter()
                .map(str::to_owned)
                .collect();
            self.preferences.emoji_counts.clear();
        }
        if scenario.starts_with("parity-import-") {
            #[cfg(feature = "native-voice")]
            {
                self.voice.room = Some("!preview-3:sion.test".into());
            }
            // Fixture yt-dlp déterministe : présente pour les scénarios
            // d'analyse/téléchargement, absente quand le check veut prouver le
            // bouton « Installer yt-dlp ».
            let ytdlp = std::env::var("SION_GPUI_TEST_YTDLP")
                .unwrap_or_else(|_| "/nonexistent/yt-dlp".into());
            self.preferences.ytdlp_path = ytdlp.clone();
            crate::tools::set("yt-dlp", ytdlp);
            let meme = scenario.contains("meme");
            if scenario.ends_with("-en") {
                self.preferences.language = "en".into();
                crate::i18n::apply("en");
            }
            self.board = Some("!preview-board:sion.test".into());
            self.board_can_upload = true;
            self.board_category[usize::from(meme)] = "Jeux".into();
            self.preferences.panels = vec![if meme {
                "memeboard"
            } else {
                "soundboard"
            }
            .into()];
        }
        if scenario == "parity-inline-video" {
            let path = PathBuf::from(
                std::env::var_os("SION_GPUI_PREVIEW_VIDEO").expect("local video fixture"),
            );
            assert!(path.is_file() && std::fs::metadata(&path).unwrap().len() < 100 * 1024 * 1024);
            std::fs::copy(path, self.backend.directory.join("inline-fixture.mkv")).unwrap();
            let timeline = self.timelines.get_mut(&room).unwrap();
            let base = timeline.messages[0].clone();
            timeline.messages = (0..50)
                .map(|i| {
                    let mut message = base.clone();
                    message.id = format!("inline-{i}");
                    message.event_id = format!("$inline-{i}");
                    message.text = format!("Message de contrôle {i} après la vidéo.");
                    message.ts += i * 60000;
                    if i == 48 {
                        message.text = "Une vidéo lue dans le message.".into();
                        message.attachments = Some(vec![sion_matrix::PieceJointe {
                            id: "inline-file".into(),
                            name: "Vidéo locale de contrôle.mkv".into(),
                            mime_type: "video/x-matroska".into(),
                            size: 123456,
                            url: "mxc://sion.test/inline-video".into(),
                            thumbnail_url: None,
                            width: Some(320),
                            height: Some(180),
                        }]);
                    }
                    message
                })
                .collect();
            self.refresh_list();
        }
        // Une voix Opus en `.ogx` (comme les synthèses vocales reçues), une
        // tonalité AAC et une vidéo : carte de son, un seul média à la fois,
        // fenêtre du lecteur. Fichiers locaux, aucune requête réseau.
        if scenario == "parity-chat-audio" {
            let directory = self.backend.directory.clone();
            if let Some(video) = std::env::var_os("SION_GPUI_PREVIEW_VIDEO") {
                std::fs::copy(video, directory.join("inline-fixture.mkv")).unwrap();
            }
            let tone = PathBuf::from(
                std::env::var_os("SION_GPUI_PREVIEW_AUDIO").expect("local audio fixture"),
            );
            std::fs::copy(&tone, directory.join("audio-tone.m4a")).unwrap();
            let ogg = directory.join("audio-voix.ogg");
            crate::video_loader::available()
                .expect("module vidéo natif")
                .encode_audio(
                    &tone,
                    &ogg,
                    "opus",
                    64,
                    0,
                    0,
                    &std::sync::atomic::AtomicBool::new(false),
                )
                .unwrap();
            std::fs::rename(&ogg, directory.join("audio-voix.ogx")).unwrap();
            let timeline = self.timelines.get_mut(&room).unwrap();
            let base = timeline.messages[0].clone();
            let piece = |id: &str, name: &str, mime: &str, url: &str, size| sion_matrix::PieceJointe {
                id: id.into(),
                name: name.into(),
                mime_type: mime.into(),
                size,
                url: url.into(),
                thumbnail_url: None,
                width: None,
                height: None,
            };
            timeline.messages = (0..9)
                .map(|i| {
                    let mut message = base.clone();
                    message.id = format!("audio-{i}");
                    message.event_id = format!("$audio-{i}");
                    message.text = format!("Message de contrôle {i}.");
                    message.ts += i * 60000;
                    let attachment = match i {
                        6 => Some(piece(
                            "audio-ogx",
                            "potJoXiS.ogx",
                            "application/ogg",
                            "mxc://sion.test/fixture/audio-voix.ogx",
                            14_739,
                        )),
                        7 => Some(piece(
                            "audio-m4a",
                            "tonalité.m4a",
                            "audio/mp4",
                            "mxc://sion.test/fixture/audio-tone.m4a",
                            33_000,
                        )),
                        8 => Some(sion_matrix::PieceJointe {
                            width: Some(320),
                            height: Some(180),
                            ..piece(
                                "audio-video",
                                "balade.mkv",
                                "video/x-matroska",
                                "mxc://sion.test/inline-video",
                                123_456,
                            )
                        }),
                        // Vidéo verticale (1440×2560) et sa petite miniature
                        // portrait jointe par l'expéditeur.
                        5 => Some(sion_matrix::PieceJointe {
                            width: Some(1440),
                            height: Some(2560),
                            thumbnail_url: Some("mxc://sion.test/thumb-verticale".into()),
                            ..piece(
                                "video-verticale",
                                "verticale.mp4",
                                "video/mp4",
                                "mxc://sion.test/inline-video",
                                4_900_000,
                            )
                        }),
                        _ => None,
                    };
                    if attachment.is_some() {
                        message.text = String::new();
                        message.attachments = attachment.map(|a| vec![a]);
                    }
                    message
                })
                .collect();
            // Miniature portrait 70×126 : bandes de couleur et damier pour voir
            // le cadrage (haut rouge, bas bleu) et la netteté.
            let thumb = image::RgbaImage::from_fn(70, 126, |x, y| {
                let band = match y * 3 / 126 {
                    0 => [200, 60, 60],
                    1 => [60, 180, 90],
                    _ => [60, 90, 200],
                };
                let light = if (x / 7 + y / 7) % 2 == 0 { 0 } else { 40 };
                image::Rgba([band[0] + light, band[1] + light, band[2] + light, 255])
            });
            self.images.insert(
                "mxc://sion.test/thumb-verticale".into(),
                Arc::new(RenderImage::new(vec![image::Frame::new(thumb)])),
            );
            self.refresh_list();
        }
        if scenario.starts_with("parity-pins") {
            self.preview_pins(scenario, window, cx);
        }
        if scenario.starts_with("parity-composer-") || scenario.starts_with("parity-video-import") {
            self.preview_composer_files(scenario, window, cx);
        }
        // Une pièce jointe envoyée depuis un fil ouvert part dans ce fil.
        if scenario == "parity-threads-separate" {
            self.preview_attachment_fixture(window, cx);
        }
        if scenario.starts_with("parity-admin-") && self.server_admin() {
            // Admissions vivantes : découverte initiale et pastille du bouton
            // serveur, sans ouvrir le panneau.
            self.watch_admissions(window, cx);
        }
        if let Some(kind) = showcase {
            self.preview_showcase(&kind, window, cx);
        }
        self.persist();
        cx.notify();
    }

    /// Un message d'un autre arrive dans le salon ouvert, comme une synchro :
    /// sert à prouver qu'on reste où l'on est quand on lit l'historique et que
    /// la flèche « aller tout en bas » s'allume (point rouge).
    pub(super) fn preview_chat_incoming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(room) = self.preferences.active_room.clone() else {
            return;
        };
        let Some(timeline) = self.timelines.get(&room).cloned() else {
            return;
        };
        let Some(mut message) = timeline.messages.last().cloned() else {
            return;
        };
        let index = timeline.messages.len();
        message.id = format!("incoming-{index}");
        message.event_id = format!("$incoming-{index}");
        message.transaction_id = None;
        message.sender_id = "@camille:sion.test".into();
        message.user = "Camille".into();
        message.ts += 60_000;
        message.text = format!("Nouveau message pendant la lecture de l'historique ({index}).");
        message.attachments = None;
        message.reactions = None;
        message.poll = None;
        message.reply_to = None;
        message.edited = None;
        let mut timeline = timeline;
        timeline.messages.push(message);
        let _ = std::fs::write(
            self.backend.directory.join("preview-chat-incoming"),
            timeline.messages.len().to_string(),
        );
        self.receive(Event::Timeline(timeline), window, cx);
    }

    pub(super) fn preview_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let room = self.preferences.active_room.clone().unwrap();
        let mut timeline = self.timelines[&room].clone();
        let template = timeline.messages[0].clone();
        let mut older: Vec<_> = (0..20)
            .map(|i| {
                let mut message = template.clone();
                message.id = format!("older-{i}");
                message.event_id = format!("$older-{i}");
                message.text = format!("Message antérieur {i}");
                message.attachments = None;
                message.reactions = None;
                message.ts -= 30_000_000 - i * 360_000;
                message
            })
            .collect();
        older.append(&mut timeline.messages);
        timeline.messages = older;
        let _ = std::fs::write(
            self.backend.directory.join("preview-history-count"),
            timeline.messages.len().to_string(),
        );
        self.receive(Event::Timeline(timeline), window, cx);
    }

    pub(super) fn preview_album_change(
        &mut self,
        operation: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(room) = self.preferences.active_room.clone() else {
            return;
        };
        let Some(mut timeline) = self.timelines.get(&room).cloned() else {
            return;
        };
        if !timeline.messages.iter().any(|m| m.id == "album-0") {
            return;
        }
        match operation {
            "append" => {
                let mut image = timeline
                    .messages
                    .iter()
                    .find(|m| m.id == "album-17")
                    .unwrap()
                    .clone();
                image.id = "album-18".into();
                image.event_id = "$album-18".into();
                image.ts += 1000;
                image.attachments.as_mut().unwrap()[0].id = "album-image-18".into();
                timeline.messages.push(image);
            }
            "edit" => {
                timeline
                    .messages
                    .iter_mut()
                    .find(|m| m.id == "album-4")
                    .unwrap()
                    .text = "Nouvelle légende : cet événement commence un album distinct.".into()
            }
            "remove" => timeline.messages.retain(|m| m.id != "album-4"),
            "jump" => {
                self.act(UiAction::Jump("$album-1".into()), window, cx);
                return;
            }
            _ => return,
        }
        self.receive(Event::Timeline(timeline), window, cx);
    }

    pub(super) fn preview_background_traffic(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut timeline = self.timelines[self.preferences.active_room.as_ref().unwrap()].clone();
        timeline.salon = "!background:sion.test".into();
        let report = self.backend.directory.join("preview-background-done");
        cx.spawn_in(window, async move |view, cx| {
            for i in 0..100 {
                cx.background_executor()
                    .timer(Duration::from_millis(15))
                    .await;
                timeline.messages[0].ts += i;
                let event = timeline.clone();
                if view
                    .update_in(cx, |this, window, cx| {
                        this.receive(Event::Timeline(event), window, cx)
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = std::fs::write(report, "100");
        })
        .detach();
    }

    /// Une image de fond ne redessine plus l'interface : ses compteurs sont
    /// reportés à part dans l'état lu par les contrôles.
    pub(super) fn preview_note_background_tick(&self) {
        let path = self.backend.directory.join("preview-interactions.json");
        let Some(mut state) = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        else {
            return;
        };
        state["background_ticks"] = json!(self.preview_background_ticks);
        state["texture_reuses"] = json!(self.preview_texture_reuses);
        let _ = std::fs::write(path, state.to_string());
    }

    // Reproduce an occluded window: many decoded images arrive while no draw
    // can flush atlas transfers. Limited to 64 images before the fix so that
    // the regression can be demonstrated safely on the software ICD.
    pub(super) fn preview_atlas_stall(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, previous)) = self.background_frames.iter().next() else {
            std::fs::write(
                self.backend.directory.join("preview-atlas-stall.json"),
                "{\"error\":\"no background frame\"}",
            )
            .unwrap();
            return;
        };
        let key = key.clone();
        let mut previous = previous.clone();
        let dimensions = previous.size(0);
        let before = window.image_upload_diagnostics().unwrap();
        let count = std::env::var("SION_GPUI_ATLAS_STALL_FRAMES")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(64)
            .clamp(1, 10_000);
        let mut reused = 0;
        for index in 0..count {
            let pixel: [u8; 4] = if index % 2 == 0 {
                [240, 50, 10, 255]
            } else {
                [10, 50, 240, 255]
            };
            let bitmap = image::RgbaImage::from_raw(
                dimensions.width.into(),
                dimensions.height.into(),
                pixel.repeat(usize::from(dimensions.width) * usize::from(dimensions.height)),
            )
            .unwrap();
            let mut next = RenderImage::new(vec![image::Frame::new(bitmap)]);
            if !window.reuse_image(&previous, &mut next) {
                break;
            }
            previous = Arc::new(next);
            reused += 1;
        }
        let queued = window.image_upload_diagnostics().unwrap();
        if std::env::var_os("SION_GPUI_ATLAS_STALL_DROP").is_some() {
            window.drop_image(previous.clone()).unwrap();
        }
        let after_drop = window.image_upload_diagnostics().unwrap();
        self.background_frames.insert(key, previous);
        let stats = |s: AtlasUploadDiagnostics| json!({"pending_uploads":s.pending_uploads,"pending_bytes":s.pending_bytes,"live_keys":s.live_keys,"live_textures":s.live_textures});
        std::fs::write(self.backend.directory.join("preview-atlas-stall.json"), json!({
            "iterations":count,"reused":reused,"frame_bytes":usize::from(dimensions.width)*usize::from(dimensions.height)*4,
            "before":stats(before),"queued":stats(queued),"after_drop":stats(after_drop),
            "memory":std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default(),
        }).to_string()).unwrap();
        cx.notify();
    }
}

impl SionApp {
    /// Formulaire de sondage prérempli pour les captures : trois réponses,
    /// choix multiples et échéance à une heure.
    pub(super) fn preview_poll_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_form(FormKind::Poll, String::new(), window, cx);
        self.act(UiAction::PollAnswerAdd, window, cx);
        for (key, value) in [
            ("question", "Quel jour pour la session ?"),
            ("answer-0", "Vendredi soir"),
            ("answer-1", "Samedi après-midi"),
            ("answer-2", "Samedi soir"),
        ] {
            if let Some(field) = self
                .overlay
                .as_ref()
                .and_then(|overlay| overlay.fields.iter().find(|field| field.key == key))
            {
                field
                    .input.set_value(value, window, cx);
            }
        }
        if let Some(overlay) = &mut self.overlay {
            overlay.flags.insert("multiple", true);
            overlay.data["poll_deadline"] = json!("1h");
        }
        cx.notify();
    }

    /// Espaces de la vérification : un espace administré, un sans droits et une
    /// invitation, plus le pilotage déterministe de la fenêtre.
    pub(super) fn preview_spaces(
        &mut self,
        langue: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::i18n::apply(langue);
        // Les champs de saisie gardent leur texte d'aide : sans ce passage, la
        // capture EN montrait encore « Nom ou description… » dans la recherche
        // de « Choisir des salons ».
        self.preferences.language = langue.to_owned();
        self.refresh_language(window, cx);
        self.palette = Palette::new(&self.preferences);
        let admin = self
            .rooms
            .iter()
            .find(|room| room.is_space)
            .cloned()
            .expect("espace de fixture");
        let mut sans_droits = admin.clone();
        sans_droits.id = "!preview-space-member:sion.test".into();
        sans_droits.name = "Espace sans droits".into();
        sans_droits.space_children.clear();
        let mut invitation = admin.clone();
        invitation.id = "!preview-space-invite:sion.test".into();
        invitation.name = "Club photo".into();
        invitation.topic =
            Some("Sorties du week-end, retouches et critiques bienveillantes.".into());
        invitation.icon = None;
        invitation.invited_by = Some("Camille".into());
        invitation.membership = "invite".into();
        invitation.space_children.clear();
        self.rooms.push(sans_droits);
        self.rooms.push(invitation);
        // La demande de Paul (onglet Accès) se voit aussi dans le rail.
        if let Some(space) = self.rooms.iter_mut().find(|room| room.id == admin.id) {
            space.knock_requests = 1;
        }
        self.preferences.active_space = Some(admin.id.clone());
        self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Rail;
        self.open_space_dialog(admin.id, spaces::SpaceTab::General, window, cx);
    }

    /// Scénario « Ajouter un Espace » : rail vertical, aucun formulaire
    /// ouvert. `premier` retire tous les Espaces pour exercer les migrations
    /// de la première création.
    pub(super) fn preview_add_space(
        &mut self,
        premier: bool,
        langue: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::i18n::apply(langue);
        self.preferences.language = langue.to_owned();
        self.refresh_language(window, cx);
        self.palette = Palette::new(&self.preferences);
        self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Rail;
        self.preferences.layout.navigation_position = "left".into();
        if premier {
            self.rooms.retain(|room| !room.is_space);
            self.preferences.active_space = None;
        } else if let Some(space) = self.rooms.iter().find(|room| room.is_space) {
            self.preferences.active_space = Some(space.id.clone());
        }
        // Aucune modale au démarrage : le harnais clique le vrai « + ».
        self.add_space = None;
        self.space_dialog = None;
        self.space_browse = None;
        cx.notify();
    }

    /// Commandes du harnais pour la modale, sans réseau ni compte.
    pub(super) fn preview_add_space_command(
        &mut self,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match value["action"].as_str().unwrap_or_default() {
            "position" => {
                let position = value["position"].as_str().unwrap_or("left");
                self.preferences.layout.navigation_position = position.to_owned();
                self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Rail;
            }
            "open" => self.open_add_space(window, cx),
            "close" => self.close_add_space(window, cx),
            "tab" => {
                let create = value["tab"].as_str() == Some("create");
                self.add_space_tab(create, window, cx);
            }
            "fail" => {
                if let Some(dialog) = &mut self.add_space {
                    dialog.next_error =
                        Some(value["message"].as_str().unwrap_or("Échec simulé").to_owned());
                }
            }
            "partial" => {
                if let Some(dialog) = &mut self.add_space {
                    dialog.next_partial = true;
                }
            }
            "error" => {
                if let Some(dialog) = &mut self.add_space {
                    dialog.error = Some(value["message"].as_str().unwrap_or("Échec simulé").to_owned());
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Réponses fabriquées du harnais Voix. Elles empruntent les mêmes chemins
    /// que le moteur (`voice_panel_complete`), donc la garde compte/board/voix
    /// s'applique : une réponse tardive est bien rejetée.
    pub(super) fn preview_voice_panel_command(
        &mut self,
        value: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match value.get("demo").and_then(Value::as_str).unwrap_or_default() {
            "models" => {
                // Le harnais peut livrer un catalogue mis à jour après la
                // première réponse : sans requête en vol (`requete_modeles`
                // vaut None), ouvrir un id borné pour que `receive` applique
                // la réponse comme celle du moteur. Aucun effet hors DÉMO.
                let id = match self.voice_panel.requete_modeles {
                    Some(id) => id,
                    None => {
                        let id = self.next_request();
                        self.voice_panel.requete_modeles = Some(id);
                        id
                    }
                };
                if let Some(data) = value.get("data") {
                    // Passe par `receive`, comme une vraie réponse du moteur.
                    self.receive(
                        Event::Completed {
                            id,
                            data: data.clone(),
                        },
                        window,
                        cx,
                    );
                }
            }
            "generated" => {
                let Some(id) = value.get("request").and_then(Value::as_u64) else {
                    return;
                };
                // ID capturé : uniquement la génération réellement en vol.
                if self.voice_panel.generation.as_ref().map(|generation| generation.id)
                    != Some(id)
                {
                    return;
                }
                let Some(chemin) = self.voix_demo_audio(value.get("local_audio")) else {
                    return;
                };
                self.receive(
                    Event::Completed {
                        id,
                        data: json!({ "local_audio": chemin.to_string_lossy() }),
                    },
                    window,
                    cx,
                );
            }
            "late" => {
                let Some(id) = value.get("request").and_then(Value::as_u64) else {
                    return;
                };
                // Uniquement une génération déjà fermée (ID retiré), et un WAV
                // du profil : le volet doit consommer sans rien réafficher.
                if !self.voice_panel.est_retire(id) {
                    return;
                }
                let Some(chemin) = self.voix_demo_audio(value.get("local_audio")) else {
                    return;
                };
                self.receive(
                    Event::Completed {
                        id,
                        data: json!({ "local_audio": chemin.to_string_lossy() }),
                    },
                    window,
                    cx,
                );
                self.voice_panel_demo_compteur("late");
            }
            "reference-late" => {
                let Some(id) = value.get("request").and_then(Value::as_u64) else {
                    return;
                };
                // Uniquement une demande d'extrait déjà fermée, et un WAV du
                // profil : aucune lecture ne doit démarrer après le Retour.
                if !self.voice_panel.est_reference_retire(id) {
                    return;
                }
                let Some(chemin) = self.voix_demo_audio(value.get("local_audio")) else {
                    return;
                };
                self.receive(
                    Event::OpenFile {
                        request: id,
                        path: chemin,
                        name: "reference-late.wav".into(),
                    },
                    window,
                    cx,
                );
                self.voice_panel_demo_compteur("reference_late");
            }
            "reference-failed" => {
                let Some(id) = value.get("request").and_then(Value::as_u64) else {
                    return;
                };
                // Lecteur déjà arrêté par le Retour : son échec tardif doit
                // être consommé par le volet, jamais peint en erreur globale.
                if !self.voice_panel.est_reference_lecteur_retire(id) {
                    return;
                }
                self.receive(
                    Event::PlayerFailed {
                        id,
                        message: "lecture de référence déjà arrêtée".into(),
                    },
                    window,
                    cx,
                );
                self.voice_panel_demo_compteur("reference_failed_late");
            }
            "failed" => {
                let Some(id) = value.get("request").and_then(Value::as_u64) else {
                    return;
                };
                if !self.voice_panel.est_retire(id) {
                    return;
                }
                let message = value
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("démo annulée");
                self.receive(
                    Event::Failed {
                        id: Some(id),
                        message: message.to_owned(),
                    },
                    window,
                    cx,
                );
                self.voice_panel_demo_compteur("failed");
            }
            "progress" => {
                let Some(id) = value.get("request").and_then(Value::as_u64) else {
                    return;
                };
                // Progression non terminale d'une génération fermée : consommée
                // sans retirer l'id, pour que le `Failed` suivant le trouve.
                if !self.voice_panel.est_retire(id) {
                    return;
                }
                let percent = value.get("percent").and_then(Value::as_u64).unwrap_or(1).min(100);
                self.receive(
                    Event::Progress {
                        id,
                        operation: "demo".into(),
                        percent,
                    },
                    window,
                    cx,
                );
                self.voice_panel_demo_compteur("progress");
            }
            "install-progress" => {
                let Some(id) = value.get("request").and_then(Value::as_u64) else {
                    return;
                };
                let current = self
                    .voice_panel
                    .installation
                    .as_ref()
                    .is_some_and(|installation| installation.id == id);
                if !current {
                    return;
                }
                let percent = value
                    .get("percent")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .min(100);
                self.receive(
                    Event::Progress {
                        id,
                        operation: "demo".into(),
                        percent,
                    },
                    window,
                    cx,
                );
                self.voice_panel_demo_compteur("install_progress");
            }
            "installed" => {
                let Some(id) = value.get("request").and_then(Value::as_u64) else {
                    return;
                };
                let current = self
                    .voice_panel
                    .installation
                    .as_ref()
                    .is_some_and(|installation| installation.id == id);
                if !current {
                    return;
                }
                let Some(data) = value.get("data") else {
                    return;
                };
                self.receive(
                    Event::Completed {
                        id,
                        data: data.clone(),
                    },
                    window,
                    cx,
                );
                self.voice_panel_demo_compteur("installed");
            }
            "install-failed" => {
                let Some(id) = value.get("request").and_then(Value::as_u64) else {
                    return;
                };
                let current = self
                    .voice_panel
                    .installation
                    .as_ref()
                    .is_some_and(|installation| installation.id == id);
                if !current {
                    return;
                }
                let message = value
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("installation en échec");
                self.receive(
                    Event::Failed {
                        id: Some(id),
                        message: message.to_owned(),
                    },
                    window,
                    cx,
                );
                self.voice_panel_demo_compteur("install_failed");
            }
            _ => {}
        }
    }

    /// Le harnais ne peut fournir qu'un WAV régulier **enfant du profil** du
    /// scénario. Tout autre chemin est refusé : aucun fichier utilisateur.
    fn voix_demo_audio(&self, valeur: Option<&Value>) -> Option<std::path::PathBuf> {
        let chemin = valeur.and_then(Value::as_str)?;
        let profil = self.backend.directory.canonicalize().ok()?;
        let fichier = std::fs::canonicalize(chemin).ok()?;
        if !fichier.starts_with(&profil) {
            return None;
        }
        if fichier.extension().and_then(|extension| extension.to_str()) != Some("wav") {
            return None;
        }
        if !std::fs::metadata(&fichier).ok()?.is_file() {
            return None;
        }
        Some(fichier)
    }

    /// Commandes du scénario `parity-account`, écrites par le vérificateur.
    pub(super) fn preview_account_command(
        &mut self,
        value: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match value["action"].as_str().unwrap_or_default() {
            "devices-empty" => {
                if let Some(overlay) = &mut self.overlay {
                    overlay.data = json!([]);
                    overlay.request = None;
                    overlay.error = None;
                }
            }
            "devices-restore" => {
                let now = chrono::Utc::now().timestamp_millis();
                if let Some(overlay) = &mut self.overlay {
                    overlay.data = json!([
                        {"device_id":"APERCU","display_name":"Sion de bureau","last_seen_ts": now - 120_000,"last_seen_ip":"192.0.2.10"},
                        {"device_id":"PHONE","display_name":"Sion sur Pixel 8","last_seen_ts": now - 3_600_000,"last_seen_ip":"198.51.100.4"},
                        {"device_id":"PORTABLE","display_name":"Portable de Camille","last_seen_ts": now - 86_400_000,"last_seen_ip":"203.0.113.7"}
                    ]);
                    overlay.request = None;
                    overlay.error = None;
                }
            }
            "devices-five" => {
                // Cinq appareils : la dernière carte doit rester entièrement
                // atteignable dans le panneau Compte, même en fenêtre basse.
                let now = chrono::Utc::now().timestamp_millis();
                if let Some(overlay) = &mut self.overlay {
                    overlay.data = json!([
                        {"device_id":"APERCU","display_name":"Sion de bureau","last_seen_ts": now - 120_000,"last_seen_ip":"192.0.2.10"},
                        {"device_id":"PHONE","display_name":"Sion sur Pixel 8","last_seen_ts": now - 3_600_000,"last_seen_ip":"198.51.100.4"},
                        {"device_id":"PORTABLE","display_name":"Portable de Camille","last_seen_ts": now - 86_400_000,"last_seen_ip":"203.0.113.7"},
                        {"device_id":"TABLETTE","display_name":"Tablette du salon","last_seen_ts": now - 172_800_000,"last_seen_ip":"203.0.113.18"},
                        {"device_id":"MONTRE","display_name":"Montre de Camille","last_seen_ts": now - 259_200_000,"last_seen_ip":"203.0.113.29"}
                    ]);
                    overlay.request = None;
                    overlay.error = None;
                }
            }
            "devices-loading" => {
                let request = self.next_request();
                if let Some(overlay) = &mut self.overlay {
                    overlay.request = Some(request);
                    overlay.error = None;
                }
            }
            "devices-error" => {
                if let Some(overlay) = &mut self.overlay {
                    overlay.request = None;
                    overlay.error = Some(t("settings.errorDeleteSession").to_owned());
                }
            }
            "avatar-done" => {
                self.avatar_uploading = false;
                self.account_notice = Some((true, t("settings.profileSaved").to_owned()));
            }
            "avatar-fail" => {
                self.avatar_uploading = false;
                self.account_notice = Some((false, t("settings.errorProfile").to_owned()));
            }
            "open-discover" => self.open_page(Page::Discover, window, cx),
            "banner-done" => {
                // Bannière posée, transparente hors d'un disque central :
                // l'invite ne doit pas transparaître à travers.
                self.banner_uploading = false;
                let bitmap = image::RgbaImage::from_fn(1500, 500, |x, y| {
                    let (dx, dy) = (x as f32 - 750., y as f32 - 250.);
                    let alpha = if dx * dx + dy * dy < 200. * 200. { 255 } else { 0 };
                    image::Rgba([40, 200, 240, alpha]) // BGRA : jaune
                });
                self.images.insert(
                    PREVIEW_ACCOUNT_BANNER.into(),
                    Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)])),
                );
                if let Some(overlay) = &mut self.overlay {
                    if matches!(overlay.kind, OverlayKind::Page(Page::Profile)) {
                        overlay.data["banner"] = json!(PREVIEW_ACCOUNT_BANNER);
                    }
                }
                if let Some(onboarding) = &mut self.onboarding {
                    onboarding.banner = Some(PREVIEW_ACCOUNT_BANNER.into());
                }
            }
            "banner-removed" => {
                // Comme `Event::AccountBanner` sans adresse : bannière retirée.
                self.banner_uploading = false;
                if let Some(overlay) = &mut self.overlay {
                    if matches!(overlay.kind, OverlayKind::Page(Page::Profile)) {
                        overlay.data["banner"] = Value::Null;
                    }
                }
                if let Some(onboarding) = &mut self.onboarding {
                    onboarding.banner = None;
                }
            }
            "name-done" => {
                self.name_saving = false;
                self.account_notice = Some((true, t("settings.profileSaved").to_owned()));
            }
            "qr-expired" => {
                if let Some(overlay) = &mut self.overlay {
                    overlay.data["expires_at"] =
                        json!(chrono::Utc::now().timestamp_millis() - 1_000);
                }
            }
            "phone-scan" => {
                self.login_qr_connected = Some("Sion sur Pixel 8".into());
                // Comme `Event::PhoneConnected` : l'assistant le retient.
                if let Some(onboarding) = &mut self.onboarding {
                    onboarding.phone = Some("Sion sur Pixel 8".into());
                }
            }
            "onboarding-key-fail" => {
                let _ = std::fs::write(self.backend.directory.join("preview-onboarding-key-fail"), b"");
                if let Some(onboarding) = &mut self.onboarding {
                    onboarding.key = None;
                    onboarding.key_confirmed = false;
                    onboarding.key_copied = false;
                    onboarding.key_saved = None;
                }
                self.onboarding_create_key(cx);
            }
            "phone-verify" => {
                self.login_qr_connected = Some("Sion sur Pixel 8".into());
                self.verification_qr = crate::qr::image(b"MATRIX fixture").ok();
                self.trust = Some(EtatVerification {
                    etape: "pret",
                    ..EtatVerification::default()
                });
                self.verification_expanded = true;
                self.verification_dismissed = false;
                self.close_login_qr(window);
                self.overlay = None;
                self.previous_overlay = None;
            }
            "trust-incoming" => {
                self.verification_qr = crate::qr::image(b"MATRIX fixture").ok();
                self.trust = Some(EtatVerification {
                    etape: "waiting",
                    ..EtatVerification::default()
                });
                self.verification_expanded = true;
                self.verification_dismissed = false;
            }
            "trust-compare" => {
                self.trust = Some(EtatVerification {
                    etape: "comparing",
                    emojis: vec![
                        sion_matrix::EmojiSas {
                            emoji: "🐱".into(),
                            name: "Chat".into(),
                        },
                        sion_matrix::EmojiSas {
                            emoji: "🌳".into(),
                            name: "Arbre".into(),
                        },
                        sion_matrix::EmojiSas {
                            emoji: "🚀".into(),
                            name: "Fusée".into(),
                        },
                    ],
                    ..EtatVerification::default()
                });
                self.verification_expanded = true;
                self.verification_dismissed = false;
            }
            "trust-clear" => {
                self.trust = None;
                self.verification_expanded = false;
                self.verification_dismissed = false;
            }
            _ => {}
        }
        cx.notify();
    }

    /// Commandes du scénario `parity-spaces`, écrites par le vérificateur.
    pub(super) fn preview_spaces_command(
        &mut self,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let space = value["space"]
            .as_str()
            .filter(|space| !space.is_empty())
            .map(str::to_owned)
            .or_else(|| self.preferences.active_space.clone())
            .unwrap_or_else(|| "!preview-space:sion.test".into());
        match value["action"].as_str().unwrap_or_default() {
            "menu" => {
                let x = value["x"].as_f64().unwrap_or(80.) as f32;
                let y = value["y"].as_f64().unwrap_or(120.) as f32;
                self.space_menu = Some((space, gpui::point(px(x), px(y))));
            }
            "close-menu" => self.space_menu = None,
            "open" => {
                let onglet = value["tab"].as_str().unwrap_or("general");
                self.open_space_dialog(space, spaces::SpaceTab::parse(onglet), window, cx);
            }
            "tab" => {
                let onglet = spaces::SpaceTab::parse(value["tab"].as_str().unwrap_or("general"));
                self.space_select_tab(onglet, window, cx);
            }
            "close" => self.close_space_dialog(),
            "close-browse" => {
                self.space_browse = None;
                self.space_rooms = None;
                self.space_selection.clear();
            }
            "leave-confirm" => {
                if let Some(dialog) = &mut self.space_dialog {
                    dialog.confirm_leave = true;
                }
            }
            "library-list" => {
                if let Some(dialog) = &mut self.space_dialog {
                    dialog.library_list = value["index"].as_u64().unwrap_or(0) as usize;
                }
            }
            "invite-search" => {
                let terme = value["term"].as_str().unwrap_or_default().to_owned();
                if let Some(dialog) = &mut self.space_dialog {
                    dialog.directory_term = terme.clone();
                    dialog.directory = Some((
                        dialog.space.clone(),
                        json!({"utilisateurs": [
                            {"userId": "@nouveau:sion.test", "displayName": "Nouveau membre", "avatarUrl": Value::Null},
                        ], "limite": false}),
                    ));
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Commandes du scénario `parity-room-settings`, écrites par le
    /// vérificateur quand un clic X n'atteint pas le contrôle visé.
    pub(super) fn preview_room_command(
        &mut self,
        value: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let room = value["room"]
            .as_str()
            .filter(|room| !room.is_empty())
            .map(str::to_owned)
            .or_else(|| self.preferences.active_room.clone())
            .unwrap_or_else(|| "!preview-0:sion.test".into());
        match value["action"].as_str().unwrap_or_default() {
            "menu" => {
                let x = value["x"].as_f64().unwrap_or(80.) as f32;
                let y = value["y"].as_f64().unwrap_or(120.) as f32;
                self.open_room_menu(room, gpui::point(px(x), px(y)), cx);
            }
            "close-menu" => self.close_room_menu(),
            "open" => {
                let tab = room_settings::RoomTab::parse(value["tab"].as_str().unwrap_or("general"));
                self.open_room_dialog(room, tab, window, cx);
            }
            "tab" => {
                let tab = room_settings::RoomTab::parse(value["tab"].as_str().unwrap_or("general"));
                self.room_select_tab(tab, window, cx);
            }
            "leave-prompt" => {
                self.open_room_dialog(room, room_settings::RoomTab::Advanced, window, cx);
                if let Some(dialog) = &mut self.room_dialog {
                    dialog.confirm_leave = true;
                }
            }
            "close" => self.close_room_dialog(window, cx),
            // Opération en cours simulée : le vérificateur éprouve l'état
            // désactivé de la fenêtre sans réseau.
            "busy" => {
                let control = value["control"]
                    .as_str()
                    .unwrap_or("roomdlg-save")
                    .to_owned();
                if let Some(dialog) = &mut self.room_dialog {
                    dialog
                        .pending
                        .insert(0, room_settings::RoomRequest::Overview);
                    dialog.busy = true;
                    dialog.busy_control = Some(control);
                }
            }
            "idle" => {
                if let Some(dialog) = &mut self.room_dialog {
                    dialog.pending.clear();
                    dialog.busy = false;
                    dialog.busy_control = None;
                }
            }
            "clean-dms" => self.open_clean_dms(cx),
            "mark-read" => {
                self.act(UiAction::MarkRoomRead(room), window, cx);
            }
            "invite-search" => {
                let term = value["term"].as_str().unwrap_or_default().to_owned();
                if let Some(dialog) = &mut self.room_dialog {
                    dialog.directory_term = term.clone();
                    dialog.directory = Some((
                        dialog.room.clone(),
                        json!({"utilisateurs": [
                            {"userId": "@nouveau:sion.test", "displayName": "Nouveau membre", "avatarUrl": Value::Null},
                        ], "limite": false}),
                    ));
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Commandes des scénarios `parity-voice-badges*` : éteindre ou rallumer
    /// les badges de son pour prouver la disparition et le retour de l'anneau
    /// vert sans relancer la fenêtre.
    pub(super) fn preview_voice_command(
        &mut self,
        value: &Value,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
        match value["action"].as_str().unwrap_or_default() {
            "clear" => self.voice.sound_badges.clear(),
            // Voile de la visionneuse au-dessus du rail : le harnais capture
            // les pastilles puis rouvre la même frame sous le voile, pour
            // prouver qu'elles ne percent plus la couche racine (0xe0, ~88 %
            // de noir). L'image est petite : le rail reste sous le voile seul.
            "viewer" => {
                let bitmap = image::RgbaImage::from_fn(180, 90, |x, y| {
                    image::Rgba([(x % 180) as u8, (y * 2) as u8, 90, 255])
                });
                self.overlay = Some(Overlay {
                    title: "Image de test.png".into(),
                    kind: OverlayKind::Image {
                        image: Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)])),
                        name: "Image de test.png".into(),
                    },
                    room: String::new(),
                    target: "mxc://sion.test/rail-viewer".into(),
                    fields: vec![],
                    flags: BTreeMap::new(),
                    data: Value::Null,
                    request: None,
                    error: None,
                    success: None,
                });
            }
            // Quitter le vocal depuis le harnais : le module doit se replier
            // et un menu ⋯ resté ouvert ne doit plus pouvoir agir.
            "transcript-leave" => {
                self.voice.room = None;
                self.voice.connected = false;
                self.voice.transcription_armed = false;
                self.voice.transcribing = false;
                self.voice.armed_peers.clear();
                self.cancel_transcript_end();
            }
            "arm" => {
                let identity = value["identity"].as_str().unwrap_or_default();
                let emoji = value["emoji"].as_str().unwrap_or("🔊");
                if !identity.is_empty() {
                    let seconds = value["seconds"].as_f64().unwrap_or(120.).clamp(0.1, 600.);
                    let until = Instant::now() + Duration::from_secs_f32(seconds as f32);
                    self.voice.sound_badges.retain(|badge| badge.identity != identity);
                    self.voice.sound_badges.push(crate::voice::SoundBadge {
                        identity: identity.to_owned(),
                        emoji: emoji.to_owned(),
                        until,
                    });
                }
            }
            // Invitation de transcription : le harnais remplace la liste des
            // pairs armés sans toucher au micro local.
            "transcript-invite" => {
                self.voice.armed_peers = value["peers"]
                    .as_array()
                    .map(|peers| {
                        peers
                            .iter()
                            .filter_map(|peer| peer.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
            }
            // Fin de session injectée comme un événement Matrix durable. Le
            // menu ⋯ n'est pas refermé ici : c'est le rendu qui doit constater
            // la fin et retirer le menu flottant.
            "transcript-end" => {
                let Some(room) = self.transcript_voice_room() else {
                    return;
                };
                let model = self.transcript_model(&room);
                let Some(session) = model.active_id().map(str::to_owned) else {
                    return;
                };
                let now = chrono::Utc::now().timestamp_millis();
                if let Some(entries) = self.transcripts.get_mut(&room) {
                    entries.push(sion_matrix::EvenementSion {
                        salon: room,
                        event_id: format!("$preview-transcript-end-{now}"),
                        type_: transcripts::SESSION_TYPE.into(),
                        sender: "@apercu:sion.test".into(),
                        ts: now,
                        content: json!({"action": "end", "id": session, "ts": now, "v": 1}),
                    });
                }
            }
            // Change le chat actif pour prouver l'absence du ruban hors du
            // salon vocal, sans toucher à l'appel en cours.
            "chat" => {
                if let Some(room) = value["room"].as_str() {
                    self.preferences.active_room = Some(room.to_owned());
                }
            }
            _ => {}
        }
    }

    /// Injecte une réponse d'historique comme le backend le ferait : le
    /// harnais fournit l'id qu'il vient de lire et les événements à merger.
    /// Aucun serveur, aucun micro.
    pub(super) fn preview_transcript_command(
        &mut self,
        value: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match value["action"].as_str().unwrap_or_default() {
            // Arme un 429 simulé sur UN id : la file attend puis réussit le
            // même id. Aucun serveur.
            "delete-rate" => {
                self.preview_delete_rate = value["event"].as_str().map(str::to_owned);
            }
            // Tombstone injecté comme un événement Matrix durable : le client
            // doit arrêter l'ASR, quitter/oublier et retirer la session.
            "delete-tombstone" => {
                let room = value["room"]
                    .as_str()
                    .unwrap_or("!preview-session:sion.test")
                    .to_owned();
                let event = sion_matrix::EvenementSion {
                    salon: room,
                    event_id: "$preview-tombstone".into(),
                    type_: sion_matrix::TYPE_SUPPRIME.into(),
                    sender: "@camille:sion.test".into(),
                    ts: chrono::Utc::now().timestamp_millis(),
                    content: json!({"deleted_at": chrono::Utc::now().timestamp_millis(), "by": "@camille:sion.test", "v": 1}),
                };
                self.receive(Event::Sion(event), window, cx);
            }
            "request" => {
                if let Some(room) = self.transcript_voice_room() {
                    self.preview_request_transcript_history(room);
                }
            }
            "fail" => {
                let request = value["request"].as_u64().unwrap_or_default();
                let room = value["room"].as_str().unwrap_or_default().to_owned();
                let message = value["message"].as_str().unwrap_or("offline").to_owned();
                self.receive(
                    Event::TranscriptHistory {
                        request,
                        room,
                        result: Err(message),
                    },
                    window,
                    cx,
                );
            }
            "success" => {
                let request = value["request"].as_u64().unwrap_or_default();
                let room = value["room"].as_str().unwrap_or_default().to_owned();
                let events = value["events"]
                    .as_array()
                    .map(|events| {
                        events
                            .iter()
                            .filter_map(preview_transcript_event)
                            .collect()
                    })
                    .unwrap_or_default();
                self.receive(
                    Event::TranscriptHistory {
                        request,
                        room,
                        result: Ok(events),
                    },
                    window,
                    cx,
                );
            }
            // Invitation de transcription injectée : la règle 3.4 est la
            // fonction pure réelle, tracée ici. Aucun serveur, aucun join
            // Matrix ; seul l'état d'aperçu (membre/heure) est simulé après
            // une décision « accept ».
            "transcript-invite-facts" => {
                let kind = value["kind"].as_str().unwrap_or("accept");
                let parent_ok = kind != "forged";
                let parent = if parent_ok { "!preview-3:sion.test" } else { "!autre-vocal:sion.test" };
                let pending = crate::transcription::PendingConsent::new(
                    "session-live",
                    "!preview-session:sion.test",
                    "!preview-3:sion.test",
                    chrono::Utc::now().timestamp_millis(),
                );
                let link = crate::transcription::LinkedSession {
                    id: "session-live".into(),
                    room: "!preview-session:sion.test".into(),
                    parent: "!preview-3:sion.test".into(),
                    order: (0, "$preview".into()),
                };
                let facts = crate::transcription::InviteFacts {
                    room_type: Some("com.sion.transcript"),
                    custom_v: Some(1),
                    custom_parent: Some(parent),
                    custom_session: Some("session-live"),
                    encryption: Some("m.megolm.v1.aes-sha2"),
                    join_rule: Some("invite"),
                    inviter: Some("@camille:sion.test"),
                    inviter_joined_voice: true,
                    inviter_in_call: true,
                };
                let local = crate::transcription::LocalInviteState {
                    now: chrono::Utc::now().timestamp_millis(),
                    voice_room: Some("!preview-3:sion.test"),
                    linked_session: Some(&link),
                    session_ended: false,
                    consent: Some(&pending),
                };
                let decision = crate::transcription::auto_accept_decision(&facts, &local);
                let (nom, motif) = match decision {
                    crate::transcription::AutoAcceptDecision::Accept => ("accept", None),
                    crate::transcription::AutoAcceptDecision::Decline(motif) => {
                        ("decline", Some(motif.label()))
                    }
                    crate::transcription::AutoAcceptDecision::Wait => ("wait", None),
                };
                if nom == "accept" {
                    self.voice.transcript_member = true;
                    self.voice.transcript_waiting = false;
                    self.voice.transcript_wait_retry = false;
                    self.voice.transcript_joined_at =
                        Some(chrono::Utc::now().timestamp_millis());
                }
                use std::io::Write;
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(self.backend.directory.join("preview-transcript-decisions.jsonl"))
                {
                    let _ = writeln!(
                        file,
                        "{}",
                        json!({
                            "kind": kind,
                            "decision": nom,
                            "reason": motif,
                            "parent": parent,
                            "session": "session-live",
                        })
                    );
                }
                cx.notify();
            }
            // Événement Sion synthétique livré par le même `receive` que le
            // flux Matrix : la vue Direct doit afficher le segment, ignorer un
            // id rejoué et ne pas laisser entrer une autre session.
            "sion" => {
                if let Some(event) = preview_transcript_event(value) {
                    self.receive(Event::Sion(event), window, cx);
                    cx.notify();
                }
            }
            // Réponses synthétiques du compte-rendu local : même `receive`
            // que le backend, ids corrélés lus dans le fichier de trace.
            "summary-progress" => self.receive(
                Event::Progress {
                    id: value["request"].as_u64().unwrap_or_default(),
                    operation: value["operation"]
                        .as_str()
                        .unwrap_or("summary-model-progress")
                        .to_owned(),
                    percent: value["percent"].as_u64().unwrap_or_default(),
                },
                window,
                cx,
            ),
            "summary-failed" => self.receive(
                Event::Failed {
                    id: Some(value["request"].as_u64().unwrap_or_default()),
                    message: value["message"].as_str().unwrap_or("offline").to_owned(),
                },
                window,
                cx,
            ),
            "summary-completed" => self.receive(
                Event::Completed {
                    id: value["request"].as_u64().unwrap_or_default(),
                    data: json!({
                        "summary_text": value["summary_text"].as_str().unwrap_or_default()
                    }),
                },
                window,
                cx,
            ),
            // Preuve de câblage du lot 1, sans réseau : le start part avec le
            // type v2 et le segment ne cible que le salon de session.
            "dispatch-start" => {
                let id = value["id"].as_str().unwrap_or("session-preview");
                let ts = value["ts"].as_i64().unwrap_or(1);
                let payload = crate::transcription::v2_start_payload(id, ts);
                let _ = std::fs::write(
                    self.backend.directory.join("preview-transcript-start.json"),
                    json!({
                        "type": crate::transcription::V2_MARKER_EVENT_TYPE,
                        "content": payload
                    })
                    .to_string(),
                );
            }
            "dispatch-segment" => {
                let voice_room = self.transcript_voice_room().unwrap_or_default();
                let session_room = value["session_room"].as_str().unwrap_or_default();
                let session = value["session"].as_str().unwrap_or_default();
                let text = value["text"].as_str().unwrap_or("Contrôle.");
                let line = json!({
                    "type": "segment", "text": text, "t0": 0, "t1": 1_000
                })
                .to_string();
                let origin = crate::transcription::SegmentOrigin {
                    voice_room: voice_room.clone(),
                    session_room: session_room.to_owned(),
                    session: session.to_owned(),
                };
                if let Some(segment) =
                    crate::transcription::outgoing_segment(&line, &origin, true, false)
                {
                    let _ = std::fs::write(
                        self.backend
                            .directory
                            .join("preview-transcript-segment.json"),
                        json!({
                            "type": crate::transcription::SEGMENT_EVENT_TYPE,
                            "room": segment.room,
                            "payload": segment.payload,
                            "voice_room": voice_room
                        })
                        .to_string(),
                    );
                }
            }
            _ => {}
        }
    }

    /// Niveau de suppression du salon actif pour les scénarios de menu de
    /// message : les détails de la fixture sont remplacés par la réponse du
    /// moteur (client non authentifié), donc le harnais les réinjecte ici et
    /// peut les retirer entre l'armement et la confirmation.
    fn preview_message_delete_power(&mut self, power: i64) {
        let Some(room) = self.preferences.active_room.clone() else {
            return;
        };
        let mut details = self
            .details
            .get(&room)
            .map(|details| (**details).clone())
            .unwrap_or(DetailsSalon {
                membres: Vec::new(),
                adhesions: None,
                moi: 0,
                niveau_etat: 50,
                niveau_invitation: 0,
                niveau_suppression: 50,
                peut_ecrire: true,
                regle_acces: Some("invite".into()),
                encryption: None,
            });
        details.moi = power;
        details.niveau_etat = 50;
        details.niveau_suppression = 50;
        self.details.insert(room.clone(), Arc::new(details));
        let _ = std::fs::write(
            self.backend
                .directory
                .join("preview-message-delete-power.json"),
            json!({"moi": power, "room": room, "niveau_suppression": 50}).to_string(),
        );
    }
}

fn preview_transcript_event(value: &Value) -> Option<sion_matrix::EvenementSion> {
    Some(sion_matrix::EvenementSion {
        salon: value["salon"].as_str()?.to_owned(),
        event_id: value["event_id"].as_str()?.to_owned(),
        type_: value["type"].as_str()?.to_owned(),
        sender: value["sender"].as_str()?.to_owned(),
        ts: value["ts"].as_i64()?,
        content: value.get("content").cloned().unwrap_or(Value::Null),
    })
}
