//! Sion controls with the dimensions of the Tauri components. Native GPUI
//! elements keep the same commands without imposing a library button theme.
use super::*;
use gpui_component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};

/// Content of a dropdown menu whose entries each run one action.
pub(super) fn actions_menu(
    items: Vec<(String, UiAction)>,
    view: WeakEntity<SionApp>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu {
    move |menu, _, _| {
        items.iter().cloned().fold(menu, |menu, (label, action)| {
            let view = view.clone();
            menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                let _ = view.update(cx, |this, cx| this.act(action.clone(), window, cx));
            }))
        })
    }
}

/// What is running, and how far it is, above its progress bar.
pub(super) fn progress_label(label: impl IntoElement, percent: Option<u64>) -> Div {
    div()
        .flex()
        .justify_between()
        .text_size(px(12.))
        .child(label)
        .child(percent.map_or_else(|| "…".into(), |percent| format!("{percent}%")))
}

/// Rectangle `[x, y, width, height]` after the pointer moved from `origin` to
/// `position`: moved, or resized by its lower right corner.
pub(super) fn dragged_rect(
    mut rect: [f32; 4],
    origin: Point<Pixels>,
    position: Point<Pixels>,
    resize: bool,
) -> [f32; 4] {
    let first = if resize { 2 } else { 0 };
    rect[first] += f32::from(position.x - origin.x);
    rect[first + 1] += f32::from(position.y - origin.y);
    rect
}

/// Tooltip of the badge counting the requests to join.
pub(super) fn knock_tooltip(count: u32) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |window, cx| {
        let text = t_args("gpui.access.requestsBadge", &[("count", count.to_string())]);
        gpui_component::tooltip::Tooltip::new(text).build(window, cx)
    }
}

/// Entries that fill the category field of a sound or a meme.
pub(super) fn category_choices(categories: impl IntoIterator<Item = String>) -> Vec<(String, UiAction)> {
    categories
        .into_iter()
        .map(|category| (category.clone(), UiAction::BoardCategoryValue(category)))
        .collect()
}

impl SionApp {
    /// Pure decision of a media request: never for a picture already loaded or
    /// in flight, and never before the failure cooldown has elapsed, otherwise
    /// a broken picture would send a request at each frame.
    pub(super) fn should_request_image(loaded: bool, in_flight: bool, failure_ready: bool) -> bool {
        !loaded && !in_flight && failure_ready
    }
    /// Gives back, every minute, the pictures that have been off screen for a
    /// long time (`IMAGE_IDLE`), with their place in the graphics memory.
    pub(super) fn watch_idle_images(window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(60)).await;
                let released = view.update_in(cx, |this, window, _| {
                    let now = Instant::now();
                    let idle = crate::image_cache::IMAGE_IDLE;
                    for key in this.image_budget.take_idle(now, idle) {
                        if let Some(image) = this.images.remove(&key) {
                            let _ = window.drop_image(image);
                        }
                        this.image_requests.remove(&key);
                    }
                    for key in this.emoji_budget.take_idle(now, idle) {
                        if let Some(Some(image)) = this.emoji_images.remove(&key) {
                            let _ = window.drop_image(image);
                        }
                    }
                });
                if released.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
    /// Loading from paint avoids requesting hundreds of off-screen thumbnails
    /// while constructing a scrolling board. Updating recency does not notify
    /// the view: only a finished image load needs another frame.
    pub(super) fn watch_image(&self, url: &str, max_side: u32) -> AnyElement {
        let url = url.to_owned();
        let view = self.image_owner.clone();
        div().absolute().inset_0().child(canvas(
            |bounds,window,_|bounds.intersects(&window.content_mask().bounds),
            move|_,visible,_,cx|{
                if !visible {return;}
                cx.defer(move|cx|{
                    let _=view.update(cx,|this,_|{
                        this.image_budget.touch(&url);
                        if Self::should_request_image(
                            this.images.contains_key(&url),
                            this.image_requests.contains(&url),
                            this.image_failed.ready(&url),
                        ) && this.image_requests.insert(url.clone()) {
                            this.image_load_count+=1;
                            #[cfg(debug_assertions)]
                            if this.preview_mode {
                                let _=std::fs::write(this.backend.directory.join("preview-images.json"),json!({"requests":this.image_load_count,"bytes":this.image_budget.bytes()}).to_string());
                            }
                            this.backend.request_sized_image(url,max_side);
                        }
                    });
                });
            },
        ).size_full()).into_any_element()
    }
    pub(super) fn control(
        &self,
        id: impl Into<ElementId>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.bare_control(id, action, cx)
            .hover(|style| style.bg(self.palette.high))
    }
    /// `control` without a hover style: GPUI only accepts one per element, the
    /// caller sets its own.
    pub(super) fn bare_control(
        &self,
        id: impl Into<ElementId>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(10.))
            .text_color(self.palette.muted)
            .line_height(relative(1.5))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)))
    }
    /// Hover tint of a filled background: the colour is darkened instead of
    /// being replaced with `p.high` (which would make the `on_accent` label
    /// unreadable).
    pub(super) fn hover_fill(&self, color: Hsla) -> Hsla {
        Hsla {
            l: (color.l - 0.08).max(0.),
            ..color
        }
    }
    /// Base of a filled accent button: accent background, `on_accent` label,
    /// hover = same tint a little darker.
    pub(super) fn filled_control(
        &self,
        id: impl Into<ElementId>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let hover = self.hover_fill(p.accent);
        self.bare_control(id, action, cx)
            .text_color(p.on_accent)
            .bg(p.accent)
            .hover(move |style| style.bg(hover))
    }
    pub(super) fn filled_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // The hover slightly darkens the accent. `control()` would put `p.high`
        // under an `on_accent` label: the button would seem to fade away.
        self.filled_control(id, action, cx)
            .px(px(14.))
            .py(px(8.))
            .min_h(px(36.))
            .rounded(px(10.))
            .text_size(px(13.))
            .child(label.into())
    }
    /// Button of the footer of a dialog, with the measures of the import
    /// windows: 36 px, 10 px corners, semi-bold 13 px label. Secondary
    /// (Cancel), primary (accent) or destructive (error); an inactive button
    /// keeps its place, dimmed, without an action.
    pub(super) fn dialog_button(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        action: UiAction,
        style: DialogButton,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let action = if enabled { action } else { UiAction::Noop };
        let base = match style {
            DialogButton::Secondary => self
                .bare_control(id, action, cx)
                .bg(p.highest)
                .text_color(p.text)
                .hover(move |style| style.bg(p.high)),
            DialogButton::Primary => self.filled_control(id, action, cx),
            DialogButton::Danger => self.danger_control(id, action, cx),
        };
        base.relative()
            .min_h(px(36.))
            .px(px(16.))
            .py(px(8.))
            .rounded(px(10.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .when(!enabled, |d| d.opacity(0.5).cursor(CursorStyle::Arrow))
            .child(label.into())
            .child(self.record_bounds(id))
    }
    /// Base of a destructive button: error background, `on_accent` label, hover
    /// = same tint a little darker. The label stays readable.
    pub(super) fn danger_control(
        &self,
        id: impl Into<ElementId>,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let hover = self.hover_fill(p.error);
        self.bare_control(id, action, cx)
            .text_color(p.on_accent)
            .bg(p.error)
            .hover(move |style| style.bg(hover))
    }
    /// Tinted square behind the logo, or the initial, of a room or a space.
    pub(super) fn logo_frame(&self, side: f32) -> Div {
        div()
            .flex_shrink_0()
            .size(px(side))
            .rounded(px(10.))
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .bg(self.palette.accent_container.alpha(0.15))
            .text_color(self.palette.accent)
    }
    /// Name of a person above their Matrix identifier.
    pub(super) fn name_and_id(&self, name: String, id: String) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(div().text_size(px(12.)).text_ellipsis().child(name))
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(self.palette.muted)
                    .text_ellipsis()
                    .child(id),
            )
    }
    /// Tab of the settings of a space or a room; the caller adds its click.
    pub(super) fn dialog_tab(
        &self,
        id: &str,
        icon: IconName,
        label: impl Into<SharedString>,
        active: bool,
    ) -> Stateful<Div> {
        let p = self.palette;
        div()
            .id(SharedString::from(id.to_owned()))
            .relative()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .py(px(9.))
            .rounded(px(10.))
            .text_size(px(13.))
            .text_color(if active { p.accent } else { p.text })
            .when(active, |d| d.bg(p.high))
            .hover(|d| d.bg(p.high).cursor_pointer())
            .child(self.record_bounds(id))
            .child(
                Icon::new(icon)
                    .size(px(16.))
                    .text_color(if active { p.accent } else { p.outline }),
            )
            .child(div().flex_1().min_w_0().text_ellipsis().child(label.into()))
    }
    /// Labelled text field of such a window.
    pub(super) fn dialog_field<'a>(
        &self,
        id: &str,
        label: &str,
        input: impl Into<TextEntry<'a>>,
        disabled: bool,
    ) -> AnyElement {
        let p = self.palette;
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(div().text_size(px(11.)).text_color(p.muted).child(label.to_owned()))
            .child(input.into().field(p.high, disabled))
            .child(self.record_bounds(id))
            .into_any_element()
    }
    /// Cross in the header of a card.
    pub(super) fn card_close(
        &self,
        id: &'static str,
        action: UiAction,
        tip: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.bare_control(id, action, cx)
            .size(px(28.))
            .rounded(px(7.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(p.muted)
            .hover(|style| style.bg(p.highest))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(tip).build(window, cx)
            })
            .child(Icon::new(IconName::X).size(px(15.)))
            .child(self.record_bounds(id))
    }
    /// Muted, or away with the sound off, next to the name of someone in a call.
    pub(super) fn voice_marks(
        &self,
        row: Stateful<Div>,
        muted: bool,
        deafened: bool,
        id: &str,
        area: &str,
    ) -> Stateful<Div> {
        let p = self.palette;
        if deafened {
            row.child(
                div()
                    .rounded(px(4.))
                    .px(px(4.))
                    .py(px(2.))
                    .bg(p.error.opacity(0.12))
                    .text_color(p.error)
                    .text_size(px(9.))
                    .child("AFK"),
            )
            .child(
                div()
                    .relative()
                    .child(Icon::new(IconName::HeadphoneOff).size(px(12.)).text_color(p.error))
                    .child(self.record_bounds(&format!("{area}-afk-{id}"))),
            )
        } else if muted {
            row.child(
                div()
                    .relative()
                    .child(Icon::new(IconName::MicOff).size(px(12.)).text_color(p.error))
                    .child(self.record_bounds(&format!("{area}-muted-{id}"))),
            )
        } else {
            row
        }
    }
    /// Framed text field of the sound and meme cards.
    pub(super) fn board_field(&self, input: &Entity<InputState>, id: &str, disabled: bool) -> Div {
        let p = self.palette;
        div()
            .relative()
            .min_w_0()
            .px(px(10.))
            .py(px(4.))
            .rounded(px(10.))
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .child(
                Input::new(input)
                    .appearance(false)
                    .bordered(false)
                    .disabled(disabled)
                    .text_size(px(13.)),
            )
            .child(self.record_bounds(id))
    }
    pub(super) fn progress_bar(&self, key: &str, percent: Option<u64>) -> Div {
        let ratio = percent.unwrap_or(0) as f32 / 100.;
        div()
            .relative()
            .h(px(8.))
            .rounded_full()
            .overflow_hidden()
            .bg(self.palette.highest)
            .child(
                div()
                    .h_full()
                    .w(relative(ratio.clamp(0., 1.)))
                    .rounded_full()
                    .bg(self.palette.accent),
            )
            .child(self.record_bounds(key))
    }
    /// Selection field of a panel (Settings, share options).
    ///
    /// `labeled_menu` (desktop.rs) puts its label in a centred `flex_none`: a
    /// text wider than the field overflows on both sides instead of being cut.
    /// Here the label lives in a box of known width, so `text_ellipsis()` really
    /// cuts before the chevron and the field keeps the width of its card. The
    /// drop-down list widens to its content and shows the whole labels.
    /// `labeled_menu` is unchanged for its other callers.
    ///
    /// `bounds_key` / `label_bounds_key` are recorded for the harness, which
    /// checks that the label fits in the field.
    pub(super) fn panel_select(
        &self,
        id: &str,
        label: String,
        choices: Vec<(String, UiAction)>,
        label_width: f32,
        bounds_key: &str,
        label_bounds_key: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let view = cx.entity().downgrade();
        let field = Button::new(SharedString::from(id.to_owned()))
            .ghost()
            .xsmall()
            .w_full()
            .h(px(36.))
            .px(px(10.))
            .rounded(px(12.))
            .border_2()
            .border_color(p.outline_variant)
            .bg(p.high)
            .text_size(px(12.))
            .text_color(p.text)
            .child(
                div()
                    .relative()
                    .w(px(label_width))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(label)
                    .child(self.record_bounds(label_bounds_key)),
            )
            .dropdown_caret(true)
            .dropdown_menu(actions_menu(choices, view));
        div()
            .relative()
            .w_full()
            .h(px(36.))
            .child(field)
            .child(self.record_bounds(bounds_key))
            .into_any_element()
    }
    /// Veil shared by all the modal windows.
    ///
    /// A simple `absolute().inset_0()` blocks nothing: GPUI only delivers the
    /// hover, the clicks and the wheel to the hitboxes, and those of the
    /// content painted below would stay active (the timeline would scroll under
    /// the room settings). The veil therefore owns the whole window (`occlude`)
    /// and absorbs the wheel; a click on the background closes the dialog when
    /// `on_close` is given. The calling panel must stop the propagation of its
    /// own `on_mouse_down` so as not to close, and let its scrolling areas
    /// handle the wheel before this veil (bubble phase: the deepest first).
    pub(super) fn modal_backdrop(
        &self,
        id: impl Into<ElementId>,
        tint: impl Into<gpui::Fill>,
        on_close: Option<fn(&mut Self, &mut Window, &mut Context<Self>)>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut backdrop = div()
            .id(id)
            .absolute()
            .inset_0()
            .bg(tint)
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation());
        if let Some(close) = on_close {
            backdrop = backdrop.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    close(this, window, cx);
                    cx.notify();
                }),
            );
        }
        backdrop
    }
    pub(super) fn icon_control(
        &self,
        id: impl Into<ElementId>,
        icon: IconName,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.control(id, action, cx)
            .p(px(8.))
            .child(Icon::new(icon).size(px(icon.pixels())))
    }
    pub(super) fn panel_tab(
        &self,
        id: &'static str,
        title: &'static str,
        icon: IconName,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.control(id, UiAction::Panel(id), cx)
            .px(px(10.))
            .py(px(7.))
            .gap(px(6.))
            .text_size(px(11.))
            .when(self.preferences.panels.iter().any(|key| key == id), |d| {
                d.bg(self.palette.high).text_color(self.palette.accent)
            })
            .child(Icon::new(icon).size(px(16.)))
            .child(title)
    }
    pub(super) fn avatar_tile(
        &mut self,
        url: Option<&str>,
        name: &str,
        dimension: f32,
        round: bool,
    ) -> AnyElement {
        self.tile(url, name, dimension, round, true)
    }
    /// Same tile without a background: the icon of a room or a space must not
    /// show on a grey square, unlike the avatars with initials.
    pub(super) fn bare_tile(
        &mut self,
        url: Option<&str>,
        name: &str,
        dimension: f32,
        round: bool,
    ) -> AnyElement {
        self.tile(url, name, dimension, round, false)
    }
    fn tile(
        &mut self,
        url: Option<&str>,
        name: &str,
        dimension: f32,
        round: bool,
        fond: bool,
    ) -> AnyElement {
        let p = self.palette;
        let mut tile = div()
            .relative()
            .size(px(dimension))
            .flex_shrink_0()
            .overflow_hidden()
            .when(fond, |d| d.bg(p.highest))
            .text_color(p.muted)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(if dimension >= 32. {
                14.
            } else {
                dimension * 0.5
            }))
            .font_weight(FontWeight::SEMIBOLD)
            .when(round, |d| d.rounded_full())
            .when(!round, |d| d.rounded(px(6.)));
        if let Some(url) = url {
            tile = tile.child(self.watch_image(url, 128));
            if let Some(image) = self.images.get(url) {
                return tile
                    .child(
                        img(image.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .when(round, |d| d.rounded_full())
                            .when(!round, |d| d.rounded(px(6.))),
                    )
                    .into_any_element();
            }
        }
        tile = tile.child(
            name.chars()
                .next()
                .unwrap_or('?')
                .to_uppercase()
                .to_string(),
        );
        tile.into_any_element()
    }
    pub(super) fn channel_icon(&mut self, room: &Salon, compact: bool, probe: bool) -> AnyElement {
        if self.admin_room() == Some(room.id.as_str()) {
            return Icon::new(IconName::Shield)
                .size(px(if compact { 20. } else { 16. }))
                .text_color(self.palette.accent)
                .into_any_element();
        }
        // Direct message: round badge with a coloured initial, or the avatar of
        // the other person when the core found it in the local profile. Same
        // dimensions as the other direct messages (20 px in the rail, 18 px in
        // the wide list).
        if room.is_dm {
            let taille = if compact { 20. } else { 18. };
            return self.dm_tile(room, taille, probe, compact);
        }
        // A voice room is recognised by its speaker, which replaces the `#` of
        // the text rooms. Folded rail, room without a logo: the speaker or the
        // initial alone would not tell the rooms apart. Coloured badge with the
        // initial, stable colour drawn from the identifier.
        if compact && !room.is_dm && room.icon.is_none() {
            let taille = 22.;
            let tile = div()
                .size(px(taille))
                .rounded(px(6.))
                .bg(initial_color(&room.id))
                .text_color(gpui::white())
                .text_size(px(12.))
                .font_weight(FontWeight::BOLD)
                .flex()
                .items_center()
                .justify_center()
                .child(room_initial(&room.name));
            if !room.has_voice {
                return tile.into_any_element();
            }
            return div()
                .relative()
                .size(px(taille))
                .child(tile)
                .child(
                    div()
                        .absolute()
                        .bottom(px(-3.))
                        .right(px(-4.))
                        .size(px(14.))
                        .rounded_full()
                        .bg(self.palette.surface)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Icon::new(IconName::Volume2)
                                .size(px(10.))
                                .text_color(self.palette.outline),
                        ),
                )
                .into_any_element();
        }
        // Voice room that has its own icon: keep it and add the speaker as a
        // badge. The emoji identifies the room, the speaker says that it is a
        // voice one.
        if room.has_voice && !room.is_dm && room.icon.is_some() {
            let taille = if compact { 22. } else { 18. };
            return div()
                .relative()
                .size(px(taille))
                .child(self.bare_tile(room.icon.as_deref(), &room.name, taille, false))
                .child(
                    div()
                        .absolute()
                        .bottom(px(-3.))
                        .right(px(-4.))
                        .size(px(14.))
                        .rounded_full()
                        .bg(self.palette.surface)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            // Same colour as the other room glyphs: an accent
                            // badge would draw the eye more than the room.
                            Icon::new(IconName::Volume2)
                                .size(px(10.))
                                .text_color(self.palette.outline),
                        ),
                )
                .into_any_element();
        }
        if room.has_voice && !room.is_dm {
            return Icon::new(IconName::Volume2)
                .size(px(if compact { 18. } else { 14. }))
                .text_color(self.palette.outline)
                .into_any_element();
        }
        if room.icon.is_some() || compact {
            self.bare_tile(
                room.icon.as_deref(),
                &room.name,
                if compact { 20. } else { 18. },
                false,
            )
        } else {
            Icon::new(IconName::Hash)
                .size(px(14.))
                .text_color(self.palette.outline)
                .into_any_element()
        }
    }
    /// Round badge of a direct message. The avatar of the other person (or the
    /// explicit logo of the room) is painted without a background as soon as it
    /// is loaded; until then, or when there is none, the white initial stays
    /// readable on the stable tint of the person.
    fn dm_tile(&mut self, room: &Salon, dimension: f32, probe: bool, compact: bool) -> AnyElement {
        let teinte = initial_color(dm_avatar_key(room));
        // Geometry probe of the checker: the real rectangle of the tile, not an
        // offset assumed from the line. The key carries the surface: the wide
        // list and the compact rail paint the same badge, and so does the
        // header of the active room; with a shared key the last one painted
        // would win and the harness would read the geometry of another surface.
        let probe = (self.preview_mode && probe).then(|| {
            self.record_bounds(&format!(
                "dm-tile-{}-{}",
                if compact { "rail" } else { "list" },
                room.id
            ))
        });
        let mut tile = div()
            .relative()
            .size(px(dimension))
            .flex_shrink_0()
            .overflow_hidden()
            .rounded_full()
            .text_color(gpui::white())
            .flex()
            .items_center()
            .justify_center()
            .text_size(px((dimension * 0.5).round()))
            .font_weight(FontWeight::BOLD);
        if let Some(url) = dm_avatar_url(room) {
            // Same cache as the other avatars: no profile request at render,
            // the picture is only requested when the tile is visible.
            tile = tile.child(self.watch_image(url, 128));
            if let Some(image) = self.images.get(url) {
                return tile
                    .when_some(probe, |tile, probe| tile.child(probe))
                    .child(
                        img(image.clone())
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                            .rounded_full(),
                    )
                    .into_any_element();
            }
        }
        tile.bg(teinte)
            .when_some(probe, |tile, probe| tile.child(probe))
            .child(room_initial(&room.name))
            .into_any_element()
    }
}

/// Avatar of a direct message: the explicit logo of the room first, then the
/// avatar of the other person resolved by the core.
pub(super) fn dm_avatar_url(room: &Salon) -> Option<&str> {
    room.icon.as_deref().or(room.dm_avatar_url.as_deref())
}

/// Tint key of a direct message: the person themselves, so that they keep their
/// colour from one room to another; failing that, the room.
pub(super) fn dm_avatar_key(room: &Salon) -> &str {
    room.dm_user_id.as_deref().unwrap_or(&room.id)
}

/// First letter or digit of the name (emojis and punctuation ignored), in upper
/// case; "#" when the name has none.
pub(super) fn room_initial(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "#".into())
}

/// Stable colour per room: FNV-1a of the identifier to a tint of a palette of
/// eight, dark enough for a white initial.
pub(super) fn initial_color(id: &str) -> Hsla {
    const HUES: [f32; 8] = [0.0, 0.08, 0.15, 0.33, 0.47, 0.58, 0.72, 0.85];
    let hash = id.bytes().fold(0x811c_9dc5u32, |h, b| {
        (h ^ b as u32).wrapping_mul(0x0100_0193)
    });
    gpui::hsla(HUES[(hash % 8) as usize], 0.55, 0.42, 1.)
}

#[cfg(test)]
mod initial_tests {
    use super::{dm_avatar_key, dm_avatar_url, initial_color, room_initial};
    use sion_matrix::Salon;

    #[test]
    fn initial_skips_emoji_and_punctuation() {
        assert_eq!(room_initial("test"), "T");
        assert_eq!(room_initial("🎮 jeux"), "J");
        assert_eq!(room_initial("--"), "#");
    }

    #[test]
    fn color_is_stable_per_room_and_varies_between_rooms() {
        assert_eq!(initial_color("!a:hs"), initial_color("!a:hs"));
        let distinct: std::collections::HashSet<String> =
            ["!a:hs", "!b:hs", "!c:hs", "!d:hs", "!e:hs"]
                .iter()
                .map(|id| format!("{:?}", initial_color(id)))
                .collect();
        assert!(distinct.len() > 1);
    }

    fn mp(
        id: &str,
        nom: &str,
        user: Option<&str>,
        logo: Option<&str>,
        avatar: Option<&str>,
    ) -> Salon {
        Salon {
            id: id.into(),
            name: nom.into(),
            icon: logo.map(str::to_owned),
            is_dm: true,
            dm_user_id: user.map(str::to_owned),
            dm_avatar_url: avatar.map(str::to_owned),
            membership: "join".into(),
            ..Salon::default()
        }
    }

    /// The explicit logo of the room wins, then the avatar of the other person
    /// resolved by the core, otherwise the initial.
    #[test]
    fn mp_logo_explicite_puis_avatar_puis_initiale() {
        let mut room = mp("!mp:hs", "Alice", Some("@alice:hs"), Some("mxc://logo"), Some("mxc://alice"));
        assert_eq!(dm_avatar_url(&room), Some("mxc://logo"));
        room.icon = None;
        assert_eq!(dm_avatar_url(&room), Some("mxc://alice"));
        room.dm_avatar_url = None;
        assert_eq!(dm_avatar_url(&room), None, "sans logo ni profil : initiale");
    }

    /// The tint follows the person: they keep their colour from one direct
    /// message to another; a direct message without a known person falls back
    /// to the room.
    #[test]
    fn mp_couleur_stable_par_personne_entre_salons() {
        let a = mp("!a:hs", "Alice", Some("@alice:hs"), None, None);
        let b = mp("!b:hs", "Alice (autre salon)", Some("@alice:hs"), None, None);
        assert_eq!(dm_avatar_key(&a), "@alice:hs");
        assert_eq!(dm_avatar_key(&a), dm_avatar_key(&b));
        assert_eq!(
            format!("{:?}", initial_color(dm_avatar_key(&a))),
            format!("{:?}", initial_color(dm_avatar_key(&b)))
        );
        let orphelin = mp("!c:hs", "...", None, None, None);
        assert_eq!(dm_avatar_key(&orphelin), "!c:hs");
    }

    #[test]
    fn mp_sans_avatar_quatre_personnes_ont_des_teintes_distinctes() {
        let teintes: std::collections::HashSet<String> =
            ["@alice:hs", "@bruno:hs", "@chloe:hs", "@david:hs"]
                .iter()
                .map(|user| format!("{:?}", initial_color(user)))
                .collect();
        assert!(teintes.len() >= 2, "quatre MP doivent au moins se distinguer");
    }
}

impl SionApp {
    /// Scroll handle of a surface, created once then reused: a new handle at
    /// each render would lose the offset and make the thumb jump.
    pub(super) fn scroll_handle(&self, key: &str) -> ScrollHandle {
        let mut scrolls = self.scrolls.borrow_mut();
        scrolls.entry(key.to_owned()).or_default().clone()
    }

    /// Lays the bar over an area that already scrolls. The thumb is an absolute
    /// overlay: it reserves no width, fades two seconds after the last scroll
    /// and comes back when the area is hovered.
    ///
    /// The thumb lives in a box of zero size anchored to the current offset.
    /// GPUI measures the scrollable area on the layout bounds of the *direct*
    /// children (`elements/div.rs`, `content_size` then `scroll_max`): a bar
    /// placed directly at `top(-offset)` would add to the content everything
    /// already scrolled, so the largest scroll would follow the offset: the
    /// wheel would go down endlessly and the bar would show on a content that
    /// fits. The zero-size box does not count; the bar it contains overflows
    /// without lengthening the content.
    pub(super) fn with_scrollbar(
        &self,
        key: &str,
        axis: ScrollbarAxis,
        mut area: Stateful<Div>,
    ) -> Stateful<Div> {
        let handle = self.scroll_handle(key);
        // GPUI measures the scrollable area from the highest direct child, then
        // adds the inner margin: a box placed at the edge of the margin
        // (`top_0`) would count it twice and the area would scroll by as much.
        // The zero-size box is therefore placed at the start of the content,
        // and its children go back up by as much.
        let marge = |longueur: Option<DefiniteLength>| match longueur {
            Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(valeur))) => valeur,
            // Default rem of GPUI: the application does not change it.
            Some(DefiniteLength::Absolute(AbsoluteLength::Rems(rems))) => px(rems.0 * 16.),
            _ => px(0.),
        };
        let padding = &area.style().padding;
        let ancre = if axis.is_vertical() {
            point(px(0.), marge(padding.top))
        } else {
            point(marge(padding.left), px(0.))
        };
        // An absolute child of a scrolling area moves with the content: anchor
        // it in advance to the current offset so that it stays at the edge of
        // the scrolling window instead of leaving with the text.
        let bounds = handle.bounds();
        let vertical = axis.is_vertical();
        let offset = handle.offset();
        let course = if vertical {
            f32::from(handle.max_offset().y)
        } else {
            f32::from(handle.max_offset().x)
        };
        // The offset is brought back to the known travel: beyond it, the
        // prepaint limits it without drawing again, and the bar would stay
        // shifted by one notch.
        let avance = (if vertical {
            f32::from(offset.y)
        } else {
            f32::from(offset.x)
        })
        .min(0.)
        .abs()
        .min(course.max(0.));
        let decalage = if vertical {
            point(px(0.), px(avance))
        } else {
            point(px(avance), px(0.))
        };
        let fenetre = if vertical {
            px(f32::from(bounds.size.height).max(1.))
        } else {
            px(f32::from(bounds.size.width).max(1.))
        };
        let probe = self
            .preview_mode
            .then(|| self.scroll_probe(key, axis, &handle, decalage - ancre));
        let live = self.preview_mode.then(|| {
            let handle = handle.clone();
            let directory = self.backend.directory.clone();
            let key = key.to_owned();
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(1.))
                .h(px(1.))
                .child(
                    canvas(
                        move |_, _, _| {
                            if key != "message-preview-content" {
                                return;
                            }
                            let bounds = handle.bounds();
                            let maximum = handle.max_offset();
                            let offset = handle.offset();
                            let value = json!({
                                "key": key,
                                "view": [f32::from(bounds.size.width), f32::from(bounds.size.height)],
                                "max": [f32::from(maximum.x), f32::from(maximum.y)],
                                "offset": [f32::from(offset.x), f32::from(offset.y)],
                            });
                            let _ = crate::config::private_write(
                                &directory.join("preview-scroll.json"),
                                value.to_string().as_bytes(),
                            );
                        },
                        |_, _, _, _| {},
                    )
                    .size_full(),
                )
        });
        // The bar keeps the size of the scrolling window; it is only shifted to
        // compensate for the movement of the content.
        let barre = div()
            .absolute()
            .top(decalage.y - ancre.y)
            .left(decalage.x - ancre.x)
            .when(vertical, |d| d.left_0().right_0().h(fenetre))
            .when(!vertical, |d| d.top_0().bottom_0().w(fenetre))
            .child(
                Scrollbar::new(&handle)
                    .id(ElementId::Name(format!("scrollbar-{key}").into()))
                    .axis(axis)
                    .mode(ScrollbarMode::Hover),
            );
        area.track_scroll(&handle).child(
            // Zero-size box: it does not lengthen the content (see above), its
            // absolute children freely overflow downwards.
            div()
                .absolute()
                .top(ancre.y)
                .left(ancre.x)
                .when(vertical, |d| d.w_full().h(px(0.)))
                .when(!vertical, |d| d.h_full().w(px(0.)))
                .children(probe)
                .children(live)
                .child(barre),
        )
    }

    /// Same bar, for the areas that scroll through a virtualised list
    /// (`ListState`, `UniformListScrollHandle`) instead of a `ScrollHandle`.
    pub(super) fn scrollbar_over<H>(&self, key: &str, axis: ScrollbarAxis, handle: &H) -> AnyElement
    where
        H: gpui_component::scroll::ScrollbarHandle + Clone + 'static,
    {
        Scrollbar::new(handle)
            .id(ElementId::Name(format!("scrollbar-{key}").into()))
            .axis(axis)
            .mode(ScrollbarMode::Hover)
            .into_any_element()
    }

    /// Check probe: rectangle of the thumb as it is painted, plus the height of
    /// the window and that of the content, so that the captures measure a bar
    /// and the limit of the scroll instead of guessing them. The thumb is
    /// missing when the content fits in the area, which is an assertion too:
    /// `scroll-total-{key}` then equals the window.
    fn scroll_probe(
        &self,
        key: &str,
        axis: ScrollbarAxis,
        handle: &ScrollHandle,
        decalage: Point<Pixels>,
    ) -> AnyElement {
        let bounds = handle.bounds();
        let vertical = axis.is_vertical();
        let visible = f32::from(if vertical {
            bounds.size.height
        } else {
            bounds.size.width
        });
        let total = visible
            + f32::from(if vertical {
                handle.max_offset().y
            } else {
                handle.max_offset().x
            });
        // `offset` is negative when going down: the travel of the thumb counts
        // positively from the top.
        let offset = -f32::from(if vertical {
            handle.offset().y
        } else {
            handle.offset().x
        });
        let mut probe = div()
            .absolute()
            .top(decalage.y)
            .left(decalage.x)
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(1.))
                    .h(px(visible))
                    .child(self.record_bounds(&format!("scroll-view-{key}"))),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(1.))
                    .h(px(total))
                    .child(self.record_bounds(&format!("scroll-total-{key}"))),
            )
            // Pure heights, not affected by the movement of the content: the
            // available travel and the current offset, so that the harness
            // checks the limit (largest offset = content − window).
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(1.))
                    .h(px((total - visible).max(0.)))
                    .child(self.record_bounds(&format!("scroll-max-{key}"))),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(1.))
                    .h(px(offset.clamp(0., (total - visible).max(0.))))
                    .child(self.record_bounds(&format!("scroll-offset-{key}"))),
            );
        if let Some(rect) = scroll::pouce(total, visible, offset) {
            probe = probe.child(
                div()
                    .absolute()
                    .when(vertical, |d| {
                        d.top(px(rect.top))
                            .right(px(2.))
                            .w(px(6.))
                            .h(px(rect.height))
                    })
                    .when(!vertical, |d| {
                        d.left(px(rect.top))
                            .bottom(px(2.))
                            .w(px(rect.height))
                            .h(px(6.))
                    })
                    .child(self.record_bounds(&format!("scroll-thumb-{key}"))),
            );
        }
        probe.into_any_element()
    }
}

#[cfg(test)]
mod image_request_tests {
    use super::SionApp;

    #[test]
    fn une_image_chargee_ou_en_vol_n_est_jamais_redemandee() {
        assert!(!SionApp::should_request_image(true, false, true));
        assert!(!SionApp::should_request_image(false, true, true));
    }

    #[test]
    fn un_echec_recent_bloque_la_requete_jusqu_au_cooldown() {
        // `failure_ready` comes from `Failures::ready`: false during the whole
        // cooldown, so at most one request per window and never per frame.
        assert!(!SionApp::should_request_image(false, false, false));
        assert!(SionApp::should_request_image(false, false, true));
    }
}

/// Role of a button of a dialog footer (`SionApp::dialog_button`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogButton {
    Secondary,
    Primary,
    Danger,
}

/// Single-line or multi-line input field: GPUI Kit splits them into two types,
/// the forms present them the same way.
pub(super) enum TextEntry<'a> {
    Line(&'a Entity<InputState>),
    Area(&'a Entity<TextareaState>),
}

impl<'a> From<&'a Entity<InputState>> for TextEntry<'a> {
    fn from(state: &'a Entity<InputState>) -> Self {
        Self::Line(state)
    }
}

impl<'a> From<&'a Entity<TextareaState>> for TextEntry<'a> {
    fn from(state: &'a Entity<TextareaState>) -> Self {
        Self::Area(state)
    }
}

impl TextEntry<'_> {
    /// Style shared by the form fields: whole width, 10 px corners, given
    /// background.
    pub(super) fn field(self, background: Hsla, disabled: bool) -> AnyElement {
        match self {
            Self::Line(state) => Input::new(state)
                .w_full()
                .rounded(px(10.))
                .bg(background)
                .py(px(5.))
                .disabled(disabled)
                .into_any_element(),
            // `xsmall` inner margins (4 px, 0) + 8 px here: 12 / 5 px in all.
            Self::Area(state) => Textarea::new(state)
                .xsmall()
                .w_full()
                .rounded(px(10.))
                .bg(background)
                .px(px(8.))
                .py(px(5.))
                .disabled(disabled)
                .into_any_element(),
        }
    }
}

/// Input of a generic form field: one line, or several (topic of a room, text
/// and reference of a generated voice).
#[derive(Clone)]
pub(super) enum FieldInput {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

impl FieldInput {
    pub(super) fn value(&self, cx: &App) -> SharedString {
        match self {
            Self::Line(state) => state.read(cx).value(),
            Self::Area(state) => state.read(cx).value(),
        }
    }

    pub(super) fn set_value(
        &self,
        value: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let value = value.into();
        match self {
            Self::Line(state) => state.update(cx, |state, cx| state.set_value(value, window, cx)),
            Self::Area(state) => state.update(cx, |state, cx| state.set_value(value, window, cx)),
        }
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Line(state) => state.update(cx, |state, cx| state.focus(window, cx)),
            Self::Area(state) => state.update(cx, |state, cx| state.focus(window, cx)),
        }
    }

    /// Single-line field: the import forms only have that one.
    pub(super) fn line(&self) -> Option<&Entity<InputState>> {
        match self {
            Self::Line(state) => Some(state),
            Self::Area(_) => None,
        }
    }

    /// Expected single-line field (imports, account, administration…): a
    /// multi-line field here would be a construction error of the form.
    pub(super) fn line_state(&self) -> &Entity<InputState> {
        self.line()
            .expect("champ multiligne utilisé là où une seule ligne est prévue")
    }

    pub(super) fn insert(&self, text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
        let text = text.into();
        match self {
            Self::Line(state) => state.update(cx, |state, cx| state.insert(text, window, cx)),
            Self::Area(state) => state.update(cx, |state, cx| state.insert(text, window, cx)),
        }
    }

    pub(super) fn set_placeholder(
        &self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let text = text.into();
        match self {
            Self::Line(state) => {
                state.update(cx, |state, cx| state.set_placeholder(text, window, cx))
            }
            Self::Area(state) => {
                state.update(cx, |state, cx| state.set_placeholder(text, window, cx))
            }
        }
    }

    #[cfg(debug_assertions)]
    pub(super) fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self {
            Self::Line(state) => state.read(cx).focus_handle(cx),
            Self::Area(state) => state.read(cx).focus_handle(cx),
        }
    }

    pub(super) fn subscribe<T: 'static>(
        &self,
        cx: &mut Context<T>,
        mut on_event: impl FnMut(&mut T, &InputEvent, &mut Context<T>) + 'static,
    ) -> Subscription {
        match self {
            Self::Line(state) => {
                cx.subscribe(state, move |this, _, event: &InputEvent, cx| on_event(this, event, cx))
            }
            Self::Area(state) => {
                cx.subscribe(state, move |this, _, event: &InputEvent, cx| on_event(this, event, cx))
            }
        }
    }

    pub(super) fn subscribe_in<T: 'static>(
        &self,
        window: &Window,
        cx: &mut Context<T>,
        mut on_event: impl FnMut(&mut T, &InputEvent, &mut Window, &mut Context<T>) + 'static,
    ) -> Subscription {
        match self {
            Self::Line(state) => cx.subscribe_in(state, window, move |this, _, event, window, cx| {
                on_event(this, event, window, cx)
            }),
            Self::Area(state) => cx.subscribe_in(state, window, move |this, _, event, window, cx| {
                on_event(this, event, window, cx)
            }),
        }
    }
}
