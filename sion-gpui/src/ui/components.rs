//! Sion controls with the dimensions of the Tauri components. Native GPUI
//! elements keep the same commands without imposing a library button theme.
use super::*;

impl SionApp {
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
                        if !this.images.contains_key(&url) && this.image_requests.insert(url.clone()) {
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
            .hover(|style| style.bg(self.palette.high))
            .on_click(cx.listener(move |this, _, window, cx| this.act(action.clone(), window, cx)))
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
        let p = self.palette;
        let mut tile = div()
            .relative()
            .size(px(dimension))
            .flex_shrink_0()
            .overflow_hidden()
            .bg(p.highest)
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
    pub(super) fn channel_icon(&mut self, room: &Salon, compact: bool) -> AnyElement {
        if self.admin_room() == Some(room.id.as_str()) {
            return Icon::new(IconName::Shield)
                .size(px(if compact { 20. } else { 16. }))
                .text_color(self.palette.accent)
                .into_any_element();
        }
        if room.icon.is_some() || compact || room.is_dm {
            self.avatar_tile(
                room.icon.as_deref(),
                &room.name,
                if compact { 20. } else { 18. },
                room.is_dm,
            )
        } else {
            Icon::new(IconName::Hash)
                .size(px(14.))
                .text_color(self.palette.outline)
                .into_any_element()
        }
    }
}
