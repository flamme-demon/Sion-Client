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

impl SionApp {
    pub(super) fn reaction_emoji(&mut self, value: &str, window: &mut Window) -> AnyElement {
        self.emoji_budget.touch(value);
        if !self.emoji_images.contains_key(value) {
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
        }
        if let Some(Some(image)) = self.emoji_images.get(value) {
            img(image.clone())
                .w(px(18.))
                .h(px(20.))
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        } else {
            div()
                .text_size(px(16.))
                .line_height(px(20.))
                .child(value.to_owned())
                .into_any_element()
        }
    }

    pub(super) fn render_emoji(&self, cx: &mut Context<Self>) -> AnyElement {
        let search = self.emoji_search.read(cx).value().to_lowercase();
        let group = self
            .overlay
            .as_ref()
            .and_then(|overlay| overlay.data["group"].as_i64())
            .unwrap_or_default();
        let mut body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(Input::new(&self.emoji_search).cleanable(true));
        let mut recent = div().flex().flex_wrap().gap_1();
        for (index, emoji) in self.preferences.recent_emojis.iter().enumerate() {
            recent = recent.child(
                self.button(
                    SharedString::from(format!("recent-emoji-{index}")),
                    emoji.clone(),
                    UiAction::PickEmoji(emoji.clone()),
                    cx,
                )
                .ghost()
                .w(px(38.))
                .h(px(38.)),
            );
        }
        body = body.child(recent);
        let mut groups = div().flex().flex_wrap().gap_2();
        for (id, title) in [
            (0, "😀"),
            (1, "👋"),
            (3, "🐱"),
            (4, "🍔"),
            (5, "✈️"),
            (6, "⚽"),
            (7, "💡"),
            (8, "❤️"),
            (9, "🏳️"),
        ] {
            groups = groups.child(
                self.button(
                    SharedString::from(format!("emoji-group-{id}")),
                    title,
                    UiAction::EmojiGroup(id),
                    cx,
                )
                .selected(group == id),
            );
        }
        let mut grid = div().flex().flex_wrap().gap_1();
        for (index, emoji) in EMOJIS
            .iter()
            .enumerate()
            .filter(|(_, emoji)| {
                if search.is_empty() {
                    emoji.group == group
                } else {
                    emoji.keywords.contains(&search) || emoji.emoji == search
                }
            })
            .take(300)
        {
            grid = grid.child(
                self.button(
                    SharedString::from(format!("emoji-{index}")),
                    emoji.emoji.clone(),
                    UiAction::PickEmoji(emoji.emoji.clone()),
                    cx,
                )
                .ghost()
                .w(px(38.))
                .h(px(38.)),
            );
        }
        body.child(groups).child(grid).into_any_element()
    }
}
