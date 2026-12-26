//! Autocompletion of the composer: "@" mentions and ":" emojis.
//!
//! Detection on the text before the cursor (`@(\w*)$`, then `:(\w{2,})$` only
//! without a mention), filtering of the members of the active room (displayed
//! name or identifier, case-insensitive, eight at most), shortcodes that start
//! with the query first then those that contain it, insertion that replaces the
//! query and puts the cursor after the inserted text. The list is painted above
//! the input area (320 px high, active line highlighted).
//!
//! Sending a mention is not handled here: the engine builds `formatted_body`
//! (matrix.to links) and `m.mentions` from the text alone
//! (`src-tauri/sion-matrix/src/envoi.rs::mentions`, called by
//! `envoyer_texte_transaction`). Inserting `@DisplayedName ` is therefore
//! enough.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Mention,
    Emoji,
}

impl Kind {
    fn marker(self) -> char {
        match self {
            Self::Mention => '@',
            Self::Emoji => ':',
        }
    }
    /// `@(\w*)` accepts the empty query (the "@" button opens the list),
    /// `:(\w{2,})` requires two characters.
    fn minimum(self) -> usize {
        match self {
            Self::Mention => 0,
            Self::Emoji => 2,
        }
    }
}

/// Current query, as the detection produced it (lower case).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Query {
    pub kind: Kind,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Item {
    Member {
        user_id: String,
        display_name: String,
        avatar_url: Option<String>,
    },
    Emoji {
        shortcode: String,
        emoji: String,
    },
}

/// State of the floating list. `query` survives Escape: the list stays closed
/// as long as the text does not change, then the next keystroke opens it again.
#[derive(Clone, Debug, Default)]
pub(super) struct Autocomplete {
    pub query: Option<Query>,
    pub items: Vec<Item>,
    pub index: usize,
}

impl Autocomplete {
    pub fn is_open(&self) -> bool {
        !self.items.is_empty()
    }
    pub fn close(&mut self) {
        self.items.clear();
        self.index = 0;
    }
    pub fn previous(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.index = (self.index + self.items.len() - 1) % self.items.len();
    }
    pub fn next(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.index = (self.index + 1) % self.items.len();
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// `@(\w*)$` on the text before the cursor, otherwise `:(\w{2,})$`. `cursor` is
/// a byte offset (inclusive end of the selection of the Input).
pub(super) fn detect(text: &str, cursor: usize) -> Option<Query> {
    let before = text.get(..cursor)?;
    for kind in [Kind::Mention, Kind::Emoji] {
        let mut start = before.len();
        for (index, character) in before.char_indices().rev() {
            if character.is_ascii_alphanumeric() || character == '_' {
                start = index;
            } else {
                break;
            }
        }
        let word = &before[start..];
        if word.chars().count() < kind.minimum() {
            continue;
        }
        if !before[..start].ends_with(kind.marker()) {
            continue;
        }
        return Some(Query {
            kind,
            text: word.to_lowercase(),
        });
    }
    None
}

/// Displayed name **or** identifier that contains the query, case-insensitive,
/// eight members at most, in the order of the room.
pub(super) fn mentions(members: &[sion_matrix::MembreSalon], query: &str) -> Vec<Item> {
    members
        .iter()
        .filter(|member| {
            member.display_name.to_lowercase().contains(query)
                || member.user_id.to_lowercase().contains(query)
        })
        .take(8)
        .map(|member| Item::Member {
            user_id: member.user_id.clone(),
            display_name: member.display_name.clone(),
            avatar_url: member.avatar_url.clone(),
        })
        .collect()
}

#[derive(serde::Deserialize)]
struct Shortcode {
    shortcode: String,
    emoji: String,
}

/// GitHub catalogue of the shortcodes, in the order of `EMOJI_DATA` of
/// `src/utils/emojiData.ts` (same emojibase source file), so that both
/// applications offer exactly the same entries.
static SHORTCODES: std::sync::LazyLock<Vec<Shortcode>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/emoji-shortcodes.json"))
        .expect("catalogue de shortcodes intégré")
});

/// `startsWith` first, then `contains`, eight at most.
pub(super) fn emojis(query: &str) -> Vec<Item> {
    let (mut starts, mut rest) = (Vec::new(), Vec::new());
    for entry in SHORTCODES.iter() {
        if entry.shortcode.starts_with(query) {
            starts.push(entry);
        } else if entry.shortcode.contains(query) {
            rest.push(entry);
        }
    }
    starts
        .into_iter()
        .chain(rest)
        .take(8)
        .map(|entry| Item::Emoji {
            shortcode: entry.shortcode.clone(),
            emoji: entry.emoji.clone(),
        })
        .collect()
}

/// Replaces the query (`@word` or `:word`) before the cursor with `replacement`
/// and returns the new text with the position of the cursor after the
/// replacement. Without a marker before the word, the text is simply inserted
/// at the cursor.
pub(super) fn replace(text: &str, cursor: usize, kind: Kind, replacement: &str) -> (String, usize) {
    let Some(before) = text.get(..cursor) else {
        return (text.to_owned(), cursor);
    };
    let mut start = before.len();
    for (index, character) in before.char_indices().rev() {
        if character.is_ascii_alphanumeric() || character == '_' {
            start = index;
        } else {
            break;
        }
    }
    let marker = kind.marker();
    let cut = if before[..start].ends_with(marker) {
        start - marker.len_utf8()
    } else {
        before.len()
    };
    let mut new_text = String::with_capacity(text.len() + replacement.len());
    new_text.push_str(&text[..cut]);
    new_text.push_str(replacement);
    let new_cursor = new_text.len();
    new_text.push_str(&text[cursor..]);
    (new_text, new_cursor)
}

/// Position (line, column in characters) expected by
/// `InputState::set_cursor_position`.
pub(super) fn position(text: &str, cursor: usize) -> gpui_component::input::Position {
    let before = text.get(..cursor).unwrap_or(text);
    let line = before.matches('\n').count() as u32;
    let character = before.rsplit('\n').next().unwrap_or("").chars().count() as u32;
    gpui_component::input::Position::new(line, character)
}

impl SionApp {
    /// Computes the query again at each frame: the cursor moves without a
    /// `Change` event (arrows, click). When the room does not have its members
    /// yet, the existing details request is sent again.
    pub(super) fn sync_autocomplete(&mut self, cx: &App) {
        let (text, cursor) = {
            let input = self.composer.read(cx);
            (input.value().to_string(), input.cursor())
        };
        let detected = detect(&text, cursor);
        if detected == self.autocomplete.query {
            return;
        }
        self.autocomplete.reset();
        let Some(query) = detected else {
            return;
        };
        let items = match query.kind {
            Kind::Mention => {
                let room = self.preferences.active_room.clone();
                let members = room
                    .as_ref()
                    .and_then(|room| self.details.get(room))
                    .map(|details| details.membres.as_slice())
                    .unwrap_or_default();
                if let Some(room) = room
                    && !self.details.contains_key(&room)
                        && self.selecting_rooms.insert(room.clone())
                    {
                        self.backend.dispatch(Action::MemberDetails(room));
                    }
                mentions(members, &query.text)
            }
            Kind::Emoji => emojis(&query.text),
        };
        self.autocomplete.index = 0;
        self.autocomplete.items = items;
        self.autocomplete.query = Some(query);
    }

    /// Keys of the list, read before the shortcuts of the Input (which binds
    /// Enter, Tab, up/down and Escape in its context): `intercept_keystrokes`
    /// captures them at the level of the application. Returns `true` when the
    /// list consumed the key.
    pub(super) fn autocomplete_key(
        &mut self,
        event: &gpui::KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.autocomplete.is_open() {
            return false;
        }
        if !self.composer.read(cx).focus_handle(cx).is_focused(window) {
            return false;
        }
        let keystroke = &event.keystroke;
        if keystroke.modifiers.control || keystroke.modifiers.alt || keystroke.modifiers.platform {
            return false;
        }
        match keystroke.key.as_str() {
            "up" => {
                self.autocomplete.previous();
                cx.notify();
                true
            }
            "down" => {
                self.autocomplete.next();
                cx.notify();
                true
            }
            "enter" | "tab" if !keystroke.modifiers.shift => {
                let index = self.autocomplete.index;
                self.pick_autocomplete(index, window, cx);
                true
            }
            "escape" => {
                self.autocomplete.close();
                cx.notify();
                true
            }
            _ => false,
        }
    }

    /// Inserts the chosen entry in place of the query, without sending.
    pub(super) fn pick_autocomplete(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(item), Some(query)) = (
            self.autocomplete.items.get(index).cloned(),
            self.autocomplete.query.clone(),
        ) else {
            return;
        };
        let (text, cursor) = {
            let input = self.composer.read(cx);
            (input.value().to_string(), input.cursor())
        };
        let replacement = match &item {
            Item::Member { display_name, .. } => format!("@{display_name} "),
            Item::Emoji { emoji, .. } => emoji.clone(),
        };
        let (new_text, new_cursor) = replace(&text, cursor, query.kind, &replacement);
        // The query no longer matches the inserted text: the next frame closes
        // the list without opening it again.
        self.autocomplete.close();
        self.composer.update(cx, |input, cx| {
            input.set_value(new_text.clone(), window, cx);
            input.set_cursor_position(position(&new_text, new_cursor), window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Floating list above the input area. Painted as `deferred` by
    /// `render_composer`: the conversation card is `overflow_hidden`, a simply
    /// absolute list would be cropped there.
    pub(super) fn render_autocomplete(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.autocomplete.is_open() {
            return None;
        }
        let p = self.palette;
        let items = self.autocomplete.items.clone();
        let active = self.autocomplete.index;
        let mut list = div()
            .id("composer-autocomplete")
            .relative()
            .w_full()
            .rounded(px(16.))
            .bg(p.high)
            .shadow_lg()
            .p(px(4.))
            .max_h(px(320.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .child(self.record_scroll_bounds("autocomplete-list", (4., 4.)));
        for (index, item) in items.into_iter().enumerate() {
            let mut row = div()
                .id(("autocomplete-row", index))
                .relative()
                .w_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(12.))
                .py(px(8.))
                .rounded(px(12.))
                .text_size(px(13.))
                .cursor_pointer()
                .when(index == active, |row| row.bg(p.secondary_container))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.pick_autocomplete(index, window, cx)
                    }),
                )
                .child(self.record_bounds(&format!("autocomplete-row-{index}")));
            match item {
                Item::Member {
                    user_id,
                    display_name,
                    avatar_url,
                } => {
                    row = row
                        .child(self.avatar_tile(avatar_url.as_deref(), &display_name, 24., true))
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_weight(FontWeight::MEDIUM)
                                .whitespace_nowrap()
                                .child(display_name.clone()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_size(px(11.))
                                .text_color(p.outline)
                                .whitespace_nowrap()
                                .child(user_id),
                        );
                }
                Item::Emoji { shortcode, emoji } => {
                    row = row
                        .child(self.color_emoji(&emoji, 20., window))
                        .child(div().whitespace_nowrap().child(format!(":{shortcode}:")));
                }
            }
            list = list.child(row);
        }
        Some(list.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, Query, detect, emojis, mentions, position, replace};
    use sion_matrix::MembreSalon;

    fn membre(nom: &str, id: &str) -> MembreSalon {
        MembreSalon {
            user_id: format!("@{id}:sion.test"),
            display_name: nom.into(),
            avatar_url: None,
            power_level: 0,
            presence: None,
        }
    }

    fn salon() -> Vec<MembreSalon> {
        vec![
            membre("Camille", "camille"),
            membre("Alex", "alex"),
            membre("Aperçu", "apercu"),
            membre("Lou", "lou"),
            membre("Sam", "sam"),
            membre("Carla", "carla"),
            membre("Cécile", "cecile"),
            membre("Colin", "colin"),
            membre("Carlos", "carlos"),
            membre("Chloé", "chloe"),
        ]
    }

    fn mention(text: &str) -> Option<Query> {
        detect(text, text.len()).filter(|query| query.kind == Kind::Mention)
    }

    #[test]
    fn detects_mention_after_a_marker_and_keeps_the_emoji_trigger_apart() {
        assert_eq!(mention("@").unwrap().text, "");
        assert_eq!(mention("salut @ca").unwrap().text, "ca");
        assert_eq!(mention("@CA").unwrap().text, "ca");
        assert_eq!(mention("@_x1").unwrap().text, "_x1");
        // Cursor in the middle: only the text before the cursor counts.
        assert_eq!(detect("salut @carla", 9).unwrap().text, "ca");
        assert!(
            mention("salut@ca").is_some(),
            "comme la regex Tauri, sans limite de mot"
        );
        assert!(mention("@ca ").is_none());
        assert!(mention("courriel@").is_some());
        assert!(mention("@c-a").is_none(), "le tiret n'est pas un \\w");
        let emoji = detect("bonjour :sm", 11).unwrap();
        assert_eq!((emoji.kind, emoji.text.as_str()), (Kind::Emoji, "sm"));
        assert!(
            detect("bonjour :s", 10).is_none(),
            "deux caractères minimum"
        );
        assert!(detect(":sm", 1).is_none());
        assert_eq!(detect("@ca:sm", 6).unwrap().kind, Kind::Emoji);
    }

    #[test]
    fn mention_filter_matches_name_or_id_ignores_case_and_caps_at_eight() {
        let salon = salon();
        let tous = mentions(&salon, "");
        assert_eq!(tous.len(), 8);
        assert!(
            matches!(&tous[0], super::Item::Member { display_name, .. } if display_name == "Camille")
        );
        // "c" is in "Camille", "Aperçu" (identifier), Carla, Cécile, Colin,
        // Carlos and Chloé, but not in Alex, Lou or Sam.
        assert_eq!(mentions(&salon, "c").len(), 7);
        assert_eq!(
            mentions(&salon, "").len(),
            8,
            "huit au plus, même si tout correspond"
        );
        let alex = mentions(&salon, "alex");
        assert_eq!(alex.len(), 1);
        let par_id = mentions(&salon, "apercu");
        assert!(
            matches!(&par_id[0], super::Item::Member { display_name, .. } if display_name == "Aperçu")
        );
        assert_eq!(mentions(&salon, "zz").len(), 0);
    }

    #[test]
    fn emoji_filter_prioritises_prefixes_then_contains_and_caps_at_eight() {
        let sm = emojis("sm");
        assert_eq!(sm.len(), 8);
        let noms: Vec<String> = sm
            .iter()
            .map(|item| match item {
                super::Item::Emoji { shortcode, .. } => shortcode.clone(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            noms,
            [
                "small_airplane",
                "small_blue_diamond",
                "small_orange_diamond",
                "small_red_triangle",
                "small_red_triangle_down",
                "smile",
                "smile_cat",
                "smiley"
            ]
        );
        let joy = emojis("joy");
        assert!(matches!(&joy[0], super::Item::Emoji { emoji, .. } if emoji == "😂"));
        // The shortcodes that start with the query come first.
        let heart = emojis("heart");
        let tetes: Vec<&str> = heart
            .iter()
            .map(|item| match item {
                super::Item::Emoji { shortcode, .. } => shortcode.as_str(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(tetes[..2], ["hearts", "heart"]);
        assert_eq!(tetes[2], "heart_decoration");
        assert!(emojis("zzzz").is_empty());
    }

    #[test]
    fn insertion_replaces_the_query_and_leaves_the_cursor_after_the_text() {
        let (text, cursor) = replace("salut @ca", 9, Kind::Mention, "@Camille ");
        assert_eq!(text, "salut @Camille ");
        assert_eq!(cursor, text.len());
        let (text, cursor) = replace("salut @ca la", 9, Kind::Mention, "@Camille ");
        assert_eq!(text, "salut @Camille  la");
        assert_eq!(cursor, "salut @Camille ".len());
        let (text, cursor) = replace("bonjour :sm", 11, Kind::Emoji, "😄");
        assert_eq!((text.as_str(), cursor), ("bonjour 😄", "bonjour 😄".len()));
        let (text, _) = replace("déjà 😀", "déjà 😀".len(), Kind::Emoji, "🔥");
        assert_eq!(text, "déjà 😀🔥", "sans requête, insertion simple");
        let (text, cursor) = replace("@", 1, Kind::Mention, "@Lou ");
        assert_eq!((text.as_str(), cursor), ("@Lou ", 5));
        let apres_saut = position("salut\n@Camille ", "salut\n@Camille ".len());
        assert_eq!((apres_saut.line, apres_saut.character), (1, 9));
        assert_eq!(position("@Camille ", 3).character, 3);
    }
}
