use super::*;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};

impl SionApp {
    fn import_button(
        &self,
        id: &'static str,
        label: &'static str,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.control(id, action, cx)
            .relative()
            .min_h(px(36.))
            .px(px(14.))
            .py(px(8.))
            .rounded(px(10.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(p.highest)
            .text_color(p.text)
            .child(label)
            .child(self.record_bounds(id))
    }

    pub(super) fn render_board_import(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(overlay) = &self.overlay else {
            return div().into_any_element();
        };
        let p = self.palette;
        let meme = matches!(overlay.kind, OverlayKind::Form(FormKind::ImportMeme));
        let busy = overlay.request.is_some();
        let prepared = overlay.data["import_preview"]["file"].is_string();
        let error = overlay.error.clone();
        let info = overlay.data["import_preview"].clone();
        let fields: HashMap<_, _> = overlay
            .fields
            .iter()
            .map(|f| (f.key, f.input.clone()))
            .collect();
        let value = |key: &str| {
            fields
                .get(key)
                .map(|f| f.read(cx).value().to_string())
                .unwrap_or_default()
        };
        let name = value("name");
        let emoji = value("emoji");
        let source = value("source");
        let url = value("url");
        let start = value("start");
        let end = value("end");
        let gain = value("gain").parse::<f32>().unwrap_or(1.);
        let valid_range = crate::imports::range(&start, &end, if meme { 10. } else { 20. }).is_ok();
        let source_duration = overlay.data["import"]["duration"].as_f64();
        let inside_source = source_duration.is_none_or(|total| {
            crate::imports::range(&start, &end, if meme { 10. } else { 20. })
                .is_ok_and(|(_, end)| end <= total + 0.1)
        });
        let can_prepare =
            !busy && valid_range && inside_source && (!source.is_empty() || !url.trim().is_empty());
        let can_publish = prepared
            && !busy
            && !name.trim().is_empty()
            && name.chars().count() <= 128
            && gain.is_finite()
            && (0. ..=3.).contains(&gain);
        let image = self.color_emoji(
            if emoji.is_empty() {
                if meme { "🎬" } else { "🔊" }
            } else {
                &emoji
            },
            20.,
            window,
        );
        let field = |key: &'static str, locked: bool| {
            div()
                .relative()
                .min_w_0()
                .h(px(36.))
                .px(px(10.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .child(
                    Input::new(&fields[key])
                        .appearance(false)
                        .bordered(false)
                        .disabled(busy || locked)
                        .text_size(px(13.)),
                )
                .child(self.record_bounds(&format!("board-import-{key}")))
        };
        let categories: std::collections::BTreeSet<String> = if meme {
            self.memes
                .iter()
                .map(|entry| entry.category.clone())
                .filter(|s| !s.trim().is_empty())
                .collect()
        } else {
            self.sounds
                .iter()
                .map(|entry| entry.category.clone())
                .filter(|s| !s.trim().is_empty())
                .collect()
        };
        let mut category = field("category", false);
        if !categories.is_empty() {
            let view = cx.entity().downgrade();
            category = category.pr(px(30.)).child(
                div().absolute().right(px(3.)).top(px(5.)).child(
                    Button::new("board-import-category-options")
                        .label("⌄")
                        .ghost()
                        .xsmall()
                        .size(px(24.))
                        .rounded(px(6.))
                        .disabled(busy)
                        .dropdown_menu(move |mut menu, _, _| {
                            for category in &categories {
                                let view = view.clone();
                                let category = category.clone();
                                menu = menu.item(PopupMenuItem::new(category.clone()).on_click(
                                    move |_, window, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            this.act(
                                                UiAction::BoardCategoryValue(category.clone()),
                                                window,
                                                cx,
                                            )
                                        });
                                    },
                                ));
                            }
                            menu
                        }),
                ),
            );
        }
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .font_family("Sion Heading")
                    .text_size(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .child(t(if meme {
                        "memeboard.importTitle"
                    } else {
                        "soundboard.upload"
                    })),
            )
            .child(self.caption(t(if meme {
                "gpui.importLimitsMeme"
            } else {
                "gpui.importLimitsSound"
            })))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(self.import_button(
                        "pick-import-file",
                        t("gpui.ui.choose_a_file"),
                        if busy || prepared {
                            UiAction::Noop
                        } else {
                            UiAction::ImportStage("choose")
                        },
                        cx,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .text_ellipsis()
                            .child(
                                PathBuf::from(&source)
                                    .file_name()
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_default(),
                            ),
                    ),
            )
            .child(self.caption(t("gpui.ui.or_an_http_https_address")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().min_w_0().child(field("url", prepared)))
                    .child(self.import_button(
                        "inspect-import-url",
                        t("gpui.ui.analyze_url"),
                        if busy || prepared || url.trim().is_empty() {
                            UiAction::Noop
                        } else {
                            UiAction::ImportStage("inspect-url")
                        },
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.caption(t("gpui.ui.name_in_the_library")))
                            .child(field("name", false)),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(self.caption("Emoji"))
                            .child(
                                self.control(
                                    "board-import-emoji",
                                    if busy {
                                        UiAction::Noop
                                    } else {
                                        UiAction::BoardEmoji
                                    },
                                    cx,
                                )
                                .relative()
                                .w(px(38.))
                                .h(px(36.))
                                .rounded(px(10.))
                                .bg(p.card)
                                .border_1()
                                .border_color(p.border)
                                .child(image)
                                .child(self.record_bounds("board-import-emoji")),
                            ),
                    ),
            )
            .child(
                div()
                    .child(self.caption(t("soundboard.category")))
                    .child(category),
            )
            .child(
                div()
                    .flex()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.caption(t("gpui.ui.start_seconds_or_mm_ss")))
                            .child(field("start", prepared)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.caption(t("gpui.ui.end_seconds_or_mm_ss")))
                            .child(field("end", prepared)),
                    ),
            );
        if !meme {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .text_size(px(12.))
                            .child(t("soundboard.gain.label"))
                            .child(format!("{}%", (gain * 100.).round())),
                    )
                    .child(
                        div()
                            .relative()
                            .h(px(28.))
                            .child(Slider::new(&self.edit_gain).disabled(busy))
                            .child(self.record_bounds("board-import-gain")),
                    ),
            );
        }
        if prepared {
            let mut preview = self.settings_card().gap(px(8.));
            if let Some(thumbnail) = info["thumbnail"].as_str() {
                preview = preview.child(self.watch_image(thumbnail, 512));
                if let Some(image) = self.images.get(thumbnail) {
                    let size = image.size(0);
                    let ratio = u32::from(size.width) as f32 / u32::from(size.height) as f32;
                    let available =
                        (f32::from(window.viewport_size().width) - 104.).clamp(1., 488.);
                    let width = (130. * ratio).min(available);
                    preview = preview.child(
                        div()
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .h(px(130.))
                            .w_full()
                            .child(
                                img(image.clone())
                                    .flex_shrink_0()
                                    .w(px(width))
                                    .h(px(width / ratio))
                                    .object_fit(ObjectFit::Contain),
                            )
                            .child(self.record_bounds("board-import-thumbnail")),
                    );
                }
            }
            body = body.child(preview.child(self.caption(t_args(
                "gpui.importReady",
                &[(
                    "seconds",
                    format!("{:.2}", info["duration"].as_f64().unwrap_or_default()),
                )],
            ))));
        }
        if let Some(error) = error {
            body = body.child(div().text_size(px(12.)).text_color(p.error).child(error));
        }
        let mut footer =
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(8.))
                .child(self.import_button(
                    "cancel-board-import",
                    t("camera.cancel"),
                    UiAction::Close,
                    cx,
                ));
        if prepared {
            footer = footer
                .child(self.import_button(
                    "change-import-range",
                    t("gpui.ui.edit_the_clip"),
                    if busy {
                        UiAction::Noop
                    } else {
                        UiAction::ImportReset
                    },
                    cx,
                ))
                .child(self.import_button(
                    "listen-import",
                    t("soundboard.gain.test"),
                    if busy {
                        UiAction::Noop
                    } else {
                        UiAction::ImportListen
                    },
                    cx,
                ))
                .child(
                    self.import_button(
                        "publish-import",
                        t("gpui.ui.add_to_the_library"),
                        if can_publish {
                            UiAction::ImportPublish
                        } else {
                            UiAction::Noop
                        },
                        cx,
                    )
                    .bg(p.accent)
                    .text_color(p.on_accent)
                    .opacity(if can_publish { 1. } else { 0.5 }),
                );
        } else {
            footer = footer.child(
                self.import_button(
                    "prepare-import",
                    if busy {
                        t("gpui.importPreparing")
                    } else {
                        t("gpui.importPrepare")
                    },
                    if can_prepare {
                        UiAction::ImportStage("prepare")
                    } else {
                        UiAction::Noop
                    },
                    cx,
                )
                .bg(p.accent)
                .text_color(p.on_accent)
                .opacity(if can_prepare { 1. } else { 0.5 }),
            );
        }
        body = body.child(footer);
        div()
            .id("board-import-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000080))
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .child(
                div()
                    .id("board-import-dialog")
                    .relative()
                    .w(px(560.))
                    .max_w(window.viewport_size().width - px(32.))
                    .max_h(window.viewport_size().height - px(32.))
                    .p(px(20.))
                    .rounded(px(16.))
                    .bg(p.high)
                    .shadow_lg()
                    .border_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .id("board-import-content")
                            .max_h(window.viewport_size().height - px(76.))
                            .overflow_y_scroll()
                            .child(body),
                    )
                    .child(self.record_bounds("board-import-dialog")),
            )
            .into_any_element()
    }

    pub(super) fn listen_import(&mut self, window: &mut Window, _cx: &mut Context<Self>) {
        let Some(overlay) = &self.overlay else { return };
        let Some(file) = overlay.data["import_preview"]["file"]
            .as_str()
            .map(PathBuf::from)
        else {
            return;
        };
        let gain = overlay
            .fields
            .iter()
            .find(|f| f.key == "gain")
            .and_then(|f| f.input.read(_cx).value().parse::<f32>().ok())
            .unwrap_or(1.);
        if !gain.is_finite() || !(0. ..=3.).contains(&gain) {
            return;
        }
        if self.preview_mode {
            self.preview_settings_action("import-listen", &file.to_string_lossy());
            return;
        }
        self.previous_overlay = self.overlay.take();
        self.stop_inline(window);
        self.start_player_gain(file, 0, gain);
    }

    pub(super) fn publish_board_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(overlay) = &self.overlay else { return };
        if overlay.request.is_some() || !overlay.data["import_preview"]["file"].is_string() {
            return;
        }
        let mut fields = overlay.data["import_fields"].clone();
        for field in &overlay.fields {
            fields[field.key] = json!(field.input.read(cx).value().to_string());
        }
        if fields["name"]
            .as_str()
            .is_none_or(|s| s.trim().is_empty() || s.chars().count() > 128)
        {
            return;
        }
        fields["file"] = overlay.data["import_preview"]["file"].clone();
        fields["thumbnail"] = overlay.data["import_preview"]["thumbnail"].clone();
        fields["thumbnail_mime"] = overlay.data["import_preview"]["thumbnail_mime"].clone();
        fields["board"] = json!(overlay.room);
        if self.preview_mode {
            let _ = std::fs::write(
                self.backend.directory.join("preview-import-publish.json"),
                fields.to_string(),
            );
            self.preview_settings_action("import-publish", "");
            return;
        }
        self.act(
            UiAction::Mutate(Mutation::PublishImport, String::new(), fields),
            window,
            cx,
        );
    }

    #[cfg(debug_assertions)]
    pub(super) fn preview_import(
        &mut self,
        id: u64,
        stage: &str,
        fields: Value,
        board: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preview_settings_action("import-stage", stage);
        let source = self.backend.directory.join("preview-source.mp4");
        let data = if stage == "choose" {
            json!({"import":{"source":source,"duration":25.,"name":"Extrait de contrôle"}})
        } else if stage == "inspect-url" {
            json!({"import":{"url":fields["url"],"duration":25.,"name":"Extrait de contrôle"}})
        } else {
            let selection = crate::imports::range(
                fields["start"].as_str().unwrap_or_default(),
                fields["end"].as_str().unwrap_or_default(),
                if fields["meme"] == true { 10. } else { 20. },
            );
            if let Err(error) = selection {
                self.receive(
                    Event::Failed {
                        id: Some(id),
                        message: error.to_string(),
                    },
                    window,
                    cx,
                );
                return;
            }
            let (start, end) = selection.unwrap();
            let file = self
                .backend
                .directory
                .join("cache/imports/preview-clip.mp4");
            let _ = crate::config::private_write(&file, b"fixture");
            let thumbnail = if fields["meme"] == true {
                let path = file.with_file_name("preview-clip_apercu.webp");
                image::RgbaImage::from_pixel(24, 24, image::Rgba([50, 140, 210, 255]))
                    .save(&path)
                    .expect("vignette de contrôle");
                Some(path)
            } else {
                None
            };
            json!({"import_preview":{"file":file,"duration":end-start,"width":320,"height":240,"thumbnail":thumbnail,"thumbnail_mime":"image/webp"},"import_fields":fields,"board":board})
        };
        self.receive(Event::Completed { id, data }, window, cx);
    }
}
