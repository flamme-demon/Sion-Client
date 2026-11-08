use super::*;

impl SionApp {
    pub(super) fn render_link_preview(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.preferences.link_previews {
            return None;
        }
        let url = crate::links::first_url(text)?;
        if !self.link_previews.contains_key(&url) {
            if self.link_previews.len() >= 200 {
                if let Some(old) = self.link_previews.keys().next().cloned() {
                    self.link_previews.remove(&old);
                }
            }
            self.link_previews.insert(url.clone(), None);
            if !self.preview_mode {
                self.backend.dispatch(Action::LinkPreview(url.clone()));
            }
        }
        let preview = self.link_previews.get(&url)?.clone()?;
        let p = self.palette;
        let mut label = div().flex_1().min_w_0().flex().flex_col().gap(px(2.));
        if !preview.title.is_empty() {
            label = label.child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_ellipsis()
                    .child(preview.title),
            );
        }
        if !preview.description.is_empty() {
            label = label.child(
                div()
                    .text_size(px(11.))
                    .line_height(relative(1.4))
                    .max_h(px(32.))
                    .overflow_hidden()
                    .text_color(p.muted)
                    .child(preview.description),
            );
        }
        if !preview.site.is_empty() {
            label = label.child(
                div()
                    .text_size(px(10.))
                    .text_color(p.outline)
                    .text_ellipsis()
                    .child(preview.site),
            );
        }
        let mut card = div()
            .id(SharedString::from(format!("link-{url}")))
            .relative()
            .flex()
            .gap(px(12.))
            .items_center()
            .mt(px(6.))
            .p(px(10.))
            .max_w(px(400.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.outline_variant)
            .bg(p.high)
            .overflow_hidden()
            .cursor_pointer()
            .hover(|d| d.bg(p.card))
            .on_click(cx.listener(move |this, _, _, _| {
                if !this.preview_mode {
                    let url = url.clone();
                    this.backend.runtime.spawn_blocking(move || {
                        let _ = open::that(url);
                    });
                }
            }));
        if let Some(source) = preview.image {
            let mut image = div()
                .relative()
                .size(px(80.))
                .flex_shrink_0()
                .rounded(px(8.))
                .overflow_hidden()
                .child(self.watch_image(&source, 256));
            if let Some(data) = self.images.get(&source).cloned() {
                image = image.child(img(data).size_full().object_fit(ObjectFit::Cover));
            }
            card = card.child(image);
        }
        Some(card.child(label).into_any_element())
    }
}
