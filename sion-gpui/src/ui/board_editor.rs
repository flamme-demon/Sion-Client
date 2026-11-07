use super::*;

impl SionApp {
    pub(super) fn render_board_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(overlay) = &self.overlay else {
            return div().into_any_element();
        };
        let p = self.palette;
        let sound = matches!(overlay.kind, OverlayKind::Form(FormKind::EditSound));
        let busy = overlay.request.is_some();
        let value = |key: &str| {
            overlay
                .fields
                .iter()
                .find(|f| f.key == key)
                .map(|f| f.input.read(cx).value().to_string())
                .unwrap_or_default()
        };
        let changed = overlay.fields.iter().any(|f| {
            overlay.data["original_fields"][f.key].as_str()
                != Some(f.input.read(cx).value().as_ref())
        });
        let valid = !value("name").trim().is_empty() && changed && !busy;
        let field = |key: &str, width: Option<f32>| {
            let input = overlay.fields.iter().find(|f| f.key == key).unwrap();
            div()
                .relative()
                .min_w_0()
                .when_some(width, |d, width| d.w(px(width)).flex_shrink_0())
                .when(width.is_none(), |d| d.flex_1())
                .h(px(38.))
                .px(px(10.))
                .rounded(px(10.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .child(
                    Input::new(&input.input)
                        .appearance(false)
                        .bordered(false)
                        .disabled(busy)
                        .text_size(px(13.)),
                )
                .child(self.record_bounds(&format!("board-edit-{key}")))
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .font_family("Sion Heading")
                    .text_size(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .child(overlay.title.clone()),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(field("name", None))
                    .child(field("emoji", Some(72.))),
            )
            .child(self.caption(t("soundboard.category")))
            .child(field("category", None));
        if sound {
            let gain = value("gain").parse::<f32>().unwrap_or(1.);
            body = body
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .text_size(px(12.))
                        .child("Volume")
                        .child(format!("{} %", (gain * 100.).round())),
                )
                .child(Slider::new(&self.edit_gain).disabled(busy));
        }
        if let Some(error) = &overlay.error {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(error.clone()),
            );
        }
        let mut button =
            |id: &'static str, label: &'static str, action: UiAction, primary: bool| {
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
        body = body.child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(button(
                    "cancel-board-edit",
                    t("camera.cancel"),
                    UiAction::Close,
                    false,
                ))
                .child(
                    button(
                        "save-board-edit",
                        if busy {
                            "Enregistrement…"
                        } else {
                            t("channels.save")
                        },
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
        div()
            .id("board-edit-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000080))
            .flex()
            .items_center()
            .justify_center()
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
}
