//! Explicit development fixtures for exercising the real GPUI views. This
//! module is absent from release builds and never opens a Matrix session.
use super::*;

impl SionApp {
    pub fn preview(&mut self, scenario: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.preview_mode = true;
        if scenario == "login" {
            self.restoring = false;
            return;
        }
        self.connection = EtatConnexion::Connecte {
            utilisateur: "@apercu:sion.test".into(),
            appareil: "APERCU".into(),
        };
        self.restoring = false;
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
                created_at: 0,
                last_activity: 0,
                is_dm: false,
                dm_user_id: None,
                is_soundboard: false,
                is_space: false,
                space_children: vec![],
                common_room_ids: vec![],
                membership: "join".into(),
                board_room_id: None,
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
            is_soundboard: false,
            is_space: true,
            space_children: rooms.iter().map(|room| room.id.clone()).collect(),
            common_room_ids: vec![],
            membership: "join".into(),
            board_room_id: None,
        };
        rooms.push(space);
        self.rooms = rooms;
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
        self.details.insert(
            room.clone(),
            DetailsSalon {
                membres: vec![],
                adhesions: None,
                moi: 100,
                niveau_etat: 50,
                niveau_invitation: 0,
                niveau_suppression: 50,
                peut_ecrire: true,
                regle_acces: Some("invite".into()),
            },
        );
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
        self.refresh_list();
        match scenario {
            "settings" => self.open_page(Page::Appearance, window, cx),
            "audio" => self.open_page(Page::Audio, window, cx),
            "camera" => self.open_page(Page::Camera, window, cx),
            "models" => self.open_page(Page::Models, window, cx),
            "emoji" => self.open_page(Page::Emoji, window, cx),
            "notifications" => self.open_page(Page::Notifications, window, cx),
            "import-sound" => self.open_form(FormKind::ImportSound, String::new(), window, cx),
            "import-video" => self.open_form(FormKind::ImportMeme, String::new(), window, cx),
            "admin" => {
                self.open_page(Page::Admin, window, cx);
                if let Some(overlay) = &mut self.overlay {
                    overlay.request = None;
                    overlay.data = json!({"admins": ["@apercu:sion.test"], "accounts": [{"id": "@camille:sion.test", "admin": false, "suspended": true, "isolated": true}, {"id": "@alex:sion.test", "admin": true, "suspended": false, "isolated": false}]});
                }
            }
            "poll" => self.open_form(FormKind::Poll, String::new(), window, cx),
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
        cx.notify();
    }
}
