//! Explicit development fixtures for exercising the real GPUI views. This
//! module is absent from release builds and never opens a Matrix session.
use super::*;

impl SionApp {
    pub fn preview(&mut self, scenario: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.preview_mode = true;
        self.preview_label = !scenario.starts_with("parity-");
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
        eprintln!("sion-preview-profile: {}", self.backend.directory.display());
        if scenario == "login" {
            self.restoring = false;
            return;
        }
        self.connection = EtatConnexion::Connecte {
            utilisateur: "@apercu:sion.test".into(),
            appareil: "APERCU".into(),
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
        if scenario.starts_with("parity-admin-") {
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
        if scenario == "parity-voice-roster"
            || scenario.starts_with("parity-members-band")
            || scenario == "parity-wave"
            || scenario == "parity-member-menu-admin"
        {
            self.rooms
                .iter_mut()
                .find(|room| room.id == "!preview-3:sion.test")
                .unwrap()
                .voice_users = [
                ("Camille", false, false),
                ("Alex", true, false),
                ("Lou", true, true),
            ]
            .into_iter()
            .map(|(name, muted, deafened)| sion_matrix::UtilisateurVocal {
                id: format!("@{}:sion.test", name.to_lowercase()),
                name: name.into(),
                role: "user",
                avatar_url: None,
                speaking: false,
                muted,
                deafened,
                devices: vec![],
                mobile_only: false,
            })
            .collect();
            self.expanded_voice_rooms
                .insert("!preview-3:sion.test".into());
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
        self.details.insert(
            room.clone(),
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
                    user_id: format!("@{}:sion.test", name.to_lowercase()),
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
            }),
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
        self.board = Some("!preview-board:sion.test".into());
        self.board_can_upload = true;
        self.refresh_list();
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
            "background"
            | "parity-background-focus"
            | "parity-video-performance"
            | "parity-atlas-stall"
            | "parity-backgrounds-all"
            | "parity-settings" => {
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
            "parity-settings" => {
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
                self.open_page(Page::ChatSettings, window, cx);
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
        if let Some(scenario) = scenario.strip_prefix("parity-") {
            self.preferences.panels.clear();
            self.notice = None;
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
            self.composer.update(cx, |input, cx| {
                input.set_placeholder("Message #Général", window, cx)
            });
            match scenario {
                "rail" => self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Rail,
                "hidden" => {
                    self.preferences.layout.sidebar_mode = crate::layout::SidebarMode::Hidden
                }
                "sidebar-right" => self.preferences.layout.sidebar_side = "right".into(),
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
        if scenario == "parity-large-members" || scenario == "parity-members-band-large" {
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
        if scenario == "parity-empty-history" {
            self.notice = None;
            self.preferences.panels.clear();
            self.timelines.get_mut(&room).unwrap().messages.clear();
            self.preferences.active_room = None;
            self.select_room(room.clone(), window, cx);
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
        if matches!(scenario, "parity-chat-albums" | "parity-chat-albums-async") {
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
                    let url = format!("mxc://sion.test/album-{index}");
                    let bitmap = image::RgbaImage::from_fn(width, height, |x, y| {
                        image::Rgba([
                            (45 + (index * 25) % 170) as u8,
                            (75 + (x / 8) % 140) as u8,
                            (50 + (y / 8) % 160) as u8,
                            255,
                        ])
                    });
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
                        message.reactions = Some(vec![sion_matrix::Reaction {
                            emoji: "🎉".into(),
                            count: 2,
                            user_ids: vec!["@camille:sion.test".into(), "@apercu:sion.test".into()],
                            event_ids: BTreeMap::new(),
                        }]);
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
        if matches!(scenario, "parity-chat-documents" | "parity-history-scroll") {
            self.notice = None;
            self.preferences.panels.clear();
            let template = self.timelines[&room].messages[0].clone();
            self.timelines.get_mut(&room).unwrap().messages = (0..if scenario == "parity-history-scroll" {80} else {12}).map(|i| {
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
        if matches!(
            scenario,
            "parity-chat-attachments"
                | "parity-chat-images"
                | "parity-chat-albums"
                | "parity-chat-albums-async"
                | "parity-empty-history"
                | "parity-chat-documents"
                | "parity-history-scroll"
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
            self.board = Some("!preview-board:sion.test".into());
            self.board_can_upload = true;
            self.board_category[usize::from(scenario.ends_with("meme"))] = "Jeux".into();
            self.preferences.panels = vec![
                if scenario.ends_with("meme") {
                    "memeboard"
                } else {
                    "soundboard"
                }
                .into(),
            ];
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
        if scenario.starts_with("parity-pins") {
            self.preview_pins(scenario, window, cx);
        }
        if scenario.starts_with("parity-composer-") || scenario.starts_with("parity-video-import") {
            self.preview_composer_files(scenario, window, cx);
        }
        self.persist();
        cx.notify();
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
