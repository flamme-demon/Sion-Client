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
        // Le salon chiffré se lit dans les détails déjà chargés à l'ouverture
        // du salon. Tant qu'ils manquent, on ne prévisualise pas : mieux vaut
        // aucune requête qu'une fuite du lien dans un salon chiffré.
        let room = self.preferences.active_room.clone().unwrap_or_default();
        let encrypted = self
            .details
            .get(&room)
            .map(|details| details.encryption.is_some())
            .unwrap_or(true);
        let plan = crate::links::preview_source(&self.preferences, encrypted);
        if plan == crate::links::PreviewPlan::None {
            return None;
        }
        let url = crate::links::first_url(text)?;
        // Un aperçu en échec attend son cooldown : sans cette garde, l'absence
        // d'entrée relancerait une requête à chaque frame.
        if !self.link_previews.contains_key(&url) && self.link_preview_failed.ready(&url) {
            if self.link_previews.len() >= 200 {
                if let Some(old) = self.link_previews.keys().next().cloned() {
                    self.link_previews.remove(&old);
                }
            }
            self.link_previews.insert(url.clone(), None);
            let fixture = std::env::var_os("SION_GPUI_PREVIEW_LINK_FIXTURE").is_some();
            if !self.preview_mode || fixture {
                self.backend.dispatch(Action::LinkPreview {
                    url: url.clone(),
                    plan,
                });
            }
        }
        let preview = self.link_previews.get(&url)?.clone()?;
        // Même règle que Tauri (`LinkPreview.tsx` : `data.title ||
        // data.description`) : une page sans OpenGraph exploitable ne peint
        // aucune carte. Sans ce filtre, le port dessinait une capsule vide
        // pleine largeur sous le message (une page sans métadonnées renvoie
        // un aperçu aux champs vides, pas une erreur).
        if !crate::links::preview_has_card(&preview) {
            return None;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = std::fs::write(
                self.backend.directory.join("preview-link.json"),
                json!({
                    "url": url,
                    "title": preview.title,
                    "description": preview.description,
                    "site": preview.site,
                    "image": preview.image.is_some(),
                })
                .to_string(),
            );
        }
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
                if !this.preview_mode && this.preferences.link_previews {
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
                .child(self.watch_image(&source, 256))
                .child(self.record_bounds("link-preview-image"));
            if let Some(data) = self.images.get(&source).cloned() {
                image = image.child(img(data).size_full().object_fit(ObjectFit::Cover));
            }
            card = card.child(image);
        }
        Some(
            card.child(label)
                .child(self.record_bounds("link-preview-card"))
                .into_any_element(),
        )
    }
}
