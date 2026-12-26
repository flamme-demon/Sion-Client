use super::*;
use super::boards::tts_model_label;
use gpui_component::menu::DropdownMenu;

impl SionApp {
    pub(super) fn render_board_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(overlay) = &self.overlay else {
            return div().into_any_element();
        };
        let p = self.palette;
        let sound = matches!(overlay.kind, OverlayKind::Form(FormKind::EditSound));
        let busy = overlay.request.is_some();
        let testing = overlay.data["testing"].as_bool().unwrap_or(false);
        let error = overlay.error.clone();
        let fields = overlay.inputs();
        let value = |key: &str| {
            fields.get(key).map(|f| f.read(cx).value().to_string()).unwrap_or_default()
        };
        let name = value("name");
        let emoji = value("emoji");
        let gain = value("gain").parse::<f32>().unwrap_or(1.);
        let changed = overlay.fields.iter().any(|f| {
            overlay.data["original_fields"][f.key].as_str()
                != Some(f.input.value(cx).as_ref())
        });
        // Editing a sound can be saved without a change, editing a meme
        // requires one.
        let valid = !name.trim().is_empty() && (sound || changed) && !busy;
        let tts_model = if sound {
            self.sounds
                .iter()
                .find(|s| s.event_id == overlay.target)
                .and_then(|s| s.tts_model.clone())
        } else {
            None
        };
        let mut categories: std::collections::BTreeSet<String> = if sound {
            self.sounds.iter().map(|s| s.category.clone()).collect()
        } else {
            self.memes.iter().map(|m| m.category.clone()).collect()
        };
        categories.retain(|s| !s.trim().is_empty());
        let image = self.color_emoji(
            if emoji.is_empty() {
                if sound { "🔊" } else { "🎬" }
            } else {
                &emoji
            },
            20.,
            window,
        );
        let field = |key: &'static str| {
            self.board_field(&fields[key], &format!("board-edit-{key}"), busy)
        };
        let mut emoji_field = div().flex().flex_col().gap(px(4.)).flex_shrink_0().child(
            div().text_size(px(12.)).child(t(if sound {
                "soundboard.emoji"
            } else {
                "chat.emojiTab"
            })),
        );
        let mut emoji_buttons = div().flex().items_center().gap(px(4.)).child(
            self.control(
                "board-edit-emoji",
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
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .child(image)
            .child(self.record_bounds("board-edit-emoji")),
        );
        if !emoji.is_empty() {
            emoji_buttons = emoji_buttons.child(
                self.icon_control(
                    "board-emoji-clear",
                    IconName::X,
                    if busy {
                        UiAction::Noop
                    } else {
                        UiAction::ClearBoardEmoji
                    },
                    cx,
                )
                .relative()
                .size(px(22.))
                .p(px(2.))
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(t(if sound {
                        "soundboard.emojiClear"
                    } else {
                        "memeboard.emojiClear"
                    }))
                    .build(window, cx)
                })
                .child(self.record_bounds("board-emoji-clear")),
            );
        }
        emoji_field = emoji_field.child(emoji_buttons);
        let mut category = field("category");
        if !categories.is_empty() {
            let view = cx.entity().downgrade();
            category = category.pr(px(30.)).child(
                div()
                    .absolute()
                    .right(px(3.))
                    .top(px(5.))
                    .child(
                        Button::new("board-category-options")
                            .label("⌄")
                            .ghost()
                            .xsmall()
                            .size(px(24.))
                            .rounded(px(6.))
                            .disabled(busy)
                            .dropdown_menu(actions_menu(category_choices(categories), view)),
                    )
                    .child(self.record_bounds("board-category-options")),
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
                    .child(t(if sound {
                        "soundboard.editTitle"
                    } else {
                        "memeboard.editTitle"
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_size(px(12.)).child(t(if sound {
                                "soundboard.label"
                            } else {
                                "channels.editName"
                            })))
                            .child(field("name")),
                    )
                    .child(emoji_field),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(div().text_size(px(12.)).child(t("soundboard.category")))
                    .child(category),
            );
        // Generated sound: badge and model.
        if let Some(model) = tts_model.as_deref() {
            body = body.child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(10.))
                    .bg(p.card)
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(px(5.))
                            .py(px(1.))
                            .rounded_full()
                            .bg(p.accent)
                            .text_color(p.on_accent)
                            .text_size(px(9.))
                            .font_weight(FontWeight::BOLD)
                            .child(t("tts.badge")),
                    )
                    .child(t_args(
                        "tts.generatedWith",
                        &[("model", tts_model_label(model).to_owned())],
                    ))
                    .child(self.record_bounds("board-edit-tts")),
            );
        }
        if sound {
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
                    .child(Slider::new(&self.edit_gain).disabled(busy))
                    .child(
                        self.control(
                            "board-test-sound",
                            if busy || testing {
                                UiAction::Noop
                            } else {
                                UiAction::BoardTest
                            },
                            cx,
                        )
                        .relative()
                        .px(px(14.))
                        .py(px(8.))
                        .rounded(px(10.))
                        .bg(p.highest)
                        .text_color(p.text)
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .max_w(px(110.))
                        .opacity(if busy || testing { 0.5 } else { 1. })
                        .child(format!("▶ {}", t("soundboard.gain.test")))
                        .child(self.record_bounds("board-test-sound")),
                    ),
            );
        }
        if let Some(error) = error {
            body = body.child(div().text_size(px(12.)).text_color(p.error).child(error));
        }
        let mut button = |id: &'static str, label: SharedString, action: UiAction, primary: bool| {
            self.control(id, action, cx)
                .relative()
                .px(px(14.))
                .py(px(8.))
                .rounded(px(10.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .bg(if primary { p.accent } else { p.highest })
                .text_color(if primary { p.on_accent } else { p.text })
                .child(label)
        };
        // Labels: "Save" and "…" for a sound, "Save" and "Saving…" for a meme.
        let cancel_label: SharedString = t("common.cancel").into();
        let save_label: SharedString = if busy {
            if sound {
                "…".into()
            } else {
                t("common.saving").into()
            }
        } else {
            t("common.save").into()
        };
        body = body.child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(button(
                    "cancel-board-edit",
                    cancel_label,
                    UiAction::Close,
                    false,
                ))
                .child(
                    button(
                        "save-board-edit",
                        save_label,
                        if valid {
                            UiAction::Submit
                        } else {
                            UiAction::Noop
                        },
                        true,
                    )
                    .opacity(if valid { 1. } else { 0.5 })
                    .child(self.record_bounds("save-board-edit")),
                ),
        );
        self.modal_backdrop("board-edit-backdrop", rgba(0x00000080), None, cx)
            .flex()
            .items_center()
            .justify_center()
            .capture_any_mouse_down(|event, _, cx| {
                if event.button == MouseButton::Right {
                    cx.stop_propagation();
                }
            })
            .child(
                div()
                    .id("board-edit-dialog")
                    .relative()
                    .w(px(if sound { 560. } else { 420. }))
                    .max_w(relative(0.95))
                    .max_h(relative(0.95))
                    .p(px(20.))
                    .rounded(px(16.))
                    .bg(p.high)
                    .text_color(p.text)
                    .shadow_lg()
                    .child(self.record_bounds("board-edit-dialog"))
                    .child(body),
            )
            .into_any_element()
    }

    pub(super) fn test_board_sound(&mut self, cx: &mut Context<Self>) {
        let Some(overlay) = self
            .overlay
            .as_ref()
            .filter(|o| matches!(o.kind, OverlayKind::Form(FormKind::EditSound)))
        else {
            return;
        };
        if overlay.request.is_some() || overlay.data["testing"] == true {
            return;
        }
        let Some(sound) = self.sounds.iter().find(|s| s.event_id == overlay.target) else {
            return;
        };
        let url = sound.mxc_url.clone();
        let gain = overlay
            .fields
            .iter()
            .find(|f| f.key == "gain")
            .and_then(|f| f.input.value(cx).parse::<f32>().ok())
            .unwrap_or(1.)
            .clamp(0., 3.);
        if self.preview_mode {
            #[cfg(debug_assertions)]
            let _ = std::fs::write(
                self.backend.directory.join("preview-board-test.json"),
                json!({"url":url,"gain":gain,"local":true}).to_string(),
            );
            return;
        }
        let request = self.next_request();
        let overlay = self.overlay.as_mut().unwrap();
        overlay.data["testing"] = json!(true);
        overlay.data["test_request"] = json!(request);
        overlay.error = None;
        self.backend
            .dispatch(Action::TestSound { request, url, gain });
    }
}
