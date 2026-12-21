//! Only explicit development preview profiles can drive these fake acknowledgements.
use super::*;

impl SionApp {
    pub(in crate::ui) fn preview_composer_files(
        &mut self,
        scenario: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        if scenario.starts_with("parity-video-import") {
            if let Ok(path) = std::env::var("SION_GPUI_TEST_YTDLP") {
                self.preferences.ytdlp_path = path.clone();
                crate::tools::set("yt-dlp", path);
            }
        }
        self.preferences.panels.clear();
        if let Some(details) = self
            .preferences
            .active_room
            .as_ref()
            .and_then(|r| self.details.get(r))
            .cloned()
        {
            self.details.insert("!preview-1:sion.test".into(), details);
        }
        self.restore_composer_files();
        if scenario.ends_with("-en") {
            self.preferences.language = "en".into();
            crate::i18n::apply("en");
        }
        self.preview_attachment_fixture(window, cx);
    }

    /// Fichiers de contrôle et commandes du harnais (`choose`, `add`, …) :
    /// la saisie du salon comme celle d'un fil ouvert.
    pub(in crate::ui) fn preview_attachment_fixture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.backend.directory.join("attachment-fixtures");
        std::fs::create_dir_all(&folder).unwrap();
        let image = folder.join("été et capture.png");
        image::RgbaImage::from_pixel(120, 60, image::Rgba([45, 180, 115, 255]))
            .save(&image)
            .unwrap();
        let document = folder.join("notes de test.txt");
        std::fs::write(&document, "Document local de contrôle.\n").unwrap();
        let missing = folder.join("fichier absent.pdf");
        let oversized = folder.join("trop-grand.bin");
        std::fs::File::create(&oversized)
            .unwrap()
            .set_len(crate::composer::MEMORY_LIMIT + 1)
            .unwrap();
        let video = std::env::var("SION_GPUI_TEST_VIDEO")
            .ok()
            .map(PathBuf::from);
        let many = (0..21)
            .map(|i| {
                let p = folder.join(format!("document-{i}.txt"));
                std::fs::write(&p, b"Test").unwrap();
                p
            })
            .collect::<Vec<_>>();
        let manifest = json!({"image":image,"document":document,"missing":missing,"directory":folder,"oversized":oversized,"video":video,"many":many});
        std::fs::write(
            self.backend
                .directory
                .join("preview-attachment-manifest.json"),
            manifest.to_string(),
        )
        .unwrap();
        let command = self
            .backend
            .directory
            .join("preview-attachment-command.json");
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(80))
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
                        let sequence = value["_sequence"].as_u64().unwrap_or(0);
                        this.preview_attachment_command(value, &manifest, window, cx);
                        let _ = std::fs::write(
                            this.backend
                                .directory
                                .join("preview-attachment-command-done.json"),
                            json!({"sequence":sequence,"frame":this.preview_render_count+1})
                                .to_string(),
                        );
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

    fn preview_attachment_command(
        &mut self,
        value: Value,
        manifest: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let room = value["room"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| self.preferences.active_room.clone())
            .unwrap();
        let paths = || {
            value["keys"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|key| {
                    key.as_str()
                        .and_then(|key| manifest[key].as_str())
                        .map(PathBuf::from)
                })
                .collect::<Vec<_>>()
        };
        match value["op"].as_str().unwrap_or("") {
            "choose" => {
                let request = value["request"]
                    .as_u64()
                    .or_else(|| self.files.pickers.keys().max().copied())
                    .unwrap_or(0);
                self.receive(
                    Event::AttachmentsSelected {
                        request,
                        room,
                        paths: paths(),
                    },
                    window,
                    cx,
                );
            }
            "add" => self.add_attachment_paths(room, paths()),
            "text" => self.composer.update(cx, |input, cx| {
                input.set_value(value["text"].as_str().unwrap_or("").to_owned(), window, cx);
                input.focus(window, cx);
            }),
            "scope" => self.act(UiAction::Room(room), window, cx),
            // Ouverture d'un panneau latéral non modal sans clic dans le chat :
            // le popover Compte se referme sur tout clic extérieur, donc le
            // collage doit être prouvé avec le composeur déjà focalisé.
            "page" => match value["page"].as_str().unwrap_or("") {
                "account" => self.open_page(Page::Profile, window, cx),
                "settings" => self.open_page(Page::Appearance, window, cx),
                // Échap est consommé par le champ focalisé du composeur :
                // fermer par la même action que la croix du panneau.
                "close" => self.act(UiAction::Close, window, cx),
                _ => {}
            },
            "ack" | "finish" => {
                let batch = self.files.batches.get(&room).cloned();
                let Some(batch) = batch else {
                    return;
                };
                let request = value["request"].as_u64().unwrap_or(batch.request);
                if value["op"] == "finish" {
                    let result = if value["ok"].as_bool() == Some(true) {
                        Ok(())
                    } else {
                        Err("Échec réseau local de contrôle".into())
                    };
                    self.receive(
                        Event::DraftFinished {
                            request,
                            room,
                            result,
                        },
                        window,
                        cx,
                    );
                } else {
                    let id = value["id"].as_str().map(str::to_owned).or_else(|| {
                        batch
                            .files
                            .iter()
                            .find(|f| {
                                self.preferences
                                    .draft_files
                                    .get(&room)
                                    .is_some_and(|q| q.iter().any(|q| q.id == f.id))
                            })
                            .map(|f| f.id.clone())
                    });
                    if let Some(id) = id {
                        let caption =
                            batch.caption && batch.files.first().is_some_and(|f| f.id == id);
                        self.receive(
                            Event::AttachmentSent {
                                request,
                                room,
                                id,
                                caption,
                            },
                            window,
                            cx,
                        );
                    }
                }
            }
            "clipboard-image" => {
                let bytes = std::fs::read(manifest["image"].as_str().unwrap()).unwrap();
                cx.write_to_clipboard(ClipboardItem::new_image(&gpui::Image::from_bytes(
                    ImageFormat::Png,
                    bytes,
                )));
                self.composer
                    .update(cx, |input, cx| input.focus(window, cx));
            }
            "clipboard-text" => {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    value["text"].as_str().unwrap().into(),
                ));
                self.composer
                    .update(cx, |input, cx| input.focus(window, cx));
            }
            "native-files" => {
                let paths = paths();
                cx.write_to_clipboard(ClipboardItem::new_string_with_json_metadata(
                    "".into(),
                    json!({"sion_local_files":paths}),
                ));
                self.composer
                    .update(cx, |input, cx| input.focus(window, cx));
            }
            "drop" => {
                let paths = paths();
                let bounds = self.module_bounds.borrow()["chat"];
                // `at: "center"` évite de déposer sous un panneau latéral
                // flottant (Compte, dont le popover `.occlude()` couvre le
                // bord gauche du chat) tout en restant un vrai `on_drop`.
                let position = if value["at"].as_str() == Some("center") {
                    point(bounds.center().x, bounds.center().y)
                } else {
                    point(bounds.left() + px(80.), bounds.top() + px(110.))
                };
                window.defer(cx, move |window, cx| {
                    // Même chemin qu'un vrai dépôt du compositeur.
                    for event in [
                        FileDropEvent::Entered {
                            position,
                            paths: ExternalPaths(paths.into_iter().collect()),
                        },
                        FileDropEvent::Submit { position },
                        FileDropEvent::Exited,
                    ] {
                        window.dispatch_event(PlatformInput::FileDrop(event), cx);
                    }
                });
            }
            "restore" => {
                self.preferences.draft_files =
                    Preferences::load(&self.backend.directory).draft_files;
                self.reset_composer_files(window);
                self.restore_composer_files();
            }
            "readonly" => {
                if let Some(details) = self.details.get_mut(&room) {
                    Arc::make_mut(details).peut_ecrire =
                        !value["enabled"].as_bool().unwrap_or(true);
                }
            }
            "reply" => self.act(UiAction::Reply("$preview-0".into()), window, cx),
            "owner" => {
                self.connection = EtatConnexion::Connecte {
                    utilisateur: value["user"].as_str().unwrap().into(),
                    appareil: "fixture".into(),
                    navigateur: false,
                };
                self.reset_composer_files(window);
                self.restore_composer_files();
            }
            _ => {}
        }
    }
}
