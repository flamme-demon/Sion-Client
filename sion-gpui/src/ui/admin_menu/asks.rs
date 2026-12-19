//! Demandes d'invitation (voir `sion_matrix` › `demandes`).
//!
//! - **Membre** : dans la fenêtre « Inviter » d'un espace, « Pas encore de
//!   compte ? » envoie une demande aux contacts admin que publie le serveur.
//!   Le lien revient dans la même fenêtre, avec QR code, copie et mail.
//! - **Admin du serveur** : la même fenêtre crée le lien directement ; les
//!   demandes des membres s'affichent dans Administration › Inscriptions,
//!   où « Créer le lien » répond en un clic (ou « Refuser », avec un mot).
//!
//! Le lien porte l'espace : la validation du compte propose cet espace, et
//! le Sion de la personne invitée le rejoint une fois son compte validé.
use super::invite::{open_invite_mail, own_server, InviteState, InviteTarget};
use super::*;
use crate::ui::settings_kit::KitButton;
use std::sync::Arc;

#[derive(Default)]
pub(in crate::ui) struct AskState {
    /// Dernière lecture : `{ requests, contacts }`.
    data: Option<Value>,
    loading: bool,
    error: Option<String>,
    /// Demande en cours de traitement (token, puis réponse).
    busy: Option<String>,
    /// Dernier échec de traitement : demande et message.
    failed: Option<(String, String)>,
    /// Demande dont le refus attend confirmation, et le mot facultatif.
    refusing: Option<String>,
    refuse_note: Option<Entity<InputState>>,
    /// Fenêtre d'un espace, côté admin : lien créé pour cet espace.
    pub(super) space: InviteState,
    space_for: String,
    /// Fenêtre d'un espace, côté membre : mot joint à la demande.
    note: Option<Entity<InputState>>,
    sending: bool,
    send_error: Option<String>,
    /// Lien revenu pour l'espace affiché, et son QR code.
    ready: Option<(String, Option<Arc<gpui::RenderImage>>)>,
    ready_copied: bool,
    /// Images à rendre à la fenêtre au prochain passage qui la tient.
    stale: Vec<Arc<gpui::RenderImage>>,
    /// Réponses déjà vues que « Nouvelle demande » a écartées.
    dismissed: std::collections::BTreeSet<String>,
}

/// Demandes d'une lecture, de la plus récente à la plus ancienne.
fn requests(data: Option<&Value>) -> Vec<Value> {
    data.and_then(|data| data["requests"].as_array()).cloned().unwrap_or_default()
}

/// Ma dernière demande pour cet espace.
fn my_request(data: Option<&Value>, me: &str, space: &str) -> Option<Value> {
    requests(data).into_iter().find(|request| request["auteur"] == me && request["espace"] == space)
}

/// Lien encore valable d'une demande traitée.
fn ready_link(request: &Value, now: i64) -> Option<(String, Option<i64>)> {
    let reponse = &request["reponse"];
    let link = reponse["lien"].as_str()?;
    let expire = reponse["expire"].as_i64();
    if expire.is_some_and(|expire| expire <= now) {
        return None;
    }
    Some((link.to_owned(), expire))
}

fn ms_date(ms: i64) -> String {
    crate::ui::login::invitation_date(ms / 1000).unwrap_or_default()
}

impl SionApp {
    /// Relit les demandes (et les contacts admin du serveur).
    pub(in crate::ui) fn asks_read(&mut self) {
        if self.admin.asks.loading {
            return;
        }
        self.admin.asks.loading = true;
        self.admin.asks.error = None;
        let id = self.next_request();
        self.admin.requests.insert(id, AdminRequest::Asks);
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let data = std::fs::read(self.backend.directory.join("preview-invite-requests.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .unwrap_or_else(|| json!({ "requests": [], "contacts": ["@admin:sion.test"] }));
            self.admin_result(id, Ok(data));
            return;
        }
        self.backend.dispatch(Action::Query {
            id,
            kind: Query::InviteRequests,
            room: String::new(),
            term: String::new(),
        });
    }

    pub(super) fn asks_loaded(&mut self, result: Result<Value, String>) {
        self.admin.asks.loading = false;
        match result {
            Ok(data) => self.admin.asks.data = Some(data),
            Err(error) => self.admin.asks.error = Some(error),
        }
    }

    /// Fenêtre d'un espace ouverte sur ses membres : champ de la note prêt,
    /// lien d'un autre espace oublié, demandes relues.
    pub(in crate::ui) fn asks_open_space(&mut self, space: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.admin.asks.space_for != space {
            if let Some(image) = self.admin.asks.space.created.take().and_then(|created| created.qr) {
                let _ = window.drop_image(image);
            }
            self.admin.asks.space = InviteState::default();
            self.admin.asks.space_for = space.to_owned();
            self.admin.asks.send_error = None;
            if let Some(note) = &self.admin.asks.note {
                note.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
        if self.admin.asks.note.is_none() {
            self.admin.asks.note = Some(cx.new(|cx| InputState::new(window, cx)));
        }
        self.asks_read();
        self.asks_sync_ready(window);
    }

    /// QR code du lien revenu pour l'espace affiché, recalculé quand le lien
    /// change ; l'ancien est rendu à la fenêtre.
    pub(in crate::ui) fn asks_sync_ready(&mut self, window: &mut Window) {
        for image in std::mem::take(&mut self.admin.asks.stale) {
            let _ = window.drop_image(image);
        }
        let space = self.space_dialog.as_ref().map(|dialog| dialog.space.clone());
        let now = chrono::Utc::now().timestamp();
        let link = space
            .and_then(|space| my_request(self.admin.asks.data.as_ref(), self.user_id(), &space))
            .and_then(|request| ready_link(&request, now))
            .map(|(link, _)| link);
        if self.admin.asks.ready.as_ref().map(|(seen, _)| seen) == link.as_ref() {
            return;
        }
        if let Some(image) = self.admin.asks.ready.take().and_then(|(_, qr)| qr) {
            let _ = window.drop_image(image);
        }
        self.admin.asks.ready_copied = false;
        self.admin.asks.ready = link.map(|link| {
            let qr = crate::qr::image(link.as_bytes()).ok();
            (link, qr)
        });
    }

    /// Fenêtre d'espace refermée : ses images seront rendues à la fenêtre
    /// au prochain passage qui la tient.
    pub(in crate::ui) fn asks_release(&mut self) {
        if let Some(image) = self.admin.asks.ready.take().and_then(|(_, qr)| qr) {
            self.admin.asks.stale.push(image);
        }
        if let Some(image) = self.admin.asks.space.created.take().and_then(|created| created.qr) {
            self.admin.asks.stale.push(image);
        }
        self.admin.asks.space = InviteState::default();
        self.admin.asks.space_for.clear();
    }

    // ── Côté admin ───────────────────────────────────────────────────────────

    /// Lien pour l'espace affiché, créé par un admin du serveur.
    pub(in crate::ui) fn space_invite_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(space) = self.space_dialog.as_ref().map(|dialog| dialog.space.clone()) else {
            return;
        };
        if self.admin.token_busy || !self.server_admin() {
            return;
        }
        if let Some(image) = self.admin.asks.space.created.take().and_then(|created| created.qr) {
            let _ = window.drop_image(image);
        }
        self.admin.asks.space.error = None;
        self.admin.asks.space.copied = false;
        self.issue_invite(InviteTarget::Space(space), self.admin.invite.duration);
        cx.notify();
    }

    pub(in crate::ui) fn space_invite_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(image) = self.admin.asks.space.created.take().and_then(|created| created.qr) {
            let _ = window.drop_image(image);
        }
        self.admin.asks.space.copied = false;
        self.admin.asks.space.error = None;
        cx.notify();
    }

    /// « Créer le lien » sur une demande : token, puis réponse dans le salon.
    pub(in crate::ui) fn ask_link(&mut self, request: String, cx: &mut Context<Self>) {
        if self.admin.token_busy || self.admin.asks.busy.is_some() {
            return;
        }
        let Some(found) = requests(self.admin.asks.data.as_ref()).into_iter().find(|r| r["event_id"] == request) else {
            return;
        };
        let room = found["salon"].as_str().unwrap_or_default().to_owned();
        let space = found["espace"].as_str().map(str::to_owned);
        self.admin.asks.busy = Some(request.clone());
        self.admin.asks.failed = None;
        self.issue_invite(InviteTarget::Reply { room, request, space }, self.admin.invite.duration);
        cx.notify();
    }

    pub(in crate::ui) fn ask_refuse(&mut self, request: String, window: &mut Window, cx: &mut Context<Self>) {
        self.admin.asks.refusing = Some(request);
        self.admin.asks.failed = None;
        let note = cx.new(|cx| InputState::new(window, cx));
        note.update(cx, |input, cx| input.focus(window, cx));
        self.admin.asks.refuse_note = Some(note);
        cx.notify();
    }

    pub(in crate::ui) fn ask_refuse_cancel(&mut self, cx: &mut Context<Self>) {
        self.admin.asks.refusing = None;
        self.admin.asks.refuse_note = None;
        cx.notify();
    }

    pub(in crate::ui) fn ask_refuse_confirm(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.admin.asks.refusing.clone() else {
            return;
        };
        if self.admin.asks.busy.is_some() {
            return;
        }
        let Some(found) = requests(self.admin.asks.data.as_ref()).into_iter().find(|r| r["event_id"] == request) else {
            return;
        };
        let note = self
            .admin
            .asks
            .refuse_note
            .as_ref()
            .map(|input| input.read(cx).value().trim().to_owned())
            .unwrap_or_default();
        self.admin.asks.busy = Some(request.clone());
        let room = found["salon"].as_str().unwrap_or_default().to_owned();
        self.send_ask_reply_with(room, request, None, note);
        cx.notify();
    }

    /// Réponse dans le salon de demandes : le lien créé (et son échéance).
    pub(super) fn send_ask_reply(&mut self, room: String, request: String, link: Option<(String, i64)>) {
        self.send_ask_reply_with(room, request, link, String::new());
    }

    fn send_ask_reply_with(&mut self, room: String, request: String, link: Option<(String, i64)>, note: String) {
        let body = match &link {
            Some((link, expire)) => t_args(
                "gpui.asks.replyBody",
                &[("link", link.clone()), ("date", crate::ui::login::invitation_date(*expire).unwrap_or_default())],
            ),
            None if note.is_empty() => t("gpui.asks.refusedBody").to_owned(),
            None => t_args("gpui.asks.refusedBodyNote", &[("note", note.clone())]),
        };
        let mut fields = json!({ "body": body, "note": note });
        if let Some((link, expire)) = &link {
            fields["link"] = json!(link);
            fields["expire"] = json!(expire);
        }
        let id = self.next_request();
        self.admin.requests.insert(id, AdminRequest::AskReply(request.clone()));
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // Aperçu : la réponse est consignée et la demande marquée traitée.
            let _ = crate::config::private_write(
                &self.backend.directory.join("preview-invite-reply.json"),
                &serde_json::to_vec(&json!({ "room": room, "request": request, "fields": fields })).unwrap_or_default(),
            );
            let me = self.user_id().to_owned();
            if let Some(found) = self
                .admin
                .asks
                .data
                .as_mut()
                .and_then(|data| data["requests"].as_array_mut())
                .and_then(|list| list.iter_mut().find(|r| r["event_id"] == request))
            {
                let mut reponse = json!({ "par": me, "ts": chrono::Utc::now().timestamp_millis() });
                if let Some((link, expire)) = &link {
                    reponse["lien"] = json!(link);
                    reponse["expire"] = json!(expire);
                }
                if !note.is_empty() {
                    reponse["note"] = json!(note);
                }
                found["reponse"] = reponse;
            }
            let _ = crate::config::private_write(
                &self.backend.directory.join("preview-invite-requests.json"),
                &serde_json::to_vec(&self.admin.asks.data).unwrap_or_default(),
            );
            self.admin_result(id, Ok(json!({ "event": "$preview-reply" })));
            return;
        }
        self.backend.dispatch(Action::Mutate { id, kind: Mutation::InviteReply, room, target: request, fields });
    }

    pub(super) fn ask_replied(&mut self, request: String, result: Result<Value, String>) {
        self.admin.asks.busy = None;
        match result {
            Ok(_) => {
                self.admin.asks.refusing = None;
                self.admin.asks.refuse_note = None;
                #[cfg(debug_assertions)]
                let preview = self.preview_mode;
                #[cfg(not(debug_assertions))]
                let preview = false;
                if !preview {
                    self.asks_read();
                }
            }
            Err(error) => self.admin.asks.failed = Some((request, error)),
        }
    }

    pub(super) fn ask_reply_failed(&mut self, request: &str, error: String) {
        self.admin.asks.busy = None;
        self.admin.asks.failed = Some((request.to_owned(), error));
    }

    // ── Côté membre ──────────────────────────────────────────────────────────

    /// Envoie la demande pour l'espace affiché.
    pub(in crate::ui) fn ask_send(&mut self, cx: &mut Context<Self>) {
        let Some(space) = self.space_dialog.as_ref().map(|dialog| dialog.space.clone()) else {
            return;
        };
        if self.admin.asks.sending {
            return;
        }
        let me = self.user_id().to_owned();
        let name = self
            .profile_name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| local_name(&me).to_owned());
        let space_name = self.rooms.iter().find(|room| room.id == space).map(|room| room.name.clone()).unwrap_or_default();
        let note = self.admin.asks.note.as_ref().map(|input| input.read(cx).value().trim().to_owned()).unwrap_or_default();
        let body = if space_name.is_empty() {
            t_args("gpui.asks.bodyNoSpace", &[("name", name.clone()), ("server", own_server(&me).unwrap_or_default())])
        } else {
            t_args("gpui.asks.body", &[("name", name.clone()), ("space", space_name.clone())])
        };
        let fields = json!({
            "body": body,
            "room_name": t_args("gpui.asks.roomName", &[("name", name)]),
            "space": space,
            "space_name": space_name,
            "note": note,
        });
        self.admin.asks.sending = true;
        self.admin.asks.send_error = None;
        let id = self.next_request();
        self.admin.requests.insert(id, AdminRequest::AskSend);
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let _ = crate::config::private_write(
                &self.backend.directory.join("preview-invite-ask.json"),
                &serde_json::to_vec(&fields).unwrap_or_default(),
            );
            let mut data = self.admin.asks.data.clone().unwrap_or_else(|| json!({ "requests": [], "contacts": [] }));
            let mut request = json!({
                "salon": "!preview-asks:sion.test",
                "event_id": "$preview-ask",
                "auteur": me,
                "ts": chrono::Utc::now().timestamp_millis(),
                "espace": space,
                "espace_nom": fields["space_name"],
            });
            if !note.is_empty() {
                request["note"] = json!(note);
            }
            if let Some(list) = data["requests"].as_array_mut() {
                list.insert(0, request);
            }
            let _ = crate::config::private_write(
                &self.backend.directory.join("preview-invite-requests.json"),
                &serde_json::to_vec(&data).unwrap_or_default(),
            );
            self.admin.asks.data = Some(data);
            self.admin_result(id, Ok(json!({ "room": "!preview-asks:sion.test", "event": "$preview-ask" })));
            cx.notify();
            return;
        }
        self.backend.dispatch(Action::Mutate {
            id,
            kind: Mutation::InviteRequest,
            room: String::new(),
            target: String::new(),
            fields,
        });
        cx.notify();
    }

    pub(super) fn ask_sent(&mut self, result: Result<Value, String>) {
        self.admin.asks.sending = false;
        match result {
            Ok(_) => {
                #[cfg(debug_assertions)]
                let preview = self.preview_mode;
                #[cfg(not(debug_assertions))]
                let preview = false;
                if !preview {
                    self.asks_read();
                }
            }
            Err(error) => self.admin.asks.send_error = Some(error),
        }
    }

    /// Effacer la demande affichée pour en refaire une (refus, lien échu).
    pub(in crate::ui) fn ask_again(&mut self, cx: &mut Context<Self>) {
        let Some(space) = self.space_dialog.as_ref().map(|dialog| dialog.space.clone()) else {
            return;
        };
        let me = self.user_id().to_owned();
        let seen: Vec<String> = requests(self.admin.asks.data.as_ref())
            .into_iter()
            .filter(|r| r["auteur"] == me.as_str() && r["espace"] == space.as_str() && !r["reponse"].is_null())
            .filter_map(|r| r["event_id"].as_str().map(str::to_owned))
            .collect();
        self.admin.asks.dismissed.extend(seen);
        cx.notify();
    }

    pub(in crate::ui) fn ask_copy(&mut self, cx: &mut Context<Self>) {
        let Some((link, _)) = &self.admin.asks.ready else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
        self.admin.asks.ready_copied = true;
        cx.notify();
    }

    pub(in crate::ui) fn ask_mail(&mut self, cx: &mut Context<Self>) {
        let Some((link, _)) = self.admin.asks.ready.clone() else {
            return;
        };
        let Some(invitation) = sion_matrix::lire_invitation(&link) else {
            return;
        };
        open_invite_mail(&invitation.serveur, &link, invitation.expire, cx);
    }

    // ── Rendu ────────────────────────────────────────────────────────────────

    /// Administration › Inscriptions : demandes des membres.
    pub(super) fn admin_asks_section(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let me = self.user_id().to_owned();
        let all: Vec<Value> = requests(self.admin.asks.data.as_ref())
            .into_iter()
            .filter(|request| request["auteur"] != me.as_str())
            .collect();
        let (open, done): (Vec<Value>, Vec<Value>) = all.into_iter().partition(|request| request["reponse"].is_null());
        let shown: Vec<Value> = open.iter().cloned().chain(done.into_iter().take(5)).collect();
        let mut section = div().flex().flex_col().gap(px(6.)).child(self.admin_caption_row(
            format!("{} · {}", t("gpui.asks.title"), open.len()),
            vec![self
                .kit_icon_button("admin-asks-refresh", IconName::RefreshCw, UiAction::AdminAsksRefresh, Some("gpui.asks.refresh"), cx)
                .into_any_element()],
        ));
        let mut group = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(p.high)
            .overflow_hidden()
            .child(self.record_bounds("admin-asks"));
        if let Some(error) = &self.admin.asks.error {
            group = group.child(div().px(px(14.)).py(px(10.)).text_size(px(12.)).text_color(p.error).child(error.clone()));
        }
        if shown.is_empty() {
            group = group.child(
                div()
                    .px(px(14.))
                    .py(px(14.))
                    .text_size(px(12.))
                    .line_height(relative(1.4))
                    .text_color(p.outline)
                    .child(if self.admin.asks.loading && self.admin.asks.data.is_none() {
                        t("gpui.ui.loading")
                    } else {
                        t("gpui.asks.none")
                    }),
            );
        }
        for (index, request) in shown.iter().enumerate() {
            group = group.child(self.admin_ask_row(index, request, cx));
        }
        section = section.child(group);
        if !open.is_empty() {
            section = section.child(self.kit_note(t_args(
                "gpui.asks.validity",
                &[("duration", self.admin.invite.duration_label().to_owned())],
            )));
        }
        section
    }

    fn admin_ask_row(&self, index: usize, request: &Value, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = request["event_id"].as_str().unwrap_or_default().to_owned();
        let author = request["auteur"].as_str().unwrap_or_default().to_owned();
        let space = request["espace_nom"]
            .as_str()
            .map(|name| t_args("gpui.asks.forSpace", &[("space", name.to_owned())]))
            .unwrap_or_else(|| t("gpui.asks.noSpace").to_owned());
        let mut details = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(13.))
                    .child(div().min_w_0().text_ellipsis().child(local_name(&author).to_owned()))
                    .child(self.admin_chip(&space, p.accent_container, p.on_accent_container)),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(p.outline)
                    .text_ellipsis()
                    .child(format!("{author} · {}", ms_date(request["ts"].as_i64().unwrap_or_default()))),
            );
        if let Some(note) = request["note"].as_str() {
            details = details.child(div().text_size(px(12.)).text_color(p.text).child(format!("« {note} »")));
        }
        let reponse = &request["reponse"];
        if !reponse.is_null() {
            let by = local_name(reponse["par"].as_str().unwrap_or_default()).to_owned();
            let (key, color) = if reponse["lien"].is_string() {
                ("gpui.asks.linkSentBy", p.green)
            } else {
                ("gpui.asks.refusedBy", p.outline)
            };
            details = details.child(div().text_size(px(11.)).text_color(color).child(t_args(key, &[("name", by)])));
        }
        if let Some((failed, error)) = &self.admin.asks.failed {
            if *failed == id {
                details = details.child(div().text_size(px(11.)).text_color(p.error).child(error.clone()));
            }
        }
        let refusing = self.admin.asks.refusing.as_deref() == Some(id.as_str());
        if refusing {
            if let Some(note) = &self.admin.asks.refuse_note {
                details = details.child(
                    div()
                        .relative()
                        .pt(px(6.))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(div().text_size(px(11.)).text_color(p.muted).child(t_args(
                            "gpui.asks.refuseNote",
                            &[("name", local_name(&author).to_owned())],
                        )))
                        .child(
                            div()
                                .relative()
                                .child(Input::new(note).w_full().h(px(36.)).rounded(px(10.)).bg(p.card))
                                .child(self.record_bounds(&format!("admin-ask-refuse-note-{index}"))),
                        ),
                );
            }
        }
        let busy = self.admin.asks.busy.as_deref() == Some(id.as_str());
        let free = self.admin.asks.busy.is_none() && !self.admin.token_busy;
        let mut row = div()
            .relative()
            .w_full()
            .flex()
            .items_start()
            .gap(px(12.))
            .px(px(14.))
            .py(px(10.))
            .when(index > 0, |d| d.border_t_1().border_color(p.highest))
            .child(self.record_bounds(&format!("admin-ask-{index}")))
            .child(self.admin_avatar(&author, !reponse.is_null()))
            .child(details);
        if reponse.is_null() {
            let buttons = if refusing {
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.kit_button(
                        format!("admin-ask-refuse-cancel-{index}"),
                        t("auth.cancel"),
                        UiAction::AdminAskRefuseCancel,
                        KitButton::Ghost,
                        !busy,
                        cx,
                    ))
                    .child(self.kit_button(
                        format!("admin-ask-refuse-confirm-{index}"),
                        t("gpui.asks.refuseConfirm"),
                        UiAction::AdminAskRefuseConfirm,
                        KitButton::Danger,
                        free,
                        cx,
                    ))
            } else {
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.kit_button(
                        format!("admin-ask-refuse-{index}"),
                        t("gpui.asks.refuse"),
                        UiAction::AdminAskRefuse(id.clone()),
                        KitButton::Danger,
                        free,
                        cx,
                    ))
                    .child(self.kit_button(
                        format!("admin-ask-link-{index}"),
                        if busy { t("gpui.asks.creating") } else { t("gpui.asks.createLink") },
                        UiAction::AdminAskLink(id.clone()),
                        KitButton::Accent,
                        free,
                        cx,
                    ))
            };
            row = row.child(buttons.flex_shrink_0());
        }
        row.into_any_element()
    }

    /// Fenêtre d'un espace › Membres : « Pas encore de compte ? ».
    pub(in crate::ui) fn space_newcomer_section(&mut self, space: &str, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let me = self.user_id().to_owned();
        let server = own_server(&me).unwrap_or_default();
        let mut block = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(12.))
            .bg(p.high)
            .child(self.record_bounds("space-newcomer"))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(t_args("gpui.asks.newcomerTitle", &[("server", server.clone())])),
            );
        let hint = |text: SharedString| {
            div().text_size(px(11.)).line_height(relative(1.4)).text_color(p.muted).child(text)
        };
        if self.server_admin() {
            if let Some(created) = &self.admin.asks.space.created {
                block = block.child(self.invite_card(
                    "space-invite-link",
                    t("gpui.asks.spaceReady"),
                    &created.link,
                    created.qr.as_ref(),
                    created.invitation.expire,
                    self.admin.asks.space.copied,
                    [
                        Some(UiAction::SpaceInviteCopy),
                        Some(UiAction::SpaceInviteMail),
                        Some(UiAction::SpaceInviteAgain),
                    ],
                    cx,
                ));
            } else {
                block = block.child(hint(
                    t_args("gpui.asks.adminHint", &[("duration", self.admin.invite.duration_label().to_owned())]).into(),
                ));
                if let Some(error) = &self.admin.asks.space.error {
                    block = block.child(div().text_size(px(11.)).text_color(p.error).child(error.clone()));
                }
                block = block.child(div().flex().child(self.kit_button(
                    "space-invite-create",
                    if self.admin.token_busy { t("gpui.asks.creating") } else { t("gpui.asks.adminCreate") },
                    UiAction::SpaceInviteCreate,
                    KitButton::Accent,
                    !self.admin.token_busy,
                    cx,
                )));
            }
            return block.into_any_element();
        }
        let request = my_request(self.admin.asks.data.as_ref(), &me, space)
            .filter(|request| !self.admin.asks.dismissed.contains(request["event_id"].as_str().unwrap_or_default()));
        let now = chrono::Utc::now().timestamp();
        if let Some(request) = &request {
            let reponse = &request["reponse"];
            if reponse.is_null() {
                block = block.child(
                    div()
                        .relative()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(12.))
                        .text_color(p.text)
                        .child(Icon::new(IconName::Hourglass).size(px(14.)))
                        .child(t_args("gpui.asks.pending", &[("date", ms_date(request["ts"].as_i64().unwrap_or_default()))]))
                        .child(self.record_bounds("space-ask-pending")),
                );
                return block.into_any_element();
            }
            let by = local_name(reponse["par"].as_str().unwrap_or_default()).to_owned();
            if ready_link(request, now).is_some() {
                if let Some((link, qr)) = &self.admin.asks.ready {
                    let expire = sion_matrix::lire_invitation(link).and_then(|invitation| invitation.expire);
                    block = block
                        .child(self.invite_card(
                            "space-ask-ready",
                            t("gpui.asks.ready"),
                            link,
                            qr.as_ref(),
                            expire,
                            self.admin.asks.ready_copied,
                            [Some(UiAction::SpaceAskCopy), Some(UiAction::SpaceAskMail), Some(UiAction::SpaceAskAgain)],
                            cx,
                        ))
                        .child(hint(t_args("gpui.asks.readyBy", &[("name", by)]).into()));
                    return block.into_any_element();
                }
            } else {
                let text = match reponse["note"].as_str() {
                    _ if reponse["lien"].is_string() => t("gpui.asks.expired").to_owned(),
                    Some(note) => t_args("gpui.asks.refusedNote", &[("name", by), ("note", note.to_owned())]),
                    None => t_args("gpui.asks.refused", &[("name", by)]),
                };
                block = block
                    .child(
                        div()
                            .relative()
                            .text_size(px(12.))
                            .text_color(p.text)
                            .child(text)
                            .child(self.record_bounds("space-ask-answer")),
                    )
                    .child(div().flex().child(self.kit_button(
                        "space-ask-again",
                        t("gpui.asks.again"),
                        UiAction::SpaceAskAgain,
                        KitButton::Ghost,
                        true,
                        cx,
                    )));
                return block.into_any_element();
            }
        }
        let contacts = self
            .admin
            .asks
            .data
            .as_ref()
            .and_then(|data| data["contacts"].as_array())
            .map_or(0, Vec::len);
        if self.admin.asks.data.is_some() && contacts == 0 {
            block = block.child(hint(t("gpui.asks.noContacts").into()));
            return block.into_any_element();
        }
        block = block.child(hint(t("gpui.asks.memberHint").into()));
        if let Some(note) = &self.admin.asks.note {
            block = block.child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(div().text_size(px(11.)).text_color(p.muted).child(t("gpui.asks.note")))
                    .child(
                        div()
                            .relative()
                            .child(Input::new(note).w_full().h(px(36.)).rounded(px(10.)).bg(p.card))
                            .child(self.record_bounds("space-ask-note")),
                    ),
            );
        }
        if let Some(error) = &self.admin.asks.send_error {
            block = block.child(div().text_size(px(11.)).text_color(p.error).child(error.clone()));
        }
        block = block.child(div().flex().child(self.kit_button(
            "space-ask-send",
            if self.admin.asks.sending { t("gpui.asks.sending") } else { t("gpui.asks.send") },
            UiAction::SpaceAskSend,
            KitButton::Accent,
            !self.admin.asks.sending && self.admin.asks.data.is_some(),
            cx,
        )));
        block.into_any_element()
    }

    /// Formulaire de validation : espace où admettre le compte.
    pub(in crate::ui) fn approve_space(&mut self, space: String, cx: &mut Context<Self>) {
        let joined = self.rooms.iter().any(|room| room.id == space && room.is_space && room.membership == "join");
        if let (true, Some(o)) = (joined, self.overlay.as_mut()) {
            if matches!(o.kind, OverlayKind::Form(FormKind::AdminAccount("approve"))) && o.request.is_none() {
                o.room = space;
                o.error = None;
            }
        }
        cx.notify();
    }

    pub(super) fn approve_space_choice(
        &self,
        selected: &str,
        suggested: Option<&str>,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let p = self.palette;
        let mut spaces: Vec<&Salon> = self
            .rooms
            .iter()
            .filter(|room| room.is_space && room.membership == "join" && !crate::ui::salon_masque(room))
            .collect();
        if spaces.is_empty() {
            return None;
        }
        spaces.sort_by_key(|room| room.name.to_lowercase());
        let mut chips = div().flex().flex_wrap().gap(px(6.));
        for (index, room) in spaces.iter().take(16).enumerate() {
            let on = room.id == selected;
            chips = chips.child(self.kit_button(
                format!("admin-approve-space-{index}"),
                room.name.clone(),
                UiAction::AdminApproveSpace(room.id.clone()),
                if on { KitButton::Accent } else { KitButton::Ghost },
                !busy,
                cx,
            ));
        }
        let mut block = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(self.record_bounds("admin-approve-spaces"))
            .child(div().text_size(px(12.)).text_color(p.muted).child(t("gpui.asks.admitSpace")))
            .child(chips);
        if suggested.is_some_and(|space| space == selected) {
            block = block.child(
                div()
                    .relative()
                    .text_size(px(11.))
                    .line_height(relative(1.4))
                    .text_color(p.green)
                    .child(t("gpui.asks.admitSuggested"))
                    .child(self.record_bounds("admin-approve-suggested")),
            );
        }
        Some(block.into_any_element())
    }

    #[cfg(debug_assertions)]
    pub(super) fn asks_status(&self) -> Value {
        json!({
            "loaded": self.admin.asks.data.is_some(),
            "loading": self.admin.asks.loading,
            "count": requests(self.admin.asks.data.as_ref()).len(),
            "requests": requests(self.admin.asks.data.as_ref()).iter().map(|r| json!({
                "id": r["event_id"],
                "answered": !r["reponse"].is_null(),
                "link": r["reponse"]["lien"].is_string(),
            })).collect::<Vec<_>>(),
            "busy": self.admin.asks.busy,
            "refusing": self.admin.asks.refusing,
            "sending": self.admin.asks.sending,
            "send_error": self.admin.asks.send_error,
            "space_link": self.admin.asks.space.created.as_ref().map(|created| json!({
                "link": created.link,
                "qr": created.qr.is_some(),
            })),
            "space_copied": self.admin.asks.space.copied,
            "ready": self.admin.asks.ready.as_ref().map(|(link, qr)| json!({ "link": link, "qr": qr.is_some() })),
            "ready_copied": self.admin.asks.ready_copied,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{my_request, ready_link};
    use serde_json::json;

    #[test]
    fn my_latest_request_for_the_space_and_its_link_while_valid() {
        let data = json!({ "requests": [
            { "event_id": "$3", "auteur": "@paul:s", "espace": "!jeux:s", "reponse": { "par": "@flamme:s", "lien": "https://join.sionchat.fr/inscription#serveur=s&jeton=abcdef1", "expire": 500 } },
            { "event_id": "$2", "auteur": "@lea:s", "espace": "!jeux:s" },
            { "event_id": "$1", "auteur": "@paul:s", "espace": "!jeux:s" },
        ] });
        let mine = my_request(Some(&data), "@paul:s", "!jeux:s").unwrap();
        assert_eq!(mine["event_id"], "$3");
        assert_eq!(ready_link(&mine, 400).map(|(_, expire)| expire), Some(Some(500)));
        assert!(ready_link(&mine, 500).is_none());
        assert!(my_request(Some(&data), "@paul:s", "!autre:s").is_none());
        assert!(ready_link(&data["requests"][1], 0).is_none());
    }
}
