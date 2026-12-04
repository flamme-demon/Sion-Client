//! Autocomplétion du composeur : mentions « @ » et smileys « : ».
//!
//! Réplique de `src/components/chat/ChatInput.tsx` — détection sur le texte
//! avant le curseur (`@(\w*)$`, puis `:(\w{2,})$` seulement sans mention),
//! filtrage des membres du salon actif (nom affiché ou identifiant, sans
//! casse, huit au plus), shortcodes qui commencent par la requête d'abord puis
//! ceux qui la contiennent, insertion qui remplace la requête et replace le
//! curseur après le texte inséré. La liste se peint au-dessus de la zone de
//! saisie (Tauri : `bottom: 100%`, 320 px de haut, ligne active surlignée).
//!
//! L'envoi d'une mention n'est pas traité ici : le moteur construit
//! `formatted_body` (liens matrix.to) et `m.mentions` à partir du seul texte
//! (`src-tauri/sion-matrix/src/envoi.rs::mentions`, appelé par
//! `envoyer_texte_transaction`), exactement comme le `parseMentions` du client
//! Tauri. Insérer `@NomAffiché ` suffit donc : les deux clients produisent le
//! même événement.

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
    /// `@(\w*)` accepte la requête vide (le bouton « @ » ouvre la liste),
    /// `:(\w{2,})` exige deux caractères comme la regex du client Tauri.
    fn minimum(self) -> usize {
        match self {
            Self::Mention => 0,
            Self::Emoji => 2,
        }
    }
}

/// Requête en cours, telle que la détection l'a produite (minuscules).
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

/// État de la liste flottante. `query` survit à Échap : la liste reste fermée
/// tant que le texte ne change pas, puis la frappe suivante la rouvre, comme
/// la remise à zéro de `mentionQuery`/`emojiQuery` côté Tauri.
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

/// `@(\w*)$` sur le texte avant le curseur, sinon `:(\w{2,})$`.
/// `cursor` est un décalage d'octets (fin de sélection inclusive de l'Input).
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

/// `getRoomMembers` filtré : nom affiché **ou** identifiant contenant la
/// requête, sans casse, huit membres au plus, dans l'ordre du salon.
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

/// Catalogue GitHub des shortcodes, dans l'ordre d'`EMOJI_DATA` de
/// `src/utils/emojiData.ts` (même fichier source emojibase, même ordre), pour
/// que la liste propose exactement les mêmes entrées.
static SHORTCODES: std::sync::LazyLock<Vec<Shortcode>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/emoji-shortcodes.json"))
        .expect("catalogue de shortcodes intégré")
});

/// `startsWith` d'abord, puis `contains`, huit au plus.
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

/// Remplace la requête (`@mot` ou `:mot`) avant le curseur par `replacement`
/// et rend le nouveau texte avec la position du curseur après le remplacement.
/// Sans marqueur devant le mot, le texte est simplement inséré au curseur.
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

/// Position (ligne, colonne en caractères) attendue par
/// `InputState::set_cursor_position`.
pub(super) fn position(text: &str, cursor: usize) -> gpui_component::input::Position {
    let before = text.get(..cursor).unwrap_or(text);
    let line = before.matches('\n').count() as u32;
    let character = before.rsplit('\n').next().unwrap_or("").chars().count() as u32;
    gpui_component::input::Position::new(line, character)
}

impl SionApp {
    /// Recalcule la requête à chaque frame : le curseur bouge sans événement
    /// `Change` (flèches, clic) et le client Tauri réévalue aussi dans
    /// `handleChange`, appelé par `onSelect`. Quand le salon n'a pas encore ses
    /// membres, la requête de détails existante est relancée.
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
                if let Some(room) = room {
                    if !self.details.contains_key(&room)
                        && self.selecting_rooms.insert(room.clone())
                    {
                        self.backend.dispatch(Action::MemberDetails(room));
                    }
                }
                mentions(members, &query.text)
            }
            Kind::Emoji => emojis(&query.text),
        };
        self.autocomplete.index = 0;
        self.autocomplete.items = items;
        self.autocomplete.query = Some(query);
    }

    /// Touches de la liste, lues avant les raccourcis de l'Input (qui lie
    /// Entrée, Tab, haut/bas et Échap dans son contexte) : `intercept_keystrokes`
    /// les capture au niveau de l'application. Rend `true` quand la liste a
    /// consommé la touche.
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

    /// Insère l'entrée choisie à la place de la requête, sans envoyer.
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
        // La requête ne correspond plus au texte inséré : la prochaine frame
        // ferme la liste sans la rouvrir.
        self.autocomplete.close();
        self.composer.update(cx, |input, cx| {
            input.set_value(new_text.clone(), window, cx);
            input.set_cursor_position(position(&new_text, new_cursor), window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Liste flottante au-dessus de la zone de saisie. Peinte en `deferred`
    /// par `render_composer` : la carte de conversation est `overflow_hidden`,
    /// une liste simplement absolue y serait rognée.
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
                                .child(user_id.clone()),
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
        // Curseur au milieu : seul le texte avant le curseur compte.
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
        // « c » est dans « Camille », « Aperçu » (identifiant), Carla, Cécile,
        // Colin, Carlos et Chloé, mais pas dans Alex, Lou ni Sam.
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
        // Les shortcodes qui commencent par la requête passent devant.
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
