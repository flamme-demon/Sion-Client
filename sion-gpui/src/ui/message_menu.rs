use super::*;
use gpui_component::menu::{PopupMenu, PopupMenuItem};

/// Entrée du menu contextuel d'un message.
///
/// Les actions ordinaires passent par `UiAction` et `act`, comme avant. La
/// suppression n'est pas une action différée : elle ouvre une **seconde phase
/// du même menu**, à la même ancre, et rien n'est envoyé avant le clic de
/// confirmation (Tauri `Message.tsx:1000-1014`, `Message.test.tsx:201-215`).
#[derive(Clone)]
pub(super) enum MessageMenuEntry {
    Act(UiAction),
    Delete,
    ConfirmDelete,
    Cancel,
    Separator,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MessageMenuPhase {
    /// Menu complet : répondre, réagir, copier, épingler, modifier, supprimer.
    List,
    /// Même menu, même ancre : « Supprimer ce message ? » puis « Annuler ».
    ConfirmDelete,
}

/// Menu de message monté à la racine (comme `member_menu`) : son entité
/// `PopupMenu` survit aux repeints de la liste virtualisée et porte les deux
/// phases. `gpui-component` ferme inconditionnellement son menu après un clic
/// (`popup_menu.rs:730-755`), donc la phase de confirmation est une nouvelle
/// entité ancrée à la position mémorisée, pas un `keep_open` supposé.
pub(super) struct MessageMenu {
    /// Compte (utilisateur, appareil) au moment de l'armement : une
    /// connexion, une déconnexion ou un changement de compte désarment.
    account: (String, String),
    room: String,
    event: String,
    position: Point<Pixels>,
    entries: Vec<(String, MessageMenuEntry)>,
    phase: MessageMenuPhase,
    menu: Entity<PopupMenu>,
    _subscription: Subscription,
}

/// Refus opposé à une confirmation devenue invalide entre l'armement et le
/// clic final : aucun envoi n'a lieu, le menu est simplement consommé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DeleteRefusal {
    Account,
    Room,
    Missing,
    Target,
    Forbidden,
}

pub(super) struct DeleteTarget<'a> {
    pub event: &'a str,
    pub sender: &'a str,
}

/// Revalidation pure du triplet armé (compte, salon, message) et des droits au
/// clic final. Tauri ne garde pas de formulaire ouvert : la cible est relue au
/// moment d'agir, et un message disparu ou une permission perdue ne supprime
/// rien.
#[allow(clippy::too_many_arguments)]
pub(super) fn delete_revalidation(
    kept_account: (&str, &str),
    current_account: (&str, &str),
    kept_room: &str,
    active_room: Option<&str>,
    kept_event: &str,
    target: Option<DeleteTarget<'_>>,
    user: &str,
    powers: Option<(i64, i64)>,
) -> Result<(), DeleteRefusal> {
    if kept_account != current_account {
        return Err(DeleteRefusal::Account);
    }
    if active_room != Some(kept_room) {
        return Err(DeleteRefusal::Room);
    }
    let Some(target) = target else {
        return Err(DeleteRefusal::Missing);
    };
    if target.event != kept_event {
        return Err(DeleteRefusal::Target);
    }
    let own = !user.is_empty() && target.sender == user;
    let moderator = powers.is_some_and(|(mine, level)| mine >= level);
    if !own && !moderator {
        return Err(DeleteRefusal::Forbidden);
    }
    Ok(())
}

impl SionApp {
    /// Compte courant, identité des messages et des menus.
    fn message_menu_account(&self) -> (String, String) {
        self.compte()
            .map(|(utilisateur, appareil)| (utilisateur.to_owned(), appareil.to_owned()))
            .unwrap_or_default()
    }

    /// Droit de supprimer : auteur, ou modérateur au niveau de suppression du
    /// salon (`Message.tsx:878-880`). Utilisé pour construire l'entrée **et**
    /// pour revalider au clic final.
    fn can_delete_message(&self, room: &str, sender: &str) -> bool {
        (!self.user_id().is_empty() && sender == self.user_id())
            || self
                .details
                .get(room)
                .is_some_and(|details| details.moi >= details.niveau_suppression)
    }

    fn message_menu_entries(
        &self,
        message: &Message,
        image: Option<&sion_matrix::PieceJointe>,
    ) -> Vec<(String, MessageMenuEntry)> {
        let mut entries = Vec::new();
        // Pièce jointe sous le clic droit : image (ouvrir, copier,
        // enregistrer) ou fichier (enregistrer). « Enregistrer » range dans
        // le dossier des téléchargements, « Enregistrer sous… » demande où.
        if let Some(image) = image {
            if image.mime_type.starts_with("image/") {
                entries.push((
                    t("download.open").into(),
                    MessageMenuEntry::Act(UiAction::OpenChatImage(
                        message.event_id.clone(),
                        image.id.clone(),
                    )),
                ));
                entries.push((
                    t("chat.copyImage").into(),
                    MessageMenuEntry::Act(UiAction::CopyImage(image.url.clone())),
                ));
                entries.push((
                    t("chat.saveImage").into(),
                    MessageMenuEntry::Act(UiAction::Save(image.url.clone(), image.name.clone())),
                ));
            } else {
                entries.push((
                    t("gpui.downloads.save").into(),
                    MessageMenuEntry::Act(UiAction::Save(image.url.clone(), image.name.clone())),
                ));
            }
            entries.push((
                t("gpui.downloads.saveAs").into(),
                MessageMenuEntry::Act(UiAction::SaveAs(image.url.clone(), image.name.clone())),
            ));
            entries.push((String::new(), MessageMenuEntry::Separator));
        }
        entries.push((
            t("chat.reply").into(),
            MessageMenuEntry::Act(UiAction::Reply(message.event_id.clone())),
        ));
        entries.push((
            t("chat.react").into(),
            MessageMenuEntry::Act(UiAction::EmojiPicker(message.event_id.clone())),
        ));
        entries.push((
            t("gpui.ui.copy").into(),
            MessageMenuEntry::Act(UiAction::Copy(message.text.clone())),
        ));
        let room = self.preferences.active_room.clone().unwrap_or_default();
        if self.can_manage() {
            entries.push((String::new(), MessageMenuEntry::Separator));
            entries.push((
                t("chat.pinMessage").into(),
                MessageMenuEntry::Act(UiAction::Pin(message.event_id.clone())),
            ));
        }
        if message.sender_id == self.user_id() {
            entries.push((
                t("chat.editMessage").into(),
                MessageMenuEntry::Act(UiAction::Edit(message.event_id.clone())),
            ));
        }
        if self.can_delete_message(&room, &message.sender_id) {
            entries.push((String::new(), MessageMenuEntry::Separator));
            entries.push((t("chat.deleteMessage").into(), MessageMenuEntry::Delete));
        }
        entries
    }

    pub(super) fn open_message_menu(
        &mut self,
        message: &Message,
        image_menu: Rc<RefCell<Option<sion_matrix::PieceJointe>>>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // La cible média appartient au clic qui vient d'avoir lieu. La
        // consommer même quand un voile bloque le menu : sinon un clic suivant
        // sur le texte de la même ligne rouvrirait « Ouvrir l'image » pour une
        // pièce jointe qui n'a pas été cliquée.
        let image = image_menu.borrow_mut().take();
        if self.blocking_overlay() && self.preview_message(&message.event_id).is_none() {
            return;
        }
        let entries = self.message_menu_entries(message, image.as_ref());
        let menu = self.build_message_menu(&entries, window, cx);
        let subscription = cx.subscribe_in(
            &menu,
            window,
            |this, menu, _: &DismissEvent, window, cx| {
                this.message_menu_dismissed(menu.entity_id(), window, cx);
            },
        );
        menu.focus_handle(cx).focus(window, cx);
        self.message_menu = Some(MessageMenu {
            account: self.message_menu_account(),
            room: self.preferences.active_room.clone().unwrap_or_default(),
            event: message.event_id.clone(),
            position,
            entries,
            phase: MessageMenuPhase::List,
            menu,
            _subscription: subscription,
        });
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_message_menu_trace(MessageMenuPhase::List, image.as_ref(), position);
        }
        cx.notify();
    }

    fn build_message_menu(
        &self,
        entries: &[(String, MessageMenuEntry)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let owner = cx.entity().downgrade();
        let palette = self.palette;
        let bounds = self.module_bounds.clone();
        #[cfg(debug_assertions)]
        let trace = if self.preview_mode {
            Some(self.backend.directory.join("preview-layout.json"))
        } else {
            None
        };
        #[cfg(not(debug_assertions))]
        let trace: Option<std::path::PathBuf> = None;
        let entries = entries.to_vec();
        PopupMenu::build(window, cx, move |menu, _, _| {
            let mut menu = menu.min_w(px(230.)).max_w(px(340.));
            for (label, entry) in &entries {
                let label = label.clone();
                match entry {
                    MessageMenuEntry::Separator => menu = menu.separator(),
                    MessageMenuEntry::Act(action) => {
                        let owner = owner.clone();
                        let action = action.clone();
                        let icon = match action {
                            UiAction::Reply(_) => IconName::Reply,
                            UiAction::EmojiPicker(_) => IconName::Emoji,
                            UiAction::Copy(_) => IconName::Copy,
                            UiAction::Pin(_) => IconName::Pin,
                            UiAction::Edit(_) => IconName::Pencil,
                            UiAction::OpenChatImage(..) => IconName::Image,
                            UiAction::CopyImage(_) => IconName::Copy,
                            UiAction::Save(..) => IconName::Download,
                            UiAction::SaveAs(..) => IconName::Folder,
                            _ => IconName::Trash,
                        };
                        menu = menu.item(
                            PopupMenuItem::new(label)
                                .icon(icon)
                                .on_click(move |_, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.act(action.clone(), window, cx)
                                    });
                                }),
                        );
                    }
                    MessageMenuEntry::Delete => {
                        let owner = owner.clone();
                        let bounds = bounds.clone();
                        let trace = trace.clone();
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div().text_color(palette.error).child(label.clone()).child(
                                    desktop::bounds_probe(
                                        bounds.clone(),
                                        trace.clone(),
                                        "message-menu-delete".into(),
                                    ),
                                )
                            })
                            .icon(Icon::new(IconName::Trash).text_color(palette.error))
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.arm_message_delete(window, cx)
                                });
                            }),
                        );
                    }
                    MessageMenuEntry::ConfirmDelete => {
                        let owner = owner.clone();
                        let bounds = bounds.clone();
                        let trace = trace.clone();
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div().text_color(palette.error).child(label.clone()).child(
                                    desktop::bounds_probe(
                                        bounds.clone(),
                                        trace.clone(),
                                        "message-menu-confirm".into(),
                                    ),
                                )
                            })
                            .icon(Icon::new(IconName::Trash).text_color(palette.error))
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.confirm_message_delete(window, cx)
                                });
                            }),
                        );
                    }
                    MessageMenuEntry::Cancel => {
                        let owner = owner.clone();
                        let bounds = bounds.clone();
                        let trace = trace.clone();
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div().child(label.clone()).child(desktop::bounds_probe(
                                    bounds.clone(),
                                    trace.clone(),
                                    "message-menu-cancel".into(),
                                ))
                            })
                            .icon(IconName::X)
                            .on_click(move |_, window, cx| {
                                let _ = owner
                                    .update(cx, |this, cx| this.close_message_menu(window, cx));
                            }),
                        );
                    }
                }
            }
            menu
        })
    }

    /// Premier clic sur « Supprimer le message » : le menu reste ouvert et
    /// change de phase. Aucun `Action::Delete` n'est émis ici.
    pub(super) fn arm_message_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = &self.message_menu else {
            return;
        };
        if current.phase != MessageMenuPhase::List {
            return;
        }
        let entries = vec![
            (
                t("chat.deleteMessageConfirm").into(),
                MessageMenuEntry::ConfirmDelete,
            ),
            (t("auth.cancel").into(), MessageMenuEntry::Cancel),
        ];
        let menu = self.build_message_menu(&entries, window, cx);
        let subscription = cx.subscribe_in(
            &menu,
            window,
            |this, menu, _: &DismissEvent, window, cx| {
                this.message_menu_dismissed(menu.entity_id(), window, cx);
            },
        );
        menu.focus_handle(cx).focus(window, cx);
        #[cfg(debug_assertions)]
        let position = current.position;
        if let Some(state) = &mut self.message_menu {
            state.menu = menu;
            state._subscription = subscription;
            state.phase = MessageMenuPhase::ConfirmDelete;
            state.entries = entries;
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_message_menu_trace(MessageMenuPhase::ConfirmDelete, None, position);
            self.preview_message_delete_trace(
                json!({"kind":"arm","room":self.message_menu.as_ref().map(|m| m.room.clone()).unwrap_or_default(),
                       "event":self.message_menu.as_ref().map(|m| m.event.clone()).unwrap_or_default()}),
            );
        }
        cx.notify();
    }

    /// Clic final : relit la cible et les droits, puis envoie exactement une
    /// fois. La cible est consommée avant l'envoi : une seconde confirmation
    /// ne peut pas doubler la suppression.
    pub(super) fn confirm_message_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.message_menu.take() else {
            return;
        };
        self.after_message_menu_closed();
        self.focus.focus(window, cx);
        let account = self.message_menu_account();
        let powers = self
            .details
            .get(&menu.room)
            .map(|details| (details.moi, details.niveau_suppression));
        let target = self
            .active_messages()
            .iter()
            .find(|message| message.event_id == menu.event)
            .or_else(|| self.preview_message(&menu.event))
            .map(|message| DeleteTarget {
                event: message.event_id.as_str(),
                sender: message.sender_id.as_str(),
            });
        let result = delete_revalidation(
            (&menu.account.0, &menu.account.1),
            (&account.0, &account.1),
            &menu.room,
            self.preferences.active_room.as_deref(),
            &menu.event,
            target,
            self.user_id(),
            powers,
        );
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let kind = match result {
                Ok(()) => "dispatch",
                Err(_) => "refused",
            };
            self.preview_message_delete_trace(json!({
                "kind": kind,
                "reason": result.err().map(|reason| format!("{reason:?}")),
                "account": [menu.account.0, menu.account.1],
                "room": menu.room,
                "event": menu.event,
            }));
        }
        if result.is_ok() && !self.preview_mode {
            self.backend.dispatch(Action::Delete {
                room: menu.room,
                event: menu.event,
            });
        }
        cx.notify();
    }

    /// « Annuler », Échap ou clic hors du menu : rien n'est envoyé.
    pub(super) fn close_message_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.message_menu.take() else {
            return;
        };
        #[cfg(not(debug_assertions))]
        let _ = menu;
        #[cfg(debug_assertions)]
        if self.preview_mode && menu.phase == MessageMenuPhase::ConfirmDelete {
            self.preview_message_delete_trace(json!({
                "kind": "cancel", "room": menu.room, "event": menu.event,
            }));
        }
        self.after_message_menu_closed();
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Fermeture par le menu lui-même (Échap, clic à l'extérieur).
    fn message_menu_dismissed(
        &mut self,
        menu: EntityId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .message_menu
            .as_ref()
            .is_some_and(|state| state.menu.entity_id() == menu)
        {
            return;
        }
        let state = self.message_menu.take().unwrap();
        #[cfg(not(debug_assertions))]
        let _ = state;
        #[cfg(debug_assertions)]
        if self.preview_mode && state.phase == MessageMenuPhase::ConfirmDelete {
            self.preview_message_delete_trace(json!({
                "kind": "cancel", "room": state.room, "event": state.event,
            }));
        }
        self.after_message_menu_closed();
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn after_message_menu_closed(&self) {
        self.forget_preview_bounds("message-menu");
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = std::fs::remove_file(
                self.backend
                    .directory
                    .join("preview-message-menu-phase.json"),
            );
        }
    }

    /// Même règle que le chemin existant : derrière une modale, seul le menu
    /// du message de l'aperçu d'épinglé reste disponible.
    fn message_menu_stale(&self, state: &MessageMenu) -> bool {
        let account = self.message_menu_account();
        account != state.account
            || (self.blocking_overlay() && self.preview_message(&state.event).is_none())
    }

    #[cfg(debug_assertions)]
    fn preview_message_menu_trace(
        &self,
        phase: MessageMenuPhase,
        image: Option<&sion_matrix::PieceJointe>,
        position: Point<Pixels>,
    ) {
        let Some(state) = &self.message_menu else {
            return;
        };
        let labels: Vec<&String> = state
            .entries
            .iter()
            .filter_map(|(label, entry)| match entry {
                // Les séparateurs ne sont pas des entrées ; les trois actions
                // média restent dans `labels` pour que le harnais vérifie leur
                // ordre Tauri : Ouvrir, Copier l'image, Enregistrer l'image.
                MessageMenuEntry::Separator => None,
                _ => Some(label),
            })
            .collect();
        let directory = &self.backend.directory;
        let _ = std::fs::write(directory.join("preview-chat-menu-opened"), "message");
        if phase == MessageMenuPhase::List {
            let _ = std::fs::write(
                directory.join("preview-message-menu.json"),
                json!({
                    "event": state.event,
                    "image": image.map(|image| image.id.clone()),
                    "labels": labels,
                    "delete_color": self.palette.error,
                })
                .to_string(),
            );
        }
        let _ = std::fs::write(
            directory.join("preview-message-menu-phase.json"),
            json!({
                "phase": if phase == MessageMenuPhase::List { 1 } else { 2 },
                "event": state.event,
                "labels": labels,
                "position": [f32::from(position.x), f32::from(position.y)],
                "active_room": self.preferences.active_room,
                "power": self.details.get(&state.room).map(|details| json!({
                    "moi": details.moi,
                    "etat": details.niveau_etat,
                    "suppression": details.niveau_suppression,
                })),
            })
            .to_string(),
        );
    }

    #[cfg(debug_assertions)]
    fn preview_message_delete_trace(&self, entry: Value) {
        use std::io::Write as _;
        if !self.preview_mode {
            return;
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.backend.directory.join("preview-message-delete.jsonl"))
        {
            let _ = writeln!(file, "{entry}");
        }
    }

    pub(super) fn render_message_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self
            .message_menu
            .as_ref()
            .is_some_and(|state| self.message_menu_stale(state))
        {
            self.message_menu = None;
            self.after_message_menu_closed();
        }
        let Some(state) = &self.message_menu else {
            return div().into_any_element();
        };
        let menu = state.menu.clone();
        let position = state.position;
        if !menu.focus_handle(cx).contains_focused(window, cx) {
            menu.focus_handle(cx).focus(window, cx);
        }
        let viewport = window.viewport_size();
        deferred(
            anchored().child(
                div()
                    .w(viewport.width)
                    .h(viewport.height)
                    .occlude()
                    .child(
                        anchored()
                            .position(position)
                            .anchor(Anchor::TopLeft)
                            .snap_to_window_with_margin(px(8.))
                            .child(
                                div()
                                    .relative()
                                    .child(menu)
                                    .child(self.record_bounds("message-menu")),
                            ),
                    ),
            ),
        )
        .with_priority(1)
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{delete_revalidation, DeleteRefusal, DeleteTarget};

    fn target<'a>(event: &'a str, sender: &'a str) -> Option<DeleteTarget<'a>> {
        Some(DeleteTarget { event, sender })
    }

    #[test]
    fn la_meme_cible_et_les_memes_droits_autorisent_la_suppression() {
        assert_eq!(
            delete_revalidation(
                ("@apercu:sion.test", "APERCU"),
                ("@apercu:sion.test", "APERCU"),
                "!salon:sion.test",
                Some("!salon:sion.test"),
                "$message",
                target("$message", "@apercu:sion.test"),
                "@apercu:sion.test",
                Some((0, 50)),
            ),
            Ok(())
        );
    }

    #[test]
    fn un_changement_de_compte_desarme_la_confirmation() {
        assert_eq!(
            delete_revalidation(
                ("@apercu:sion.test", "APERCU"),
                ("@autre:sion.test", "APERCU"),
                "!salon:sion.test",
                Some("!salon:sion.test"),
                "$message",
                target("$message", "@apercu:sion.test"),
                "@autre:sion.test",
                Some((100, 50)),
            ),
            Err(DeleteRefusal::Account)
        );
    }

    #[test]
    fn un_changement_de_salon_desarme_la_confirmation() {
        assert_eq!(
            delete_revalidation(
                ("@apercu:sion.test", "APERCU"),
                ("@apercu:sion.test", "APERCU"),
                "!salon:sion.test",
                Some("!autre:sion.test"),
                "$message",
                target("$message", "@apercu:sion.test"),
                "@apercu:sion.test",
                Some((100, 50)),
            ),
            Err(DeleteRefusal::Room)
        );
    }

    #[test]
    fn un_message_disparu_ne_supprime_rien() {
        assert_eq!(
            delete_revalidation(
                ("@apercu:sion.test", "APERCU"),
                ("@apercu:sion.test", "APERCU"),
                "!salon:sion.test",
                Some("!salon:sion.test"),
                "$message",
                None,
                "@apercu:sion.test",
                Some((100, 50)),
            ),
            Err(DeleteRefusal::Missing)
        );
    }

    #[test]
    fn une_cible_differente_n_est_pas_supprimee() {
        assert_eq!(
            delete_revalidation(
                ("@apercu:sion.test", "APERCU"),
                ("@apercu:sion.test", "APERCU"),
                "!salon:sion.test",
                Some("!salon:sion.test"),
                "$message",
                target("$autre", "@apercu:sion.test"),
                "@apercu:sion.test",
                Some((100, 50)),
            ),
            Err(DeleteRefusal::Target)
        );
    }

    #[test]
    fn un_tiers_sans_droit_est_refuse() {
        assert_eq!(
            delete_revalidation(
                ("@apercu:sion.test", "APERCU"),
                ("@apercu:sion.test", "APERCU"),
                "!salon:sion.test",
                Some("!salon:sion.test"),
                "$message",
                target("$message", "@camille:sion.test"),
                "@apercu:sion.test",
                Some((0, 50)),
            ),
            Err(DeleteRefusal::Forbidden)
        );
    }

    #[test]
    fn un_moderateur_garde_le_droit_de_supprimer_un_tiers() {
        assert_eq!(
            delete_revalidation(
                ("@apercu:sion.test", "APERCU"),
                ("@apercu:sion.test", "APERCU"),
                "!salon:sion.test",
                Some("!salon:sion.test"),
                "$message",
                target("$message", "@camille:sion.test"),
                "@apercu:sion.test",
                Some((50, 50)),
            ),
            Ok(())
        );
    }
}
