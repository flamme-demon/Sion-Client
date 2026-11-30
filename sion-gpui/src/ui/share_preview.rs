//! Local frames through the real receiver and secondary windows, with no call.
use super::*;

const KEY: &str = "Partage fictif";

impl SionApp {
    pub(super) fn preview_share_stream(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.voice.room = Some("!preview-3:sion.test".into());
        // Catalogue explicite : comme un vrai appel, un flux suspendu par le
        // budget reste dans la sélection et garde sa tuile (sans pixels).
        self.voice.video_streams = vec![crate::video_budget::StreamInfo {
            key: KEY.into(),
            camera: false,
            receiving: true,
        }];
        // Journal des émissions de pointeur à la frontière du service, après
        // la garde : le harnais distingue une tentative réelle d'un refus.
        self.backend.voice.preview_cursor_enable();
        self.preview_share_frame(1280, 720, false, window, cx);
        let command = self.backend.directory.join("preview-share-command.json");
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                let Ok(bytes) = std::fs::read(&command) else { continue };
                let Ok(value) = serde_json::from_slice::<Value>(&bytes) else { continue };
                let _ = std::fs::remove_file(&command);
                if view.update_in(cx, |this, window, cx| {
                    match value["action"].as_str().unwrap() {
                        "frame" => {
                            let width = value["width"].as_u64().unwrap_or(1280).clamp(2, 1920) as u32;
                            let height = value["height"].as_u64().unwrap_or(720).clamp(2, 1080) as u32;
                            for _ in 0..value["count"].as_u64().unwrap_or(1).clamp(1, 200) {
                                this.preview_share_frame(width, height, value["red"] == true, window, cx);
                            }
                        }
                        "detach" => this.act(UiAction::Popout(KEY.into()), window, cx),
                        "pip" => this.act(UiAction::Pip(KEY.into()), window, cx),
                        // Commandes de l'incrustation : mêmes méthodes que les
                        // clics de la pastille et les gestes sur la tuile.
                        "pip-mute" => {
                            if let Some(handle) = this.pips.get(KEY) {
                                let _ = handle.update(cx, |view, _, cx| view.preview_toggle_mute(cx));
                            }
                        }
                        "pip-cursor" => {
                            if let Some(handle) = this.pips.get(KEY) {
                                let _ = handle.update(cx, |view, _, cx| view.preview_toggle_cursor(cx));
                            }
                        }
                        "pip-move" => {
                            let x = value["x"].as_f64().unwrap_or(0.5) as f32;
                            let y = value["y"].as_f64().unwrap_or(0.5) as f32;
                            if let Some(handle) = this.pips.get(KEY) {
                                let _ = handle.update(cx, |view, window, cx| {
                                    view.preview_move(KEY, x, y, window, cx)
                                });
                            }
                        }
                        "pip-dblclick" => {
                            if let Some(handle) = this.pips.get(KEY) {
                                let _ = handle.update(cx, |view, window, cx| {
                                    view.preview_double_click(KEY, window, cx)
                                });
                            }
                        }
                        "pip-back" => {
                            if let Some(handle) = this.pips.get(KEY) {
                                let _ = handle.update(cx, |view, window, cx| {
                                    view.preview_back(window, cx)
                                });
                            }
                        }
                        "remove" => this.receive_voice(crate::voice::VoiceEvent::RemoveVideo(KEY.into()), window, cx),
                        // Budget vidéo : les pixels partent, la tuile reste.
                        // Aucun pointeur ne doit plus être normalisé dessus.
                        "suspend" => this.receive_voice(
                            crate::voice::VoiceEvent::VideoSuspended(KEY.into()),
                            window,
                            cx,
                        ),
                        // Plein écran de la vue simple : même action que le
                        // bouton de la tuile et le double-clic.
                        "fullscreen" => this.act(UiAction::ShareFullscreen(KEY.into()), window, cx),
                        "leave" => this.receive_voice(crate::voice::VoiceEvent::State(Default::default()), window, cx),
                        "join" => this.voice.room = Some("!preview-3:sion.test".into()),
                        "status" => {},
                        _ => panic!("unknown share fixture command"),
                    }
                    let secondary = |handle: Option<&WindowHandle<popout::VideoPopout>>, cx: &mut Context<Self>| {
                        handle.and_then(|h| h.update(cx, |view, window, cx| {
                            let stats = window.image_upload_diagnostics().unwrap();
                            cx.notify();
                            json!({"keys":stats.live_keys,"textures":stats.live_textures,
                                "pending":stats.pending_uploads,"pending_bytes":stats.pending_bytes,
                                "size":view.frame().map(|f| [u32::from(f.size(0).width),u32::from(f.size(0).height)])})
                        }).ok())
                    };
                    let popout = secondary(this.popouts.get(KEY), cx);
                    let pip = secondary(this.pips.get(KEY), cx);
                    // État des commandes du PiP, fusionné dans le rapport de
                    // la fenêtre secondaire pour que le scénario vérifie ce
                    // que la pastille affiche réellement.
                    let pip_extra = this
                        .pips
                        .get(KEY)
                        .and_then(|handle| {
                            handle
                                .update(cx, |view, window, cx| view.pip_status(window, cx))
                                .ok()
                        });
                    let pip_open = this.pips.contains_key(KEY);
                    let mut pip = pip;
                    if let (Some(Value::Object(extra)), Some(Value::Object(objet))) =
                        (pip_extra, pip.as_mut())
                    {
                        objet.extend(extra);
                    }
                    let stats = window.image_upload_diagnostics().unwrap();
                    let report = json!({"id":value["id"],"windows":cx.windows().len(),
                        "streams":this.videos.len(),"main":{"keys":stats.live_keys,"textures":stats.live_textures,
                            "pending":stats.pending_uploads,"pending_bytes":stats.pending_bytes},
                        "popout":popout,"pip":pip,"pip_open":pip_open,
                        "fullscreen":this.fullscreen_share.is_some(),
                        "cursor":this.backend.voice.preview_cursor_log()});
                    std::fs::write(this.backend.directory.join("preview-share-report.json"), report.to_string()).unwrap();
                    cx.notify();
                }).is_err() { break }
            }
        }).detach();
    }

    fn preview_share_frame(
        &mut self,
        width: u32,
        height: u32,
        red: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // RenderImage uses BGRA. Retain a gradient for the initial screenshot.
        let image = image::RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba(if red {
                [20, 30, 220, 255]
            } else {
                [220, (y * 80 / height) as u8, (x * 40 / width) as u8, 255]
            })
        });
        self.backend.voice.frames.push(
            KEY.into(),
            Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
        );
        self.receive_voice(crate::voice::VoiceEvent::Frames, window, cx);
    }
}
