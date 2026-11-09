//! Explicit fake data and delayed replies. Never opens a Matrix session.
use super::*;

impl SionApp {
    pub(in crate::ui) fn preview_pins(
        &mut self,
        scenario: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        self.preferences.panels = vec!["pins".into()];
        if scenario.ends_with("-en") {
            self.preferences.language = "en".into();
            crate::i18n::apply("en");
        }
        let zone = if scenario.ends_with("-top") {
            "top"
        } else if scenario.ends_with("-bottom") {
            "bottom"
        } else {
            "right"
        };
        self.preferences
            .panel_positions
            .insert("pins".into(), zone.into());
        if zone != "right" {
            self.preferences.layout.set_size(zone, 120.);
        }
        let room = self.preferences.active_room.clone().unwrap();
        let template = self.active_messages()[0].clone();
        for (event, text, mime) in [
            (
                "$old-text",
                "## Installer Sion\n\n- **Télécharger** [le client](https://sion.test)\n- `cargo run`\n\n```rust\nfn main() { println!(\"Bonjour\"); }\n```",
                None,
            ),
            (
                "$old-image",
                "Une image épinglée, **avec sa légende**.",
                Some("image/png"),
            ),
            (
                "$old-video",
                "Une vidéo épinglée.",
                Some("video/x-matroska"),
            ),
            ("$old-missing", "Un message supprimé.", None),
            (
                "$old-error",
                "Une lecture qui échoue puis peut être relancée.",
                None,
            ),
        ] {
            let mut message = template.clone();
            message.id = event.trim_start_matches('$').into();
            message.event_id = event.into();
            message.text = text.into();
            message.ts = 1_760_000_000_000;
            message.user = "Camille au nom très long pour garder une date accessible".into();
            message.sender_id = "@camille:sion.test".into();
            message.attachments = None;
            message.reply_to = None;
            message.reactions = None;
            message.poll = None;
            if let Some(mime) = mime {
                let url = format!("mxc://sion.test/{event}");
                let thumbnail = format!("mxc://sion.test/thumbnail-{event}");
                let bitmap = image::RgbaImage::from_fn(256, 128, |x, y| {
                    image::Rgba([(50 + x / 2) as u8, (50 + y) as u8, 140, 255])
                });
                let image = Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)]));
                self.images.insert(thumbnail.clone(), image.clone());
                if mime.starts_with("image/") {
                    self.images.insert(url.clone(), image);
                }
                message.attachments = Some(vec![sion_matrix::PieceJointe {
                    id: format!("image-{event}"),
                    name: if mime.starts_with("image/") {
                        "Capture.png"
                    } else {
                        "Extrait.mkv"
                    }
                    .into(),
                    size: 20000,
                    mime_type: mime.into(),
                    url,
                    thumbnail_url: Some(thumbnail),
                    width: Some(256),
                    height: Some(128),
                }]);
            }
            self.pin_ui.fixture_messages.insert(event.into(), message);
        }
        self.pin_ui
            .fixture_messages
            .insert(template.event_id.clone(), template);
        let count = if scenario.ends_with("-large") { 512 } else { 6 };
        let summaries = self.fixture_pin_summaries(count);
        self.receive(
            Event::Pins {
                room,
                pins: summaries,
            },
            window,
            cx,
        );
        self.refresh_list();
        let command = self.backend.directory.join("preview-pin-command.json");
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
                        this.preview_pin_command(value, window, cx);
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

    fn fixture_pin_summaries(&self, count: usize) -> Vec<sion_matrix::ResumeEpingle> {
        let current = self
            .active_messages()
            .first()
            .map(|m| m.event_id.as_str())
            .unwrap_or("$preview-0");
        (0..count)
            .map(|i| {
                let event = match i {
                    0 => current,
                    1 => "$old-text",
                    2 => "$old-image",
                    3 => "$old-video",
                    4 => "$old-missing",
                    5 => "$old-error",
                    _ => "$old-text",
                };
                let message = &self.pin_ui.fixture_messages[event];
                let image = message.attachments.as_ref().and_then(|a| a.first());
                sion_matrix::ResumeEpingle {
                    event_id: if i < 6 {
                        event.into()
                    } else {
                        format!("$old-extra-{i}")
                    },
                    sender: message.user.clone(),
                    ts: message.ts,
                    text: message.text.clone(),
                    loaded: i == 0,
                    media: image.map(|a| {
                        if a.mime_type.starts_with("image/") {
                            "image"
                        } else {
                            "video"
                        }
                    }),
                    media_url: image.and_then(|a| a.thumbnail_url.clone()),
                    source_url: image.map(|a| a.url.clone()),
                }
            })
            .collect()
    }

    fn preview_pin_command(&mut self, value: Value, window: &mut Window, cx: &mut Context<Self>) {
        let room = self.preferences.active_room.clone().unwrap();
        match value["op"].as_str().unwrap_or("") {
            "reply" | "missing" | "error" => {
                let current = self
                    .overlay
                    .as_ref()
                    .filter(|o| matches!(o.kind, OverlayKind::MessagePreview(_)));
                let request = value["request"]
                    .as_u64()
                    .or_else(|| current.and_then(|o| o.request))
                    .unwrap_or(0);
                let target = value["event"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| current.map(|o| o.target.clone()))
                    .unwrap_or_default();
                let scope = value["room"].as_str().unwrap_or(&room).to_owned();
                let result = match value["op"].as_str().unwrap() {
                    "missing" => Ok(None),
                    "error" => Err("Erreur locale de contrôle".into()),
                    _ => {
                        let mut message = self.pin_ui.fixture_messages.get(&target).cloned();
                        if let Some(message) = &mut message {
                            if value["long"].as_bool() == Some(true) {
                                message.text = (0..120).map(|i| format!("## Partie {i}\n\nUn message ancien très long, avec du **Markdown**.\n\n")).collect();
                            }
                            if value["own"].as_bool() == Some(true) {
                                message.sender_id = self.user_id().into();
                                message.user = "Aperçu".into();
                            }
                        }
                        Ok(message)
                    }
                };
                self.receive(
                    Event::MessageRead {
                        request,
                        room: scope,
                        event: target,
                        result,
                    },
                    window,
                    cx,
                );
            }
            "pins-error" => self.receive(
                Event::PinsFailed {
                    room,
                    message: "Erreur locale des épinglés".into(),
                },
                window,
                cx,
            ),
            "pins" => {
                let pins =
                    self.fixture_pin_summaries(value["count"].as_u64().unwrap_or(6) as usize);
                self.receive(Event::Pins { room, pins }, window, cx);
            }
            "scope" => self.act(
                UiAction::Room(
                    value["room"]
                        .as_str()
                        .unwrap_or("!preview-1:sion.test")
                        .into(),
                ),
                window,
                cx,
            ),
            "move" => self.act(
                UiAction::MovePanel("pins".into(), value["zone"].as_str().unwrap().into()),
                window,
                cx,
            ),
            "open" => self.act(
                UiAction::Jump(value["event"].as_str().unwrap().into()),
                window,
                cx,
            ),
            "video" => {
                let path = PathBuf::from(std::env::var("SION_GPUI_TEST_VIDEO").unwrap());
                if let Some(request) = self.inline.as_ref().and_then(|p| p.request) {
                    self.receive(
                        Event::OpenFile {
                            request,
                            path,
                            name: "Extrait.mkv".into(),
                        },
                        window,
                        cx,
                    );
                }
            }
            _ => {}
        }
    }
}
