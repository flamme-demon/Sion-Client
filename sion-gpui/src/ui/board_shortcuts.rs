//! Raccourcis des sons et des mèmes, et touches qui coupent les boards.
//!
//! Clic droit sur une carte → « Attribuer un raccourci… » : une fenêtre capte
//! la combinaison et la vérifie aussitôt. Touche simple, raccourci de
//! l'application, touche de la voix ou d'une bascule : refusée. Déjà prise
//! par un autre son ou mème : « Remplacer » la lui retire. Les raccourcis
//! suivent Muet et Sourdine : globaux quand le système les accepte
//! (`shortcuts.rs`), sinon captés par la fenêtre.
//!
//! Couper une board d'une touche coupe l'envoi et la réception, comme son
//! interrupteur ; le son de Muet ou de Rétablir le confirme, car Sion peut
//! être en arrière-plan.

use super::*;
use super::settings_kit::KitButton;
use crate::config::BoardShortcut;

/// Raccourcis de la fenêtre (`ctrl-q` quitter, `ctrl-b` colonne, `ctrl-k`
/// recherche, `ctrl-,` paramètres) : jamais donnés à un son.
pub(super) const RESERVED: [&str; 4] = ["ctrl-q", "ctrl-b", "ctrl-k", "ctrl-,"];

/// Pourquoi une combinaison captée ne peut pas être enregistrée telle quelle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Issue {
    /// Touche simple : bloquerait la saisie de texte partout.
    Bare,
    /// Raccourci de l'application.
    Reserved,
    /// Touche de la voix ou d'une bascule de board (nom affiché).
    Fixed(String),
    /// Déjà prise par un autre son ou mème (son nom) : remplaçable.
    Taken(String),
}

/// Fenêtre de capture ouverte pour un son ou un mème.
#[derive(Clone, Debug)]
pub(super) struct Capture {
    pub meme: bool,
    pub id: String,
    pub label: String,
    /// Combinaison captée, format `gpui::Keystroke`.
    pub key: Option<String>,
    pub issue: Option<Issue>,
}

impl Capture {
    /// « Enregistrer » ou « Remplacer » possible.
    pub(super) fn savable(&self) -> bool {
        self.key.is_some() && matches!(self.issue, None | Some(Issue::Taken(_)))
    }
}

/// Nom d'une entrée, ou « Son » / « Mème » sans nom connu.
pub(super) fn entry_name(entry: &BoardShortcut) -> String {
    if entry.label.trim().is_empty() {
        t(if entry.meme {
            "gpui.boardShortcuts.unnamedMeme"
        } else {
            "gpui.boardShortcuts.unnamedSound"
        })
        .to_owned()
    } else {
        entry.label.clone()
    }
}

/// Touches fixes (voix et bascules), avec leur nom, pour les conflits.
fn fixed(preferences: &Preferences) -> [(&'static str, &str, &'static str); 5] {
    [
        ("mute", preferences.mute_shortcut.as_str(), "settings.muteShortcut"),
        ("deafen", preferences.deafen_shortcut.as_str(), "settings.deafenShortcut"),
        ("push", preferences.push_shortcut.as_str(), "gpui.ui.push_to_talk"),
        (
            "toggle-sound",
            preferences.soundboard_shortcut.as_str(),
            "gpui.boardShortcuts.toggleSoundboard",
        ),
        (
            "toggle-meme",
            preferences.memeboard_shortcut.as_str(),
            "gpui.boardShortcuts.toggleMemeboard",
        ),
    ]
}

/// Vérifie la combinaison captée pour le son ou le mème `(meme, id)`.
pub(super) fn check(
    preferences: &Preferences,
    key: &gpui::Keystroke,
    value: &str,
    meme: bool,
    id: &str,
) -> Option<Issue> {
    if !crate::shortcuts::global_combo(key) {
        return Some(Issue::Bare);
    }
    if RESERVED.contains(&value) {
        return Some(Issue::Reserved);
    }
    if let Some((_, _, label)) = fixed(preferences)
        .into_iter()
        .find(|(_, combo, _)| crate::shortcuts::matches(key, combo))
    {
        return Some(Issue::Fixed(t(label).to_owned()));
    }
    preferences
        .board_shortcuts
        .iter()
        .find(|entry| {
            !(entry.meme == meme && entry.id == id) && crate::shortcuts::matches(key, &entry.key)
        })
        .map(|entry| Issue::Taken(entry_name(entry)))
}

/// Une touche fixe (`kind` : voix ou bascule) entrerait en conflit avec une
/// autre touche fixe ou avec un son ou un mème.
pub(super) fn fixed_conflict(preferences: &Preferences, key: &gpui::Keystroke, kind: &str) -> bool {
    fixed(preferences)
        .into_iter()
        .any(|(other, combo, _)| other != kind && crate::shortcuts::matches(key, combo))
        || preferences
            .board_shortcuts
            .iter()
            .any(|entry| crate::shortcuts::matches(key, &entry.key))
}

/// Ajoute ou remplace le raccourci de `(meme, id)` ; la même combinaison est
/// retirée à tout autre son ou mème.
pub(super) fn assign(list: &mut Vec<BoardShortcut>, meme: bool, id: &str, label: &str, key: &str) {
    let parsed = crate::shortcuts::parse(key);
    list.retain(|entry| {
        !(entry.meme == meme && entry.id == id)
            && !parsed
                .as_ref()
                .is_some_and(|parsed| crate::shortcuts::matches(parsed, &entry.key))
    });
    list.push(BoardShortcut {
        id: id.to_owned(),
        meme,
        key: key.to_owned(),
        label: label.to_owned(),
    });
}

impl SionApp {
    /// Raccourci du son ou du mème, s'il en a un.
    pub(super) fn board_shortcut(&self, meme: bool, id: &str) -> Option<&BoardShortcut> {
        self.preferences
            .board_shortcuts
            .iter()
            .find(|entry| entry.meme == meme && entry.id == id)
    }

    /// Enregistre les préférences et réinstalle les raccourcis globaux.
    pub(super) fn apply_shortcuts(&mut self) {
        self.persist();
        if !self.preview_mode {
            self.backend
                .dispatch(Action::Shortcuts(self.preferences.clone()));
        }
    }

    pub(super) fn open_board_shortcut(
        &mut self,
        meme: bool,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = if meme {
            self.memes
                .iter()
                .find(|entry| entry.event_id == id)
                .map(|entry| entry.label.clone())
        } else {
            self.sounds
                .iter()
                .find(|entry| entry.event_id == id)
                .map(|entry| entry.label.clone())
        }
        .or_else(|| self.board_shortcut(meme, &id).map(|entry| entry.label.clone()))
        .unwrap_or_default();
        self.recording_shortcut = None;
        self.board_shortcut_capture = Some(Capture {
            meme,
            id,
            label,
            key: None,
            issue: None,
        });
        // La capture passe par `capture_key_down` de la racine.
        self.focus.focus(window, cx);
    }

    pub(super) fn clear_board_shortcut(&mut self, meme: bool, id: &str) {
        let before = self.preferences.board_shortcuts.len();
        self.preferences
            .board_shortcuts
            .retain(|entry| !(entry.meme == meme && entry.id == id));
        if self.preferences.board_shortcuts.len() != before {
            self.apply_shortcuts();
        }
    }

    pub(super) fn save_board_shortcut(&mut self) {
        let Some(capture) = self.board_shortcut_capture.take() else {
            return;
        };
        if !capture.savable() {
            self.board_shortcut_capture = Some(capture);
            return;
        }
        let key = capture.key.clone().unwrap_or_default();
        assign(
            &mut self.preferences.board_shortcuts,
            capture.meme,
            &capture.id,
            &capture.label,
            &key,
        );
        self.apply_shortcuts();
    }

    /// Échap pendant une capture (son, mème, voix ou bascule) : la liaison
    /// `CloseOverlay` passe avant `capture_key_down`, elle annule donc la
    /// capture ici au lieu de fermer la fenêtre en dessous.
    pub(super) fn cancel_key_capture(&mut self) -> bool {
        if self.board_shortcut_capture.take().is_some() {
            return true;
        }
        self.recording_shortcut.take().is_some()
    }

    /// Ctrl+B, Ctrl+, ou Ctrl+K pendant une capture : ces liaisons passent
    /// avant `capture_key_down` ; la capture les refuse au lieu d'ouvrir la
    /// colonne, les paramètres ou la recherche. Rend `true` si consommé.
    pub(super) fn capture_reserved(&mut self, value: &str, cx: &mut Context<Self>) -> bool {
        if let Some(capture) = self.board_shortcut_capture.as_mut() {
            capture.key = Some(value.to_owned());
            capture.issue = Some(Issue::Reserved);
            cx.notify();
            return true;
        }
        if self.recording_shortcut.is_some() {
            self.set_error(t("gpui.ui.this_combination_is_already_in_use_choose_another_key").into());
            cx.notify();
            return true;
        }
        false
    }

    /// Touche reçue pendant la capture. Rend `true` quand elle est consommée.
    pub(super) fn capture_board_key(&mut self, key: &gpui::Keystroke, os: gpui::OperatingSystem) -> bool {
        let Some(capture) = self.board_shortcut_capture.as_mut() else {
            return false;
        };
        if matches!(
            key.key.as_str(),
            "control" | "ctrl" | "alt" | "shift" | "super" | "cmd" | "meta" | "fn" | "altgr" | ""
        ) {
            return true;
        }
        if key.key == "escape" && !key.modifiers.modified() {
            self.board_shortcut_capture = None;
            return true;
        }
        let value = key.unparse(os);
        capture.issue = check(&self.preferences, key, &value, capture.meme, &capture.id);
        capture.key = Some(value);
        true
    }

    /// Action d'un son, d'un mème ou d'une bascule pour cette touche, quand
    /// la fenêtre capte elle-même les raccourcis.
    pub(super) fn window_board_shortcut(&self, key: &gpui::Keystroke) -> Option<String> {
        if crate::shortcuts::matches(key, &self.preferences.soundboard_shortcut) {
            return Some(crate::shortcuts::TOGGLE_SOUNDBOARD.into());
        }
        if crate::shortcuts::matches(key, &self.preferences.memeboard_shortcut) {
            return Some(crate::shortcuts::TOGGLE_MEMEBOARD.into());
        }
        self.preferences
            .board_shortcuts
            .iter()
            .find(|entry| crate::shortcuts::matches(key, &entry.key))
            .map(|entry| crate::shortcuts::board_action(entry.meme, &entry.id))
    }

    /// Exécute l'action d'un raccourci de board. Rend `false` si ce n'en est
    /// pas une.
    pub(super) fn run_board_shortcut(
        &mut self,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_board_shortcut_log.push(action.to_owned());
        }
        let toggle = match action {
            crate::shortcuts::TOGGLE_SOUNDBOARD => Some(false),
            crate::shortcuts::TOGGLE_MEMEBOARD => Some(true),
            _ => None,
        };
        if let Some(meme) = toggle {
            self.act(UiAction::BoardEnabled(meme), window, cx);
            let enabled = if meme {
                self.preferences.memeboard_enabled
            } else {
                self.preferences.soundboard_enabled
            };
            let cue = if enabled {
                crate::cues::Cue::Unmute
            } else {
                crate::cues::Cue::Mute
            };
            // L'aperçu (harnais sous Xvfb) joue sur la vraie sortie audio de
            // la session : le signal y est seulement consigné.
            #[cfg(debug_assertions)]
            if self.preview_mode {
                self.preview_board_shortcut_log
                    .push(format!("cue:{}", if enabled { "unmute" } else { "mute" }));
            }
            #[cfg(feature = "native-voice")]
            if !self.preview_mode {
                self.backend.voice.play_cue(cue);
            }
            #[cfg(not(feature = "native-voice"))]
            let _ = cue;
            let key = match (meme, enabled) {
                (false, true) => "gpui.boardShortcuts.soundboardOn",
                (false, false) => "gpui.boardShortcuts.soundboardOff",
                (true, true) => "gpui.boardShortcuts.memeboardOn",
                (true, false) => "gpui.boardShortcuts.memeboardOff",
            };
            self.notice = Some((t(key).into(), Instant::now()));
            cx.notify();
            return true;
        }
        let Some((meme, id)) = crate::shortcuts::board_target(action) else {
            return false;
        };
        // Aperçu : l'action est consignée plus haut, aucun son n'est lancé
        // (le harnais tourne sur la sortie audio de la session).
        if self.preview_mode {
            cx.notify();
            return true;
        }
        let id = id.to_owned();
        self.act(
            if meme {
                UiAction::Meme(id)
            } else {
                UiAction::Sound(id)
            },
            window,
            cx,
        );
        true
    }

    /// Noms à jour pour les raccourcis (portail, Paramètres) quand une board
    /// est relue ; retire celui d'une entrée qu'on vient de supprimer.
    pub(super) fn refresh_board_shortcuts(&mut self) {
        let mut changed = false;
        // Seulement la board où la suppression a été demandée : ailleurs,
        // l'absence de l'entrée ne dit rien.
        if let Some((_, deleted)) = self
            .board_delete_pending
            .clone()
            .filter(|(board, _)| *board == self.board)
        {
            let still_there = self.sounds.iter().any(|entry| entry.event_id == deleted)
                || self.memes.iter().any(|entry| entry.event_id == deleted);
            if !still_there {
                self.board_delete_pending = None;
                let before = self.preferences.board_shortcuts.len();
                self.preferences
                    .board_shortcuts
                    .retain(|entry| entry.id != deleted);
                if self.preferences.board_shortcuts.len() != before {
                    self.apply_shortcuts();
                    return;
                }
            }
        }
        for entry in &mut self.preferences.board_shortcuts {
            let label = if entry.meme {
                self.memes
                    .iter()
                    .find(|candidate| candidate.event_id == entry.id)
                    .map(|candidate| &candidate.label)
            } else {
                self.sounds
                    .iter()
                    .find(|candidate| candidate.event_id == entry.id)
                    .map(|candidate| &candidate.label)
            };
            if let Some(label) = label.filter(|label| **label != entry.label) {
                entry.label = label.clone();
                changed = true;
            }
        }
        // Les noms servent au prochain enregistrement auprès du système : pas
        // de réinstallation (le bureau pourrait redemander sa confirmation).
        if changed {
            self.persist();
        }
    }

    /// Petite touche affichée sur une carte ou dans une liste.
    pub(super) fn keycap(&self, key: &str, small: bool) -> Div {
        let p = self.palette;
        div()
            .flex_shrink_0()
            .px(px(if small { 5. } else { 7. }))
            .py(px(1.))
            .rounded(px(5.))
            .bg(p.highest)
            .border_1()
            .border_b_2()
            .border_color(p.outline_variant)
            .text_size(px(if small { 10. } else { 11. }))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.text)
            .whitespace_nowrap()
            .child(crate::shortcuts::display(key))
    }

    pub(super) fn render_board_shortcut_dialog(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(capture) = self.board_shortcut_capture.clone() else {
            self.forget_preview_bounds("board-shortcut-");
            return div().into_any_element();
        };
        let p = self.palette;
        let title = t_args(
            if capture.meme {
                "gpui.boardShortcuts.titleMeme"
            } else {
                "gpui.boardShortcuts.titleSound"
            },
            &[(
                "name",
                if capture.label.is_empty() {
                    t(if capture.meme {
                        "gpui.boardShortcuts.unnamedMeme"
                    } else {
                        "gpui.boardShortcuts.unnamedSound"
                    })
                    .to_owned()
                } else {
                    capture.label.clone()
                },
            )],
        );
        let (border, state) = match (&capture.key, &capture.issue) {
            (None, _) => (p.outline, "waiting"),
            (Some(_), None) => (p.green, "free"),
            (Some(_), Some(Issue::Taken(_))) => (p.orange, "taken"),
            (Some(_), Some(_)) => (p.error, "refused"),
        };
        let field = match &capture.key {
            None => div()
                .text_size(px(14.))
                .text_color(p.muted)
                .child(t("gpui.boardShortcuts.pressKey")),
            Some(key) => {
                let mut keys = div().flex().items_center().gap(px(8.));
                for (index, part) in crate::shortcuts::display(key).split('+').enumerate() {
                    if index > 0 {
                        keys = keys.child(div().text_color(p.outline).child("+"));
                    }
                    keys = keys.child(
                        div()
                            .min_w(px(40.))
                            .h(px(38.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .bg(p.highest)
                            .border_1()
                            .border_b_2()
                            .border_color(p.outline_variant)
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(part.to_owned()),
                    );
                }
                keys
            }
        };
        let message: String = match (&capture.key, &capture.issue) {
            (None, _) => t("gpui.boardShortcuts.hint").into(),
            (Some(_), None) => t(if self.preferences.global_shortcuts {
                "gpui.boardShortcuts.freeGlobal"
            } else {
                "gpui.boardShortcuts.freeWindow"
            })
            .into(),
            (Some(key), Some(Issue::Taken(name))) => t_args(
                "gpui.boardShortcuts.taken",
                &[
                    ("combo", crate::shortcuts::display(key)),
                    ("name", name.clone()),
                ],
            ),
            (Some(_), Some(Issue::Bare)) => t("gpui.boardShortcuts.bare").into(),
            (Some(_), Some(Issue::Reserved)) => t("gpui.boardShortcuts.reserved").into(),
            (Some(key), Some(Issue::Fixed(name))) => t_args(
                "gpui.boardShortcuts.fixed",
                &[
                    ("combo", crate::shortcuts::display(key)),
                    ("name", name.clone()),
                ],
            ),
        };
        let message_color = match state {
            "free" => p.green,
            "taken" => p.orange,
            "refused" => p.error,
            _ => p.muted,
        };
        let mut buttons = div().flex().items_center().gap(px(8.));
        if capture.key.is_some() {
            buttons = buttons.child(self.kit_button(
                "board-shortcut-retry",
                t("gpui.boardShortcuts.retry"),
                UiAction::BoardShortcutRetry,
                KitButton::Ghost,
                true,
                cx,
            ));
        }
        if self.board_shortcut(capture.meme, &capture.id).is_some() {
            buttons = buttons.child(self.kit_button(
                "board-shortcut-clear",
                t("gpui.boardShortcuts.remove"),
                UiAction::BoardShortcutClear(capture.meme, capture.id.clone()),
                KitButton::Danger,
                true,
                cx,
            ));
        }
        buttons = buttons.child(div().flex_1()).child(self.kit_button(
            "board-shortcut-cancel",
            t("gpui.boardShortcuts.cancel"),
            UiAction::BoardShortcutCancel,
            KitButton::Ghost,
            true,
            cx,
        ));
        if capture.key.is_some() {
            buttons = buttons.child(self.kit_button(
                "board-shortcut-save",
                t(if matches!(capture.issue, Some(Issue::Taken(_))) {
                    "gpui.boardShortcuts.replace"
                } else {
                    "gpui.boardShortcuts.save"
                }),
                UiAction::BoardShortcutSave,
                KitButton::Accent,
                capture.savable(),
                cx,
            ));
        }
        let dialog = div()
            .id("board-shortcut-dialog")
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(px(480.))
            .max_w(relative(0.92))
            .p(px(20.))
            .rounded(px(16.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(title),
            )
            .child(
                div()
                    .relative()
                    .h(px(68.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(12.))
                    .bg(p.lowest)
                    .border_1()
                    .border_color(border)
                    .child(field)
                    .child(self.record_bounds(&format!("board-shortcut-state-{state}"))),
            )
            .child(
                div()
                    .min_h(px(34.))
                    .text_size(px(12.))
                    .line_height(relative(1.4))
                    .text_color(message_color)
                    .child(message),
            )
            .child(buttons)
            .child(self.record_bounds("board-shortcut-dialog"));
        for other in ["waiting", "free", "taken", "refused"] {
            if other != state {
                self.forget_preview_bounds(&format!("board-shortcut-state-{other}"));
            }
        }
        if capture.key.is_none() {
            self.forget_preview_bounds("board-shortcut-retry");
            self.forget_preview_bounds("board-shortcut-save");
        }
        self.modal_backdrop(
            "board-shortcut-backdrop",
            rgba(0x000000aa),
            Some(|this, _, _| this.board_shortcut_capture = None),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .child(dialog)
        .into_any_element()
    }

    /// Paramètres → Raccourcis : la liste des sons et des mèmes.
    pub(super) fn render_board_shortcut_list(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut rows = Vec::new();
        for entry in &self.preferences.board_shortcuts {
            let action = crate::shortcuts::board_action(entry.meme, &entry.id);
            let refused = self.refused_shortcuts.contains(&action);
            let board = t(if entry.meme {
                "gpui.boardShortcuts.meme"
            } else {
                "gpui.boardShortcuts.sound"
            });
            let hint: SharedString = if refused {
                t_args("gpui.boardShortcuts.refusedBySystem", &[("board", board.into())]).into()
            } else {
                board.into()
            };
            let key = format!("{}-{}", if entry.meme { "meme" } else { "sound" }, entry.id);
            rows.push(
                self.kit_row(
                    if entry.meme {
                        IconName::Memeboard
                    } else {
                        IconName::Soundboard
                    },
                    entry_name(entry),
                    Some(hint),
                    Some(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(
                                self.kit_key(
                                    &format!("settings-board-key-{key}"),
                                    crate::shortcuts::display(&entry.key),
                                    false,
                                    UiAction::BoardShortcutOpen(entry.meme, entry.id.clone()),
                                    cx,
                                )
                                .when(refused, |d| d.border_color(p.orange)),
                            )
                            .child(self.kit_icon_button(
                                format!("settings-board-remove-{key}"),
                                IconName::X,
                                UiAction::BoardShortcutClear(entry.meme, entry.id.clone()),
                                Some("gpui.boardShortcuts.remove"),
                                cx,
                            ))
                            .into_any_element(),
                    ),
                )
                .into_any_element(),
            );
        }
        // Géométrie d'aperçu : une ligne retirée ne laisse pas ses sondes.
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let current: Vec<String> = self
                .preferences
                .board_shortcuts
                .iter()
                .map(|entry| format!("{}-{}", if entry.meme { "meme" } else { "sound" }, entry.id))
                .collect();
            let stale: Vec<String> = self
                .module_bounds
                .borrow()
                .keys()
                .filter(|key| {
                    ["settings-board-key-", "settings-board-remove-"]
                        .iter()
                        .find_map(|prefix| key.strip_prefix(prefix))
                        .is_some_and(|row| !current.iter().any(|known| known == row))
                })
                .cloned()
                .collect();
            for key in stale {
                self.forget_preview_bounds(&key);
            }
        }
        let mut section = self.kit_section(Some(t("gpui.boardShortcuts.section")));
        if !rows.is_empty() {
            section = section.child(self.kit_group("settings-board-shortcuts-card", rows));
        }
        section.child(self.kit_note(t("gpui.boardShortcuts.listHint")))
    }
}

#[cfg(test)]
mod tests {
    use super::{assign, check, fixed_conflict, Issue};
    use crate::config::{BoardShortcut, Preferences};

    fn key(value: &str) -> gpui::Keystroke {
        crate::shortcuts::parse(value).expect("combinaison")
    }

    fn entry(id: &str, meme: bool, combo: &str, label: &str) -> BoardShortcut {
        BoardShortcut {
            id: id.into(),
            meme,
            key: combo.into(),
            label: label.into(),
        }
    }

    #[test]
    fn touche_simple_refusee_touche_de_fonction_acceptee() {
        let preferences = Preferences::default();
        assert_eq!(check(&preferences, &key("a"), "a", false, "$s"), Some(Issue::Bare));
        assert_eq!(check(&preferences, &key("shift-a"), "shift-a", false, "$s"), Some(Issue::Bare));
        assert_eq!(check(&preferences, &key("f6"), "f6", false, "$s"), None);
        assert_eq!(check(&preferences, &key("ctrl-2"), "ctrl-2", false, "$s"), None);
    }

    #[test]
    fn voix_bascules_et_application_refusees() {
        let mut preferences = Preferences::default();
        preferences.memeboard_shortcut = "ctrl-f7".into();
        assert!(matches!(check(&preferences, &key("f9"), "f9", false, "$s"), Some(Issue::Fixed(_))));
        assert!(matches!(
            check(&preferences, &key("ctrl-f7"), "ctrl-f7", false, "$s"),
            Some(Issue::Fixed(_))
        ));
        assert_eq!(check(&preferences, &key("ctrl-k"), "ctrl-k", false, "$s"), Some(Issue::Reserved));
    }

    #[test]
    fn conflit_avec_un_autre_son_ou_meme_remplacable() {
        let mut preferences = Preferences::default();
        preferences.board_shortcuts = vec![entry("$a", false, "ctrl-1", "Applaudissements")];
        assert_eq!(
            check(&preferences, &key("ctrl-1"), "ctrl-1", true, "$m"),
            Some(Issue::Taken("Applaudissements".into()))
        );
        // Sa propre touche n'est pas un conflit.
        assert_eq!(check(&preferences, &key("ctrl-1"), "ctrl-1", false, "$a"), None);
    }

    #[test]
    fn remplacer_retire_la_touche_a_l_autre_entree() {
        let mut list = vec![
            entry("$a", false, "ctrl-1", "A"),
            entry("$b", false, "ctrl-2", "B"),
        ];
        assign(&mut list, true, "$m", "M", "ctrl-1");
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|e| e.id != "$a"));
        assign(&mut list, false, "$b", "B", "f6");
        assert_eq!(list.iter().filter(|e| e.id == "$b").count(), 1);
        assert_eq!(list.iter().find(|e| e.id == "$b").unwrap().key, "f6");
    }

    #[test]
    fn une_touche_fixe_ne_prend_pas_celle_d_un_son() {
        let mut preferences = Preferences::default();
        preferences.board_shortcuts = vec![entry("$a", false, "ctrl-1", "A")];
        assert!(fixed_conflict(&preferences, &key("ctrl-1"), "toggle-sound"));
        assert!(fixed_conflict(&preferences, &key("f8"), "toggle-sound"));
        assert!(!fixed_conflict(&preferences, &key("f8"), "mute"));
        assert!(!fixed_conflict(&preferences, &key("ctrl-f7"), "toggle-sound"));
    }
}
