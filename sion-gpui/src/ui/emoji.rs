use super::*;

#[derive(serde::Deserialize)]
struct Emoji {
    emoji: String,
    keywords: String,
    group: i64,
}
static EMOJIS: std::sync::LazyLock<Vec<Emoji>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/emoji.json")).expect("catalogue emoji intégré")
});

#[derive(Clone, PartialEq)]
pub(super) enum EmojiTarget {
    Composer,
    Reaction {
        room: String,
        event: String,
    },
    BoardField,
    /// Champ du formulaire de sondage : 0 = question, 1+ = réponse.
    PollField(usize),
}

pub(super) struct EmojiPicker {
    pub target: EmojiTarget,
    anchor: Bounds<Pixels>,
    pub group: i64,
    pub gif: bool,
    pub matches: Vec<usize>,
    filter: Option<(String, i64)>,
    scroll: UniformListScrollHandle,
    pub gifs: Vec<crate::gifs::Gif>,
    pub gif_loading: bool,
    pub gif_error: Option<String>,
    pub request: u64,
    task: Option<tokio::task::JoinHandle<()>>,
}
impl EmojiPicker {
    pub(super) fn task_finished(&mut self) {
        self.task = None;
    }
}
impl Drop for EmojiPicker {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// Same three popovers as Tauri: composer 352×400, reactions 320×360,
/// fields 320×300. Keep both edges reachable after a resize.
fn placement(
    anchor: Bounds<Pixels>,
    viewport: Size<Pixels>,
    target: &EmojiTarget,
) -> Bounds<Pixels> {
    let (width, height) = match target {
        EmojiTarget::Composer => (352_f32, 400_f32),
        EmojiTarget::Reaction { .. } => (320., 360.),
        EmojiTarget::BoardField => (320., 300.),
        EmojiTarget::PollField(_) => (320., 300.),
    };
    let vw = f32::from(viewport.width);
    let vh = f32::from(viewport.height);
    let width = width.min((vw - 16.).max(1.));
    let height = height.min((vh - 16.).max(1.));
    let left = if !matches!(target, EmojiTarget::Composer) {
        f32::from(anchor.left())
    } else {
        f32::from(anchor.right()) - width
    }
    .clamp(8., (vw - width - 8.).max(8.));
    let above = f32::from(anchor.top()) - height - 4.;
    let below = f32::from(anchor.bottom()) + 4.;
    let top = if matches!(target, EmojiTarget::BoardField) && below + height <= vh - 8. {
        below
    } else if above >= 8. {
        above
    } else if below + height <= vh - 8. {
        below
    } else {
        above.max(8.)
    };
    Bounds::new(
        point(px(left), px(top.clamp(8., (vh - height - 8.).max(8.)))),
        size(px(width), px(height)),
    )
}

fn matching_emojis(search: &str, group: i64) -> Vec<usize> {
    let query = search.trim().trim_matches(':').to_lowercase();
    if query.chars().count() < 2 && !EMOJIS.iter().any(|e| e.emoji == query) {
        return EMOJIS
            .iter()
            .enumerate()
            .filter(|(_, e)| e.group == group)
            .map(|(i, _)| i)
            .collect();
    }
    let (mut first, mut rest) = (Vec::new(), Vec::new());
    for (i, emoji) in EMOJIS.iter().enumerate() {
        if emoji.emoji == query
            || emoji
                .keywords
                .split_whitespace()
                .any(|word| word.starts_with(&query))
        {
            first.push(i);
        } else if emoji.keywords.contains(&query) {
            rest.push(i);
        }
    }
    first.extend(rest);
    first
}

impl SionApp {
    pub(super) fn color_emoji(
        &mut self,
        value: &str,
        dimension: f32,
        window: &mut Window,
    ) -> AnyElement {
        self.emoji_budget.touch(value);
        if !self.emoji_images.contains_key(value) {
            self.emoji_decode_count += 1;
            let image = crate::emoji_image::render(value);
            let bytes = image
                .as_ref()
                .map(|image| {
                    let size = image.size(0);
                    u32::from(size.width) as usize * u32::from(size.height) as usize * 4
                })
                .unwrap_or(0);
            for key in self.emoji_budget.insert(value.to_owned(), bytes) {
                if let Some(Some(old)) = self.emoji_images.remove(&key) {
                    let _ = window.drop_image(old);
                }
            }
            self.emoji_images.insert(value.to_owned(), image);
            #[cfg(debug_assertions)]
            if self.preview_mode {
                let _=std::fs::write(self.backend.directory.join("preview-emoji-cache.json"),json!({"decodes":self.emoji_decode_count,"entries":self.emoji_images.len(),"bytes":self.emoji_budget.bytes()}).to_string());
            }
        }
        if let Some(Some(image)) = self.emoji_images.get(value) {
            img(image.clone())
                .size(px(dimension))
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        } else {
            div()
                .font_family("Noto Color Emoji")
                .text_size(px(dimension))
                .line_height(px(dimension))
                .child(value.to_owned())
                .into_any_element()
        }
    }

    pub(super) fn reaction_emoji(&mut self, value: &str, window: &mut Window) -> AnyElement {
        div()
            .w(px(18.))
            .h(px(20.))
            .flex()
            .items_center()
            .justify_center()
            .child(self.color_emoji(value, 18., window))
            .into_any_element()
    }

    pub(super) fn open_emoji_picker(
        &mut self,
        target: EmojiTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .emoji_picker
            .as_ref()
            .is_some_and(|p| p.target == target)
        {
            self.close_emoji_picker(window, cx);
            return;
        }
        let anchor_key = match &target {
            EmojiTarget::Composer => "emoji-picker".to_owned(),
            EmojiTarget::BoardField => {
                if self.overlay.as_ref().is_some_and(|o| {
                    matches!(
                        o.kind,
                        OverlayKind::Form(FormKind::ImportMeme | FormKind::ImportSound)
                    )
                }) {
                    "board-import-emoji".to_owned()
                } else {
                    "board-edit-emoji".to_owned()
                }
            }
            EmojiTarget::Reaction { event, .. } => format!("emoji-reaction-{event}"),
            EmojiTarget::PollField(index) => format!("poll-emoji-{index}"),
        };
        let anchor = self
            .module_bounds
            .borrow()
            .get(&anchor_key)
            .copied()
            .unwrap_or_else(|| Bounds::new(window.mouse_position(), size(px(1.), px(1.))));
        self.emoji_picker = Some(EmojiPicker {
            target,
            anchor,
            group: 0,
            gif: false,
            matches: Vec::new(),
            filter: None,
            scroll: UniformListScrollHandle::new(),
            gifs: Vec::new(),
            gif_loading: false,
            gif_error: None,
            request: 0,
            task: None,
        });
        self.emoji_search.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
    }

    pub(super) fn close_emoji_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(picker) = self.emoji_picker.take() {
            match &picker.target {
                EmojiTarget::BoardField => self.focus.focus(window, cx),
                EmojiTarget::Composer => self
                    .composer
                    .update(cx, |input, cx| input.focus(window, cx)),
                _ => self.focus.focus(window, cx),
            }
        }
    }

    pub(super) fn emoji_tab(&mut self, gif: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.emoji_picker else {
            return;
        };
        if gif && picker.target != EmojiTarget::Composer {
            return;
        }
        picker.gif = gif;
        if let Some(task) = picker.task.take() {
            task.abort();
        }
        picker.gif_loading = false;
        let input = if gif {
            &self.gif_search
        } else {
            &self.emoji_search
        };
        input.update(cx, |input, cx| input.focus(window, cx));
        if gif {
            self.request_gifs(cx);
        }
    }

    pub(super) fn request_gifs(&mut self, cx: &mut Context<Self>) {
        let request = self.next_request();
        let Some(picker) = &mut self.emoji_picker else {
            return;
        };
        if let Some(task) = picker.task.take() {
            task.abort();
        }
        picker.request = request;
        picker.gif_loading = false;
        picker.gif_error = None;
        if !picker.gif || !self.preferences.enable_gifs {
            return;
        }
        if self.preview_mode {
            let image = crate::media::decode_image(
                include_bytes!("../../../src-tauri/icons/128x128.png").to_vec(),
                128,
            )
            .ok();
            picker.gifs = (0..6)
                .map(|i| crate::gifs::Gif {
                    id: i.to_string(),
                    url: format!("https://fixture.sion.test/gif-{i}.gif"),
                    preview: format!("https://fixture.sion.test/preview-{i}.gif"),
                })
                .collect();
            for gif in &picker.gifs {
                if let Some(image) = &image {
                    self.images.insert(gif.preview.clone(), image.clone());
                }
            }
            return;
        }
        if !crate::gifs::available() {
            return;
        }
        picker.gif_loading = true;
        picker.gifs.clear();
        let query = self.gif_search.read(cx).value().to_string();
        let backend = self.backend.clone();
        picker.task = Some(self.backend.runtime.spawn(async move {
            if !query.trim().is_empty() {
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
            let result = crate::gifs::search(&query).await;
            let _ = backend.events.send(Event::Gifs { request, result }).await;
        }));
    }

    pub(super) fn pick_emoji(
        &mut self,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.emoji_picker.take() else {
            return;
        };
        self.preferences.remember_emoji(&value);
        self.persist();
        match &picker.target {
            EmojiTarget::Composer => {
                self.composer.update(cx, |input, cx| {
                    input.insert(value, window, cx);
                    input.focus(window, cx);
                });
            }
            EmojiTarget::BoardField => {
                if let Some(field) = self
                    .overlay
                    .as_ref()
                    .and_then(|o| o.fields.iter().find(|f| f.key == "emoji"))
                {
                    field.input.update(cx, |input, cx| {
                        input.set_value(value, window, cx);
                    });
                }
                self.focus.focus(window, cx);
            }
            EmojiTarget::Reaction { room, event } => {
                if self.preferences.active_room.as_ref() == Some(room) {
                    self.act(UiAction::React(event.clone(), value), window, cx);
                }
                self.focus.focus(window, cx);
            }
            EmojiTarget::PollField(index) => {
                let key = if *index == 0 {
                    "question"
                } else {
                    poll::POLL_ANSWER_KEYS[index - 1]
                };
                if let Some(field) = self
                    .overlay
                    .as_ref()
                    .and_then(|o| o.fields.iter().find(|f| f.key == key))
                {
                    field.input.update(cx, |input, cx| {
                        input.insert(value, window, cx);
                        input.focus(window, cx);
                    });
                }
            }
        }
    }

    fn emoji_cell(
        &mut self,
        id: String,
        value: &str,
        cell: f32,
        glyph: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let image = self.color_emoji(value, glyph, window);
        let picked = value.to_owned();
        #[cfg(debug_assertions)]
        let clicked_id = id.clone();
        div()
            .id(SharedString::from(id.clone()))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                    #[cfg(debug_assertions)]
                    if this.preview_mode {
                        let _=std::fs::write(this.backend.directory.join("preview-emoji-click.json"),json!({"id":clicked_id,"event":[f32::from(_event.position.x),f32::from(_event.position.y)],"mouse":[f32::from(window.mouse_position().x),f32::from(window.mouse_position().y)]}).to_string());
                    }
                    cx.stop_propagation();
                    this.act(UiAction::PickEmoji(picked.clone()), window, cx)
                }),
            )
            .relative()
            .size(px(cell))
            .rounded(px(8.))
            .hover(|d| d.bg(self.palette.secondary_container))
            .child(image)
            .child(self.record_bounds(&id))
            .into_any_element()
    }

    pub(super) fn render_emoji_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(picker) = &self.emoji_picker else {
            return div().into_any_element();
        };
        let target = picker.target.clone();
        let anchor = picker.anchor;
        let rect = placement(anchor, window.viewport_size(), &target);
        let gif = picker.gif;
        let p = self.palette;
        let mut body = div().flex().flex_col().size_full().min_h_0();
        if target == EmojiTarget::Composer {
            let mut tabs = div()
                .flex()
                .h(px(42.))
                .flex_shrink_0()
                .border_b_1()
                .border_color(p.border);
            for (id, label, selected, action) in [
                (
                    "emoji-tab",
                    "chat.emojiTab",
                    !gif,
                    UiAction::EmojiTab(false),
                ),
                ("gif-tab", "chat.gifTab", gif, UiAction::EmojiTab(true)),
            ] {
                tabs = tabs.child(
                    self.control(id, action, cx)
                        .relative()
                        .flex_1()
                        .h_full()
                        .rounded_none()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if selected { p.accent } else { p.muted })
                        .when(selected, |d| d.border_b_2().border_color(p.accent))
                        .child(t(label))
                        .child(self.record_bounds(id)),
                );
            }
            body = body.child(tabs);
        }
        body = if gif {
            body.child(self.render_gifs(window, cx))
        } else {
            body.child(self.render_emoji_grid(f32::from(rect.size.width), &target, window, cx))
        };
        div()
            .id("emoji-popover")
            .absolute()
            .left(rect.origin.x)
            .top(rect.origin.y)
            .w(rect.size.width)
            .h(rect.size.height)
            .rounded(px(16.))
            .bg(p.card)
            .when(target == EmojiTarget::BoardField, |d| {
                d.border_1().border_color(p.outline_variant)
            })
            .shadow_lg()
            .overflow_hidden()
            .occlude()
            .capture_any_mouse_down(|event, _, cx| {
                if event.button == MouseButton::Right {
                    cx.stop_propagation();
                }
            })
            .on_mouse_down_out(
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if !anchor.contains(&event.position) {
                        this.close_emoji_picker(window, cx);
                        cx.notify();
                    }
                }),
            )
            .child(self.record_bounds("emoji-popover"))
            .child(body)
            .into_any_element()
    }

    fn render_emoji_grid(
        &mut self,
        width: f32,
        target: &EmojiTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let search = self.emoji_search.read(cx).value().to_string();
        let searching =
            search.trim().chars().count() >= 2 || EMOJIS.iter().any(|e| e.emoji == search.trim());
        let picker = self.emoji_picker.as_mut().unwrap();
        let filter = (search, picker.group);
        if picker.filter.as_ref() != Some(&filter) {
            picker.matches = matching_emojis(&filter.0, filter.1);
            picker.filter = Some(filter);
            picker.scroll = UniformListScrollHandle::new();
        }
        let (group, matches, scroll) =
            (picker.group, picker.matches.clone(), picker.scroll.clone());
        let p = self.palette;
        let cell = match target {
            EmojiTarget::Composer => 36.,
            EmojiTarget::BoardField => 32.,
            _ => 34.,
        };
        let columns = (((width - 16.) / (cell + 2.)).floor() as usize).max(1);
        let mut body = div().flex().flex_col().flex_1().min_h_0().child(
            div()
                .px(px(10.))
                .pt(px(10.))
                .pb(px(6.))
                .flex_shrink_0()
                .child(
                    div()
                        .relative()
                        .px(px(10.))
                        .py(px(5.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.high)
                        .child(
                            Input::new(&self.emoji_search)
                                .appearance(false)
                                .bordered(false)
                                .text_size(px(13.)),
                        )
                        .child(self.record_bounds("emoji-search")),
                ),
        );
        if !searching && !self.preferences.recent_emojis.is_empty() {
            let mut recents = div()
                .flex()
                .gap(px(2.))
                .px(px(8.))
                .pt(px(4.))
                .pb(px(6.))
                .border_b_1()
                .border_color(p.border)
                .flex_shrink_0();
            for (i, value) in self
                .preferences
                .recent_emojis
                .clone()
                .iter()
                .take(8)
                .enumerate()
            {
                recents = recents.child(self.emoji_cell(
                    format!("recent-emoji-{i}"),
                    value,
                    (cell - 4.).max(28.),
                    18.,
                    window,
                    cx,
                ));
            }
            body = body.child(recents);
        }
        if !searching {
            let mut groups = div()
                .flex()
                .px(px(6.))
                .h(px(34.))
                .border_b_1()
                .border_color(p.border)
                .flex_shrink_0();
            for (id, glyph, label) in [
                (0, "😀", "gpui.emojiGroups.smileys"),
                (1, "👋", "gpui.emojiGroups.people"),
                (3, "🐱", "gpui.emojiGroups.animals"),
                (4, "🍔", "gpui.emojiGroups.food"),
                (5, "✈️", "gpui.emojiGroups.travel"),
                (6, "⚽", "gpui.emojiGroups.activities"),
                (7, "💡", "gpui.emojiGroups.objects"),
                (8, "❤️", "gpui.emojiGroups.symbols"),
                (9, "🏳️", "gpui.emojiGroups.flags"),
            ] {
                let image = self.color_emoji(glyph, 14., window);
                let key = format!("emoji-group-{id}");
                groups = groups.child(
                    self.control(
                        SharedString::from(key.clone()),
                        UiAction::EmojiGroup(id),
                        cx,
                    )
                    .relative()
                    .flex_1()
                    .h_full()
                    .rounded_none()
                    .when(group == id, |d| d.border_b_2().border_color(p.accent))
                    .when(group != id, |d| d.opacity(0.5))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(t(label)).build(window, cx)
                    })
                    .child(image)
                    .child(self.record_bounds(&key)),
                );
            }
            body = body.child(groups);
        }
        if matches.is_empty() {
            return body
                .child(
                    div()
                        .flex_1()
                        .p(px(20.))
                        .child(self.caption(t("gpui.ui.no_results"))),
                )
                .into_any_element();
        }
        let entity = cx.entity();
        let rows = matches.len().div_ceil(columns);
        body.child(
            uniform_list("emoji-grid", rows, move |range, window, cx| {
                entity.update(cx, |this, cx| {
                    range
                        .map(|row| {
                            let mut line = div().h(px(cell + 2.)).flex().gap(px(2.));
                            for index in matches.iter().skip(row * columns).take(columns) {
                                let e = &EMOJIS[*index];
                                line = line.child(this.emoji_cell(
                                    format!("emoji-item-{index}"),
                                    &e.emoji,
                                    cell,
                                    20.,
                                    window,
                                    cx,
                                ));
                            }
                            line
                        })
                        .collect::<Vec<_>>()
                })
            })
            .track_scroll(&scroll)
            .flex_1()
            .min_h_0()
            .px(px(8.))
            .pt(px(4.))
            .pb(px(8.)),
        )
        .child(self.scrollbar_over("emoji-grid", ScrollbarAxis::Vertical, &scroll))
        .into_any_element()
    }

    fn render_gifs(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let picker = self.emoji_picker.as_ref().unwrap();
        let mut body = div().flex_1().min_h_0().flex().flex_col();
        if !self.preferences.enable_gifs {
            return body
                .justify_center()
                .items_center()
                .gap(px(12.))
                .p(px(24.))
                .child(self.caption(t("chat.gifDisabled")))
                .child(
                    self.button("gif-enable", t("chat.gifEnable"), UiAction::EnableGifs, cx)
                        .primary()
                        .child(self.record_bounds("gif-enable")),
                )
                .into_any_element();
        }
        body = body.child(
            div()
                .relative()
                .px(px(10.))
                .pt(px(10.))
                .pb(px(6.))
                .flex_shrink_0()
                .child(Input::new(&self.gif_search).text_size(px(13.)))
                .child(self.record_bounds("gif-search")),
        );
        if !crate::gifs::available() && !self.preview_mode {
            body = body.child(
                div()
                    .flex_1()
                    .p(px(20.))
                    .child(self.caption(t("gpui.gifNotConfigured"))),
            );
        } else if picker.gif_loading {
            body = body.child(
                div()
                    .flex_1()
                    .p(px(20.))
                    .child(self.caption(t("chat.loading"))),
            );
        } else if let Some(error) = &picker.gif_error {
            body = body.child(
                div()
                    .flex_1()
                    .p(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(self.caption(error.clone()))
                    .child(self.button("gif-retry", t("chat.videoRetry"), UiAction::RetryGifs, cx)),
            );
        } else if picker.gifs.is_empty() {
            body = body.child(
                div()
                    .flex_1()
                    .p(px(20.))
                    .child(self.caption(t("gpui.ui.no_results"))),
            );
        } else {
            let gifs = picker.gifs.clone();
            let rows = gifs.len().div_ceil(2);
            let entity = cx.entity();
            body = body.child(
                uniform_list("gif-grid", rows, move |range, _, cx| {
                    entity.update(cx, |this, cx| {
                        range
                            .map(|row| {
                                let mut line = div().flex().h(px(104.)).gap(px(4.));
                                for (i, gif) in gifs.iter().enumerate().skip(row * 2).take(2) {
                                    let mut cell = this
                                        .control(
                                            SharedString::from(format!("gif-result-{i}")),
                                            UiAction::PickGif(gif.id.clone()),
                                            cx,
                                        )
                                        .relative()
                                        .flex_1()
                                        .min_w_0()
                                        .h(px(100.))
                                        .rounded(px(8.))
                                        .overflow_hidden()
                                        .bg(p.high)
                                        .child(this.watch_image(&gif.preview, 256))
                                        .child(this.record_bounds(&format!("gif-result-{i}")));
                                    if let Some(image) = this.images.get(&gif.preview) {
                                        cell = cell.child(
                                            img(image.clone())
                                                .size_full()
                                                .object_fit(ObjectFit::Cover),
                                        );
                                    }
                                    line = line.child(cell);
                                }
                                line
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .flex_1()
                .min_h_0()
                .px(px(8.))
                .pt(px(4.)),
            );
        }
        body.child(
            div()
                .px(px(10.))
                .pt(px(4.))
                .pb(px(6.))
                .text_size(px(9.))
                .text_color(p.outline)
                .text_right()
                .child("Powered by KLIPY"),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{EMOJIS, EmojiTarget, matching_emojis, placement};
    use gpui::{Bounds, point, px, size};
    #[test]
    fn popovers_remain_reachable_at_all_edges_and_on_small_windows() {
        for target in [
            EmojiTarget::Composer,
            EmojiTarget::BoardField,
            EmojiTarget::Reaction {
                room: "r".into(),
                event: "e".into(),
            },
        ] {
            for (w, h) in [(1440., 900.), (640., 420.), (270., 260.)] {
                for (x, y) in [
                    (0., 0.),
                    (w - 20., 0.),
                    (0., h - 20.),
                    (w - 20., h - 20.),
                    (w / 2., h / 2.),
                ] {
                    let bounds = placement(
                        Bounds::new(point(px(x), px(y)), size(px(20.), px(20.))),
                        size(px(w), px(h)),
                        &target,
                    );
                    assert!(bounds.left() >= px(8.) && bounds.top() >= px(8.));
                    assert!(bounds.right() <= px(w - 8.) && bounds.bottom() <= px(h - 8.));
                }
            }
        }
    }
    #[test]
    fn search_reaches_every_category_and_accepts_shortcodes_and_unicode() {
        let joy = EMOJIS.iter().position(|e| e.emoji == "😂").unwrap();
        assert!(matching_emojis(":joy:", 9).contains(&joy));
        assert!(matching_emojis("😂", 9).contains(&joy));
        assert!(matching_emojis("no-such-emoji-query", 0).is_empty());
        assert!(matching_emojis("", 9).iter().all(|i| EMOJIS[*i].group == 9));
        assert!(
            matching_emojis("", 1).len() > 300,
            "The full category must remain reachable"
        );
    }
}
