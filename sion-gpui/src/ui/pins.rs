use super::*;
use chrono::Datelike;
use markdown::mdast::Node;
#[cfg(debug_assertions)]
mod fixture;

pub(super) struct PinRow {
    pub summary: sion_matrix::ResumeEpingle,
    text: std::sync::OnceLock<String>,
}
impl PinRow {
    pub fn new(summary: sion_matrix::ResumeEpingle) -> Self {
        Self {
            summary,
            text: Default::default(),
        }
    }
    fn text(&self) -> &str {
        self.text.get_or_init(|| plain_preview(&self.summary.text))
    }
}

#[derive(Default)]
pub(super) struct PinUi {
    pub errors: HashMap<String, String>,
    pub highlight: Option<(String, Instant)>,
    pub composer_target: Option<(String, String, String)>,
    horizontal: ScrollHandle,
    vertical: UniformListScrollHandle,
    #[cfg(debug_assertions)]
    fixture_messages: HashMap<String, Message>,
}

/// Keep words and code, discard Markdown punctuation. Bound work independently
/// of the full message length; only two lines are displayed in the pin list.
pub(super) fn plain_preview(raw: &str) -> String {
    let mut end = raw.len().min(8192);
    while !raw.is_char_boundary(end) {
        end -= 1;
    }
    let source = &raw[..end];
    fn walk(node: &Node, out: &mut String) {
        let block = matches!(
            node,
            Node::Root(_)
                | Node::Paragraph(_)
                | Node::Heading(_)
                | Node::Blockquote(_)
                | Node::List(_)
                | Node::ListItem(_)
                | Node::Table(_)
                | Node::TableRow(_)
                | Node::TableCell(_)
                | Node::Code(_)
        );
        if block {
            out.push(' ');
        }
        if let Some(children) = node.children() {
            for child in children {
                walk(child, out);
            }
        } else {
            match node {
                Node::Image(image) => out.push_str(&image.alt),
                Node::ImageReference(image) => out.push_str(&image.alt),
                Node::Break(_) => out.push(' '),
                Node::Html(_) | Node::Definition(_) | Node::FootnoteDefinition(_) => {}
                _ => out.push_str(&node.to_string()),
            }
        }
        if block {
            out.push(' ');
        }
    }
    let mut output = String::new();
    match markdown::to_mdast(source, &markdown::ParseOptions::gfm()) {
        Ok(node) => walk(&node, &mut output),
        Err(_) => output.push_str(source),
    }
    let text = output.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut clipped: String = text.chars().take(512).collect();
    if end < raw.len() || text.chars().count() > 512 {
        clipped.push('…');
    }
    clipped
}

fn short_date(ts: i64) -> String {
    if ts == 0 {
        return String::new();
    }
    let Some(date) =
        chrono::DateTime::from_timestamp_millis(ts).map(|d| d.with_timezone(&chrono::Local))
    else {
        return String::new();
    };
    let month = t("gpui.shortMonths")
        .split('|')
        .nth(date.month0() as usize)
        .unwrap_or("");
    t_args(
        "gpui.shortDate",
        &[
            ("day", date.day().to_string()),
            ("month", month.into()),
            ("year", date.year().to_string()),
        ],
    )
}

impl SionApp {
    pub(super) fn render_pins(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let room = self.preferences.active_room.clone().unwrap_or_default();
        let rows = self.pins.get(&room).cloned();
        let error = self.pin_ui.errors.get(&room).cloned();
        let zone = self
            .preferences
            .panel_positions
            .get("pins")
            .map(String::as_str)
            .unwrap_or("right");
        let horizontal = crate::layout::horizontal(zone);
        let zone_height = self.preferences.layout.size(zone).min(
            f32::from(window.viewport_size().height)
                * if self.has_zone("top") && self.has_zone("bottom") {
                    0.35
                } else {
                    0.45
                },
        );
        let compact = horizontal && zone_height <= 180.;
        let row_height = if compact {
            (zone_height - 42.).clamp(38., 78.)
        } else if horizontal {
            78.
        } else {
            72.
        };
        let width = if compact { 210. } else { 250. };
        let media = if compact {
            (zone_height - 62.).clamp(24., 40.)
        } else {
            56.
        };
        let mut body = div()
            .id("pins-body")
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .px(px(if horizontal { 10. } else { 6. }))
            .pb(px(if compact { 4. } else { 6. }));
        if self.preview_mode {
            body = body.child(self.record_bounds("pins-body"));
        }
        if let Some(error) = error {
            body = body.child(
                div()
                    .py_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .text_size(px(12.))
                    .text_color(self.palette.error)
                    .child(t("gpui.pinsLoadFailed"))
                    .child(div().line_clamp(2).child(error))
                    .child(
                        self.button(
                            "pins-retry",
                            t("chat.videoRetry"),
                            UiAction::RefreshPins,
                            cx,
                        )
                        .when(self.preview_mode, |b| {
                            b.relative().children([self.record_bounds("pins-retry")])
                        }),
                    ),
            );
        }
        let Some(rows) = rows else {
            if !self.pin_ui.errors.contains_key(&room) {
                body = body.child(
                    div()
                        .px_2()
                        .py(px(10.))
                        .child(self.caption(t("chat.loading"))),
                );
            }
            return body.into_any_element();
        };
        if rows.is_empty() {
            return body
                .child(
                    div()
                        .px_2()
                        .py(px(10.))
                        .child(self.caption(t("chat.pinnedNone"))),
                )
                .into_any_element();
        }
        if horizontal {
            let per_column = if compact {
                1
            } else {
                ((zone_height - 42.) / 84.).floor().max(1.) as usize
            };
            let count = rows.len().div_ceil(per_column);
            let sizes = Rc::new(vec![
                size(
                    px(width + 6.),
                    px(row_height * per_column as f32 + 6. * per_column.saturating_sub(1) as f32)
                );
                count
            ]);
            let handle: gpui_component::VirtualListScrollHandle =
                self.pin_ui.horizontal.clone().into();
            let list = gpui_component::h_virtual_list(
                cx.entity(),
                SharedString::from(format!("pins-horizontal-{room}-{compact}-{per_column}")),
                sizes,
                move |this, range, _, cx| {
                    range
                        .map(|column| {
                            div().w(px(width)).flex().flex_col().gap(px(6.)).children(
                                rows.iter()
                                    .skip(column * per_column)
                                    .take(per_column)
                                    .map(|row| {
                                        this.render_pin_row(
                                            row, true, compact, row_height, media, cx,
                                        )
                                    }),
                            )
                        })
                        .collect::<Vec<_>>()
                },
            )
            .track_scroll(&handle)
            .w_full()
            .h_full();
            let scroll = self.pin_ui.horizontal.clone();
            body = body.child(
                div()
                    .relative()
                    .id("pins-horizontal-scroll")
                    .flex_1()
                    .min_h_0()
                    .on_scroll(move |event, window, _| {
                        let delta = event.delta.pixel_delta(px(20.));
                        if delta.x.abs() < px(0.1) {
                            let offset = scroll.offset();
                            scroll.set_offset(point((offset.x + delta.y).min(px(0.)), offset.y));
                            window.refresh();
                        }
                    })
                    .child(list)
                    .child(self.scrollbar_over(
                        "pins-horizontal",
                        ScrollbarAxis::Horizontal,
                        &self.pin_ui.horizontal,
                    )),
            );
        } else {
            let entity = cx.entity();
            let list = uniform_list(
                SharedString::from(format!("pins-vertical-{room}")),
                rows.len(),
                move |range, _, cx| {
                    entity.update(cx, |this, cx| {
                        range
                            .map(|index| {
                                this.render_pin_row(
                                    &rows[index],
                                    false,
                                    false,
                                    row_height,
                                    media,
                                    cx,
                                )
                            })
                            .collect::<Vec<_>>()
                    })
                },
            )
            .track_scroll(&self.pin_ui.vertical)
            .flex_1()
            .min_h_0()
            .w_full();
            body = body.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(list)
                    .child(self.scrollbar_over(
                        "pins-vertical",
                        ScrollbarAxis::Vertical,
                        &self.pin_ui.vertical,
                    )),
            );
        }
        body.into_any_element()
    }

    fn render_pin_row(
        &mut self,
        row: &PinRow,
        horizontal: bool,
        compact: bool,
        height: f32,
        media: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pin = &row.summary;
        let text = row.text();
        let p = self.palette;
        let action = UiAction::Jump(pin.event_id.clone());
        let mut card = div()
            .id(SharedString::from(format!("pinned-{}", pin.event_id)))
            .relative()
            .w_full()
            .h(px(height))
            .flex_shrink_0()
            .px(px(if compact { 6. } else { 8. }))
            .py(px(if compact { 4. } else { 8. }))
            .rounded(px(8.))
            .flex()
            .gap(px(if compact { 6. } else { 8. }))
            .items_start()
            .when(horizontal, |d| d.bg(p.high).items_center())
            .hover(|s| s.bg(p.card))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)));
        if matches!(pin.media, Some("image" | "video")) {
            let source = pin
                .media_url
                .as_deref()
                .filter(|_| pin.media != Some("video") || pin.media_url != pin.source_url);
            let mut thumbnail = div()
                .relative()
                .size(px(media))
                .flex_shrink_0()
                .rounded(px(6.))
                .bg(p.surface)
                .overflow_hidden();
            if let Some(source) = source {
                thumbnail = thumbnail.child(self.watch_image(source, 128));
                if let Some(image) = self.images.get(source).cloned() {
                    thumbnail = thumbnail.child(
                        img(image)
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .rounded(px(6.)),
                    );
                }
            }
            if pin.media == Some("video") {
                thumbnail = thumbnail.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(p.text)
                        .child(Icon::new(IconName::Play).size(px(16.))),
                );
            }
            if self.preview_mode {
                thumbnail =
                    thumbnail.child(self.record_bounds(&format!("pin-media-{}", pin.event_id)));
            }
            card = card.child(thumbnail);
        }
        let mut identity = div()
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(if compact { 4. } else { 8. }))
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.accent)
                            .child(pin.sender.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(if compact { 9. } else { 10. }))
                            .text_color(p.outline)
                            .child(short_date(pin.ts)),
                    ),
            )
            .child(
                div()
                    .mt(px(2.))
                    .text_size(px(if compact { 11. } else { 12. }))
                    .line_height(relative(if compact { 1.3 } else { 1.5 }))
                    .text_color(p.muted)
                    .line_clamp(2)
                    .child(if text.is_empty() {
                        t("chat.attachedFile").into()
                    } else {
                        text.to_owned()
                    }),
            );
        if self.preview_mode {
            identity = identity.child(self.record_bounds(&format!("pin-text-{}", pin.event_id)));
        }
        let mut items = vec![(
            t("gpui.ui.view_message").into(),
            UiAction::Jump(pin.event_id.clone()),
        )];
        if let Some(url) = pin.source_url.clone() {
            items.push((
                t("gpui.ui.open_media").into(),
                UiAction::Preview(url, t("gpui.ui.pinned_media").into()),
            ));
        }
        if self.can_manage() {
            items.push((
                t("chat.unpinMessage").into(),
                UiAction::Pin(pin.event_id.clone()),
            ));
        }
        card = card.child(identity).child(
            div()
                .id(SharedString::from(format!(
                    "pin-menu-guard-{}",
                    pin.event_id
                )))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(self.action_menu(&format!("pin-menu-{}", pin.event_id), items, cx))
                .relative()
                .when(self.preview_mode, |d| {
                    d.child(self.record_bounds(&format!("pin-menu-{}", pin.event_id)))
                }),
        );
        if self.preview_mode {
            card = card.child(self.record_bounds(&format!("pinned-{}", pin.event_id)));
        }
        card.into_any_element()
    }

    pub(super) fn is_highlighted_message(&self, event: &str) -> bool {
        self.pin_ui
            .highlight
            .as_ref()
            .is_some_and(|(id, since)| id == event && since.elapsed() < Duration::from_secs(2))
    }

    pub(super) fn highlight_message(&mut self, event: String, cx: &mut Context<Self>) {
        let started = Instant::now();
        self.pin_ui.highlight = Some((event, started));
        cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = view.update(cx, |this, cx| {
                if this
                    .pin_ui
                    .highlight
                    .as_ref()
                    .is_some_and(|(_, s)| *s == started)
                {
                    this.pin_ui.highlight = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn cancel_message_preview(&mut self) {
        if let Some(overlay) = self
            .overlay
            .as_mut()
            .filter(|o| matches!(o.kind, OverlayKind::MessagePreview(_)))
        {
            if let Some(request) = overlay.request.take() {
                self.backend.dispatch(Action::CancelMessage(request));
            }
        }
    }

    pub(super) fn close_message_preview_if_open(&mut self, window: &mut Window) {
        if self
            .previous_overlay
            .as_ref()
            .is_some_and(|o| matches!(o.kind, OverlayKind::MessagePreview(_)))
        {
            self.previous_overlay = None;
            if self.inline.as_ref().is_some_and(|p| p.detached) {
                self.stop_inline(window);
            }
        }
        if self
            .overlay
            .as_ref()
            .is_some_and(|o| matches!(o.kind, OverlayKind::MessagePreview(_)))
        {
            self.cancel_message_preview();
            if self.inline.as_ref().is_some_and(|p| p.detached) {
                self.stop_inline(window);
            }
            self.overlay = None;
        }
    }

    pub(super) fn preview_message(&self, event: &str) -> Option<&Message> {
        self.overlay
            .as_ref()
            .filter(|o| o.room == self.preferences.active_room.as_deref().unwrap_or_default())
            .and_then(|o| match &o.kind {
                OverlayKind::MessagePreview(Some(message)) if message.event_id == event => {
                    Some(message.as_ref())
                }
                _ => None,
            })
    }

    pub(super) fn remember_preview_target(&mut self, event: &str) {
        self.pin_ui.composer_target = self.preview_message(event).map(|m| {
            (
                self.preferences.active_room.clone().unwrap_or_default(),
                event.to_owned(),
                format!("{} : {}", m.user, plain_preview(&m.text)),
            )
        });
    }

    pub(super) fn open_message_preview(&mut self, event: String, window: &mut Window, cx: &mut App) {
        let Some(room) = self.preferences.active_room.clone() else {
            return;
        };
        self.close_message_preview_if_open(window);
        self.close_image_gallery(window);
        self.stop_player(window);
        // Le handle de défilement du contenu d'aperçu est partagé d'un
        // aperçu à l'autre : sans remise à zéro, rouvrir un message court
        // après en avoir fait défiler un long l'affiche déjà défilé, voire
        // hors de la fenêtre (le corps paraît vide).
        self.scroll_handle("message-preview-content")
            .set_offset(point(px(0.), px(0.)));
        let request = self.next_request();
        self.overlay = Some(Overlay {
            kind: OverlayKind::MessagePreview(None),
            title: t("chat.previewTitle").into(),
            room: room.clone(),
            target: event.clone(),
            fields: vec![],
            flags: BTreeMap::new(),
            data: Value::Null,
            request: Some(request),
            error: None,
            success: None,
        });
        self.focus.focus(window, cx);
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = std::fs::write(
                self.backend.directory.join("preview-message-request.json"),
                json!({"request":request,"room":room,"event":event}).to_string(),
            );
            return;
        }
        self.backend.dispatch(Action::ReadMessage {
            request,
            room,
            event,
        });
    }

    pub(super) fn message_read(
        &mut self,
        request: u64,
        room: String,
        event: String,
        result: Result<Option<Message>, String>,
    ) {
        let Some(overlay) = self.overlay.as_mut().filter(|o| {
            matches!(o.kind, OverlayKind::MessagePreview(_))
                && o.request == Some(request)
                && o.room == room
                && o.target == event
                && self.preferences.active_room.as_deref() == Some(room.as_str())
        }) else {
            return;
        };
        overlay.request = None;
        match result {
            Ok(Some(message)) if message.event_id == event => {
                overlay.title = t_args("chat.previewFrom", &[("date", short_date(message.ts))]);
                overlay.kind = OverlayKind::MessagePreview(Some(Box::new(message)));
            }
            Ok(_) => overlay.error = Some(t("chat.previewMissing").into()),
            Err(message) => overlay.error = Some(message),
        }
    }

    pub(super) fn render_message_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(overlay) = self.overlay.as_ref() else {
            return div().into_any_element();
        };
        let message = match &overlay.kind {
            OverlayKind::MessagePreview(message) => message.clone(),
            _ => return div().into_any_element(),
        };
        let (title, error, busy, event) = (
            overlay.title.clone(),
            overlay.error.clone(),
            overlay.request.is_some(),
            overlay.target.clone(),
        );
        let width = 720_f32
            .min(f32::from(window.viewport_size().width) - 32.)
            .max(1.);
        let mut content = div()
            .id("message-preview-content")
            .relative()
            .min_w_0()
            .flex_shrink_0()
            .max_h(px(
                (f32::from(window.viewport_size().height) * 0.85 - 92.).max(50.)
            ))
            .overflow_y_scroll();
        if let Some(message) = message {
            content = content.child(self.render_chat_message(
                *message,
                None,
                true,
                Some(width - 40.),
                None,
                window,
                cx,
            ));
        } else {
            content = content.child(
                div()
                    .py_3()
                    .text_size(px(13.))
                    .text_color(if error.is_some() {
                        self.palette.error
                    } else {
                        self.palette.outline
                    })
                    .child(error.clone().unwrap_or_else(|| t("chat.loading").into())),
            );
            if !busy {
                content = content.child(
                    self.button(
                        "message-preview-retry",
                        t("chat.videoRetry"),
                        UiAction::Jump(event),
                        cx,
                    )
                    .when(self.preview_mode, |b| {
                        b.relative()
                            .children([self.record_bounds("message-preview-retry")])
                    }),
                );
            }
        }
        self.modal_backdrop(
            "message-preview-backdrop",
            rgba(0x00000088),
            Some(|this, window, cx| this.act(UiAction::PreviewMessageClose, window, cx)),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .id("message-preview-dialog")
                .relative()
                .w(px(width))
                .max_h(relative(0.85))
                .rounded(px(20.))
                .px(px(20.))
                .pt(px(16.))
                .pb(px(20.))
                .bg(self.palette.surface)
                .shadow_lg()
                .flex()
                .flex_col()
                .gap(px(12.))
                // Fermeture du voile sur `on_mouse_down` : un clic dans la
                // fenêtre ne doit pas la refermer.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .min_w_0()
                                .text_ellipsis()
                                .text_size(px(13.))
                                .text_color(self.palette.muted)
                                .child(title),
                        )
                        .child(
                            self.icon_control(
                                "message-preview-close",
                                IconName::X,
                                UiAction::PreviewMessageClose,
                                cx,
                            )
                            .size(px(32.))
                            .rounded_full()
                            .bg(self.palette.high)
                            .relative()
                            .when(self.preview_mode, |d| {
                                d.child(self.record_bounds("message-preview-close"))
                            }),
                        ),
                )
                .child(self.with_scrollbar(
                    "message-preview-content",
                    ScrollbarAxis::Vertical,
                    content,
                ))
                .when(self.preview_mode, |d| {
                    d.child(self.record_bounds("message-preview-dialog"))
                }),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::plain_preview;
    #[test]
    fn markdown_pins_keep_readable_words_code_and_image_alternatives() {
        assert_eq!(
            plain_preview(
                "## Installer\n\n- **Télécharger** [Sion](https://test)\n- `cargo run`\n\n```rust\nfn main() {}\n```\n![capture](photo.png)"
            ),
            "Installer Télécharger Sion cargo run fn main() {} capture"
        );
        assert_eq!(
            plain_preview("**Bon**jour <b>les</b> amis ~~anciens~~"),
            "Bonjour les amis anciens"
        );
    }
    #[test]
    fn pin_previews_bound_large_unicode_and_do_not_concatenate_blocks() {
        assert_eq!(
            plain_preview("# Un\n\nDeux\n\n| A | B |\n|---|---|\n| 1 | 2 |"),
            "Un Deux A B 1 2"
        );
        let text = plain_preview(&"🚀 é **mot** ".repeat(100_000));
        assert!(text.chars().count() <= 513 && text.ends_with('…'));
    }
}
