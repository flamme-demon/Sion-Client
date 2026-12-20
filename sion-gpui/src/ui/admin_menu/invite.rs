//! « Inviter quelqu'un » (Administration › Inscriptions) : un token
//! d'inscription à usage unique, mis dans un lien de la page Sion et dans un
//! QR code, à copier ou à envoyer par l'application de mail du système.
//!
//! Continuwuity n'accepte qu'une limite par token (`--once` OU `--max-age`).
//! Le token est donc à usage unique, et Sion le révoque lui-même une fois la
//! durée choisie écoulée : chaque relecture de la liste des tokens sur cet
//! appareil révoque les invitations échues qu'elle y trouve encore.
//!
//! Le même lien se crée depuis la fenêtre d'un espace (il mène alors à cet
//! espace) et en réponse à la demande d'un membre (voir `asks.rs`). L'avis
//! d'inscription du serveur ne dit pas quel token a servi : une invitation
//! pour un espace qui disparaît de la liste avant son échéance est notée
//! « utilisée », et la validation du compte suivant propose cet espace.
use super::*;
use crate::ui::settings_kit::{KitButton, Segment};
use std::sync::Arc;

/// Invitations créées ici et leur échéance (le serveur n'en garde aucune).
const RECORDS_FILE: &str = "invitations.json";

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(in crate::ui) enum InviteDuration {
    Day,
    #[default]
    Week,
    Month,
}

impl InviteState {
    /// Durée choisie, en toutes lettres (« 7 jours »).
    pub(super) fn duration_label(&self) -> &'static str {
        self.duration.label()
    }
}

impl InviteDuration {
    const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Month];

    fn seconds(self) -> i64 {
        match self {
            Self::Day => 24 * 3600,
            Self::Week => 7 * 24 * 3600,
            Self::Month => 30 * 24 * 3600,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Day => t("gpui.adminWindow.invite.day"),
            Self::Week => t("gpui.adminWindow.invite.week"),
            Self::Month => t("gpui.adminWindow.invite.month"),
        }
    }
}

/// Emplacement d'un lien affiché : la carte d'Administration ou la fenêtre
/// d'un espace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::ui) enum InviteSlot {
    Admin,
    Space,
}

/// Ouvre l'application de mail avec l'invitation prête.
pub(in crate::ui) fn open_invite_mail(server: &str, link: &str, expire: Option<i64>, cx: &mut App) {
    let date = expire.and_then(crate::ui::login::invitation_date).unwrap_or_default();
    let subject = t_args("gpui.adminWindow.invite.mailSubject", &[("server", server.to_owned())]);
    let body = t_args(
        "gpui.adminWindow.invite.mailBody",
        &[("server", server.to_owned()), ("link", link.to_owned()), ("date", date)],
    );
    cx.open_url(&mail_link(&subject, &body));
}

pub(in crate::ui) struct CreatedInvite {
    pub invitation: sion_matrix::Invitation,
    pub link: String,
    pub qr: Option<Arc<gpui::RenderImage>>,
}

#[derive(Default)]
pub(in crate::ui) struct InviteState {
    pub open: bool,
    pub duration: InviteDuration,
    pub created: Option<CreatedInvite>,
    pub copied: bool,
    pub error: Option<String>,
}

/// Où va le lien créé.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::ui) enum InviteTarget {
    /// Carte « Inviter quelqu'un » d'Administration.
    Card,
    /// Fenêtre d'un espace : le lien mène à cet espace.
    Space(String),
    /// Réponse à la demande d'un membre, dans son salon de demandes.
    Reply { room: String, request: String, space: Option<String> },
}

impl InviteTarget {
    fn space(&self) -> Option<String> {
        match self {
            Self::Card => None,
            Self::Space(space) => Some(space.clone()),
            Self::Reply { space, .. } => space.clone(),
        }
    }
}

/// Combien de temps une invitation utilisée reste proposée à la validation.
const USED_KEPT_SECONDS: i64 = 30 * 24 * 3600;

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct InviteRecord {
    token: String,
    expire: i64,
    /// Espace où mène le lien.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    space: Option<String>,
    /// Vu absent de la liste avant son échéance (unix s) : il a servi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    used: Option<i64>,
    /// Compte validé dans cet espace grâce à cette fiche.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    admitted: Option<String>,
}

fn load_records(directory: &std::path::Path) -> Vec<InviteRecord> {
    std::fs::read(directory.join(RECORDS_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_records(directory: &std::path::Path, records: &[InviteRecord]) {
    let path = directory.join(RECORDS_FILE);
    if records.is_empty() {
        let _ = std::fs::remove_file(path);
    } else if let Ok(bytes) = serde_json::to_vec(records) {
        let _ = crate::config::private_write(&path, &bytes);
    }
}

/// Fiches à garder et tokens à révoquer : une invitation échue encore listée
/// par le serveur est due. Une fiche dont le token n'est plus listé est
/// oubliée, sauf une invitation pour un espace disparue avant son échéance :
/// elle a servi, et reste proposée à la validation pendant 30 jours.
fn sweep(records: Vec<InviteRecord>, listed: &[&str], now: i64) -> (Vec<InviteRecord>, Vec<String>) {
    let mut kept = Vec::new();
    let mut due = Vec::new();
    for mut record in records {
        if !listed.contains(&record.token.as_str()) {
            if record.space.is_none() || record.admitted.is_some() {
                continue;
            }
            match record.used {
                Some(used) if now - used > USED_KEPT_SECONDS => continue,
                Some(_) => {}
                None if record.expire <= now => continue,
                None => record.used = Some(now),
            }
            kept.push(record);
            continue;
        }
        if record.expire <= now {
            due.push(record.token.clone());
        }
        kept.push(record);
    }
    (kept, due)
}

/// Espace à proposer à la validation d'un compte : celui de l'invitation
/// utilisée le plus récemment, pas encore attribuée, parmi les espaces
/// rejoints.
/// Rend l'espace et le moment (unix s) où l'invitation a été vue utilisée.
pub(super) fn suggested_space(records: &[InviteRecord], spaces: &[&str]) -> Option<(String, i64)> {
    records
        .iter()
        .filter(|record| record.admitted.is_none())
        .filter_map(|record| Some((record.used?, record.space.as_deref()?)))
        .filter(|(_, space)| spaces.contains(space))
        .max_by_key(|(used, _)| *used)
        .map(|(used, space)| (space.to_owned(), used))
}

/// Le compte validé dans `space` consomme l'invitation utilisée la plus
/// récente pour cet espace.
fn mark_admitted(records: &mut [InviteRecord], space: &str, user: &str) -> bool {
    let Some(record) = records
        .iter_mut()
        .filter(|record| record.admitted.is_none() && record.used.is_some() && record.space.as_deref() == Some(space))
        .max_by_key(|record| record.used)
    else {
        return false;
    };
    record.admitted = Some(user.to_owned());
    true
}

/// Adresse matrix.to d'un espace, pour le rejoindre une fois le compte
/// validé : son propre serveur (s'il le porte) et celui de l'invitation.
pub(in crate::ui) fn space_address(space: &str, server: &str) -> String {
    let mut via: Vec<&str> = Vec::new();
    if let Some((_, domain)) = space.split_once(':') {
        via.push(domain);
    }
    if !via.contains(&server) {
        via.push(server);
    }
    let encoded: String = space
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect();
    let via: Vec<String> = via.iter().map(|server| format!("via={server}")).collect();
    format!("https://matrix.to/#/{encoded}?{}", via.join("&"))
}

/// Lien `mailto:` sans destinataire : objet et texte encodés (RFC 6068).
fn mail_link(subject: &str, body: &str) -> String {
    fn encode(text: &str) -> String {
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let mut out = String::with_capacity(text.len());
        for byte in text.bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                out.push(byte as char);
            } else {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
        out
    }
    format!("mailto:?subject={}&body={}", encode(subject), encode(body))
}

/// Serveur du compte (`@flamme:sionchat.fr` → `sionchat.fr`).
pub(in crate::ui) fn own_server(user: &str) -> Option<String> {
    user.split_once(':').map(|(_, server)| server.to_owned()).filter(|server| !server.is_empty())
}

impl SionApp {
    /// Ouvre ou referme la carte ; refermée, l'invitation affichée s'oublie
    /// (le lien reste valable jusqu'à son échéance).
    pub(in crate::ui) fn toggle_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = !self.admin.invite.open;
        self.forget_invite(window);
        self.admin.invite.open = open;
        cx.notify();
    }

    pub(in crate::ui) fn new_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_invite(window);
        self.admin.invite.open = true;
        cx.notify();
    }

    fn forget_invite(&mut self, window: &mut Window) {
        if let Some(image) = self.admin.invite.created.take().and_then(|created| created.qr) {
            let _ = window.drop_image(image);
        }
        self.admin.invite.copied = false;
        self.admin.invite.error = None;
    }

    pub(in crate::ui) fn set_invite_duration(&mut self, duration: InviteDuration, cx: &mut Context<Self>) {
        self.admin.invite.duration = duration;
        cx.notify();
    }

    pub(in crate::ui) fn create_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.admin.token_busy {
            return;
        }
        self.forget_invite(window);
        self.issue_invite(InviteTarget::Card, self.admin.invite.duration);
        cx.notify();
    }

    /// Demande un token à usage unique au robot ; la réponse ira à `target`.
    pub(super) fn issue_invite(&mut self, target: InviteTarget, duration: InviteDuration) {
        let expire = chrono::Utc::now().timestamp() + duration.seconds();
        self.admin_token_command(AdminRequest::InviteCreate { expire, target }, "!admin token issue --once".into());
    }

    /// Réponse du robot : le token devient un lien et un QR code, et son
    /// échéance est notée pour la révocation.
    pub(super) fn invite_created(&mut self, result: Result<Value, String>, expire: i64, target: InviteTarget) {
        self.admin.token_busy = false;
        let failed = |this: &mut Self, error: String| match &target {
            InviteTarget::Card => this.admin.invite.error = Some(error),
            InviteTarget::Space(_) => this.admin.asks.space.error = Some(error),
            InviteTarget::Reply { request, .. } => this.ask_reply_failed(request, error),
        };
        let reply = match result {
            Ok(value) => value["reply"].as_str().unwrap_or_default().to_owned(),
            Err(error) => {
                failed(self, error);
                return;
            }
        };
        let token = extract_issued_token(&reply).filter(|token| sion_matrix::jeton_valide(token));
        let (Some(token), Some(server)) = (token, own_server(self.user_id())) else {
            failed(self, t("gpui.adminWindow.invite.failed").into());
            return;
        };
        let space = target.space();
        let invitation = sion_matrix::Invitation {
            serveur: server,
            jeton: token.clone(),
            espace: space.clone(),
            expire: Some(expire),
        };
        let link = invitation.lien();
        let mut records = load_records(&self.backend.directory);
        records.retain(|record| record.token != token);
        records.push(InviteRecord { token: token.clone(), expire, space, used: None, admitted: None });
        save_records(&self.backend.directory, &records);
        if !self.admin.tokens.iter().any(|seen| seen.token == token) {
            self.admin.tokens.push(TokenInfo::new(token));
        }
        log::info!("[Sion][admin] invitation créée pour {}", invitation.serveur);
        match target {
            InviteTarget::Card => {
                let qr = crate::qr::image(link.as_bytes()).ok();
                self.admin.invite.created = Some(CreatedInvite { invitation, link, qr });
            }
            InviteTarget::Space(_) => {
                let qr = crate::qr::image(link.as_bytes()).ok();
                self.admin.asks.space.created = Some(CreatedInvite { invitation, link, qr });
            }
            InviteTarget::Reply { room, request, .. } => self.send_ask_reply(room, request, Some((link, expire))),
        }
        #[cfg(debug_assertions)]
        let preview = self.preview_mode;
        #[cfg(not(debug_assertions))]
        let preview = false;
        if !preview && !self.admin.tokens_loading {
            self.admin_tokens_read();
        }
    }

    fn invite_slot(&mut self, slot: InviteSlot) -> &mut InviteState {
        match slot {
            InviteSlot::Admin => &mut self.admin.invite,
            InviteSlot::Space => &mut self.admin.asks.space,
        }
    }

    pub(in crate::ui) fn copy_invite(&mut self, slot: InviteSlot, cx: &mut Context<Self>) {
        let Some(link) = self.invite_slot(slot).created.as_ref().map(|created| created.link.clone()) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(link));
        self.invite_slot(slot).copied = true;
        cx.notify();
    }

    /// L'application de mail du système s'ouvre avec le message prêt ; il ne
    /// reste qu'à saisir l'adresse.
    pub(in crate::ui) fn mail_invite(&mut self, slot: InviteSlot, cx: &mut Context<Self>) {
        let Some(created) = &self.invite_slot(slot).created else {
            return;
        };
        let (server, link, expire) = (created.invitation.serveur.clone(), created.link.clone(), created.invitation.expire);
        open_invite_mail(&server, &link, expire, cx);
    }

    /// Nouvelle validation dans `space` : l'invitation utilisée pour cet
    /// espace est attribuée, elle ne sera plus proposée.
    pub(in crate::ui) fn invite_admitted(&mut self, space: &str, user: &str) {
        let mut records = load_records(&self.backend.directory);
        if mark_admitted(&mut records, space, user) {
            save_records(&self.backend.directory, &records);
        }
    }

    /// Espace proposé pour valider un compte (voir `suggested_space`).
    pub(super) fn invite_suggestion(&self) -> Option<(String, i64)> {
        let spaces: Vec<&str> = self
            .rooms
            .iter()
            .filter(|room| room.is_space && room.membership == "join")
            .map(|room| room.id.as_str())
            .collect();
        suggested_space(&load_records(&self.backend.directory), &spaces)
    }

    /// Après chaque lecture de la liste : révoque une invitation échue (la
    /// suivante attend la relecture qui suit la révocation).
    pub(super) fn revoke_expired_invitations(&mut self) {
        if self.admin.token_busy {
            return;
        }
        let listed: Vec<&str> = self.admin.tokens.iter().map(|info| info.token.as_str()).collect();
        let (kept, due) = sweep(load_records(&self.backend.directory), &listed, chrono::Utc::now().timestamp());
        save_records(&self.backend.directory, &kept);
        if let Some(token) = due.into_iter().find(|token| sion_matrix::jeton_valide(token)) {
            log::info!("[Sion][admin] invitation échue : token révoqué");
            self.admin_token_command(AdminRequest::InviteExpire(token.clone()), format!("!admin token revoke {token}"));
        }
    }

    /// Lien prêt : QR code, échéance, lien, puis Copier, Mail et « Nouvelle
    /// invitation » (actions propres à chaque emplacement).
    #[allow(clippy::too_many_arguments)]
    pub(in crate::ui) fn invite_card(
        &self,
        prefix: &str,
        title: &str,
        link: &str,
        qr: Option<&Arc<gpui::RenderImage>>,
        expire: Option<i64>,
        copied: bool,
        actions: [Option<UiAction>; 3],
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let date = expire.and_then(crate::ui::login::invitation_date).unwrap_or_default();
        let mut code = div()
            .relative()
            .size(px(148.))
            .flex_shrink_0()
            .rounded(px(12.))
            .overflow_hidden()
            .bg(gpui::white());
        if let Some(image) = qr {
            code = code.child(img(image.clone()).size_full().object_fit(ObjectFit::Contain));
        }
        let [copy, mail, another] = actions;
        let mut buttons = div().flex().flex_wrap().gap(px(8.));
        if let Some(action) = copy {
            buttons = buttons.child(self.kit_button(
                format!("{prefix}-copy"),
                if copied { t("gpui.adminWindow.invite.copied") } else { t("gpui.adminWindow.invite.copy") },
                action,
                KitButton::Accent,
                true,
                cx,
            ));
        }
        if let Some(action) = mail {
            buttons = buttons.child(self.kit_button(
                format!("{prefix}-mail"),
                t("gpui.adminWindow.invite.mail"),
                action,
                KitButton::Ghost,
                true,
                cx,
            ));
        }
        if let Some(action) = another {
            buttons = buttons.child(self.kit_button(
                format!("{prefix}-new"),
                t("gpui.adminWindow.invite.another"),
                action,
                KitButton::Ghost,
                true,
                cx,
            ));
        }
        let details = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.green)
                    .child(Icon::new(IconName::Check).size(px(15.)))
                    .child(title.to_owned()),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(t_args("gpui.adminWindow.invite.validUntil", &[("date", date)])),
            )
            .child(
                div()
                    .relative()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .bg(p.card)
                    .text_size(px(11.))
                    .text_color(p.text)
                    .line_height(relative(1.35))
                    .child(link.to_owned())
                    .child(self.record_bounds(&format!("{prefix}-link"))),
            )
            .child(buttons);
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .gap(px(14.))
                    .items_start()
                    .child(code.child(self.record_bounds(&format!("{prefix}-qr"))))
                    .child(details),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .line_height(relative(1.4))
                    .text_color(p.outline)
                    .child(t("gpui.adminWindow.invite.scanHint")),
            )
    }

    /// Carte « Inviter quelqu'un » de la rubrique Inscriptions.
    pub(super) fn admin_invite_section(&mut self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let open = self.admin.invite.open;
        let mut section = div().flex().flex_col().gap(px(6.)).child(self.admin_caption_row(
            t("gpui.adminWindow.invite.title").to_owned(),
            vec![self
                .kit_button(
                    "admin-invite-toggle",
                    if open { t("gpui.adminWindow.invite.close") } else { t("gpui.adminWindow.invite.open") },
                    UiAction::AdminInvite,
                    if open { KitButton::Ghost } else { KitButton::Accent },
                    true,
                    cx,
                )
                .into_any_element()],
        ));
        if !open {
            return section.child(self.kit_note(t("gpui.adminWindow.invite.explanation")));
        }
        let mut panel = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(14.))
            .rounded(px(14.))
            .bg(p.high)
            .child(self.record_bounds("admin-invite-panel"));
        if let Some(created) = &self.admin.invite.created {
            panel = panel.child(self.invite_card(
                "admin-invite",
                t("gpui.adminWindow.invite.ready"),
                &created.link,
                created.qr.as_ref(),
                created.invitation.expire,
                self.admin.invite.copied,
                [
                    Some(UiAction::AdminInviteCopy),
                    Some(UiAction::AdminInviteMail),
                    Some(UiAction::AdminInviteNew),
                ],
                cx,
            ));
        } else {
            let segments = InviteDuration::ALL
                .into_iter()
                .map(|duration| Segment {
                    id: format!("admin-invite-{}", duration.key()),
                    label: duration.label().to_owned(),
                    action: UiAction::AdminInviteDuration(duration),
                    on: self.admin.invite.duration == duration,
                })
                .collect();
            panel = panel
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(t("gpui.adminWindow.invite.duration")),
                )
                .child(self.kit_segmented("admin-invite-duration", segments, true, cx))
                .child(
                    div()
                        .text_size(px(11.))
                        .line_height(relative(1.4))
                        .text_color(p.outline)
                        .child(t("gpui.adminWindow.invite.onceHelp")),
                );
            if let Some(error) = &self.admin.invite.error {
                panel = panel.child(div().text_size(px(12.)).text_color(p.error).child(error.clone()));
            }
            panel = panel.child(
                div().flex().justify_end().child(self.kit_button(
                    "admin-invite-create",
                    if self.admin.token_busy {
                        t("gpui.adminWindow.invite.creating")
                    } else {
                        t("gpui.adminWindow.invite.create")
                    },
                    UiAction::AdminInviteCreate,
                    KitButton::Accent,
                    !self.admin.token_busy,
                    cx,
                )),
            );
        }
        section = section.child(panel);
        section
    }

    #[cfg(debug_assertions)]
    pub(super) fn invite_status(&self) -> Value {
        json!({
            "open": self.admin.invite.open,
            "duration": self.admin.invite.duration.key(),
            "created": self.admin.invite.created.as_ref().map(|created| json!({
                "link": created.link,
                "qr": created.qr.is_some(),
            })),
            "copied": self.admin.invite.copied,
            "error": self.admin.invite.error,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{mail_link, mark_admitted, own_server, space_address, suggested_space, sweep, InviteRecord};

    fn record(token: &str, expire: i64, space: Option<&str>) -> InviteRecord {
        InviteRecord { token: token.into(), expire, space: space.map(str::to_owned), used: None, admitted: None }
    }

    #[test]
    fn expired_invitations_still_listed_are_revoked_and_vanished_ones_forgotten() {
        let records = vec![record("echue", 100, None), record("valable", 300, None), record("utilisee", 100, None)];
        let (kept, due) = sweep(records, &["echue", "valable"], 200);
        assert_eq!(due, vec!["echue".to_owned()]);
        assert_eq!(kept.iter().map(|r| r.token.as_str()).collect::<Vec<_>>(), vec!["echue", "valable"]);
    }

    #[test]
    fn a_space_invitation_gone_before_its_expiry_was_used_and_is_suggested() {
        let records = vec![
            record("jeux", 1_000, Some("!jeux:s")),
            record("revoquee", 100, Some("!vieux:s")),
            record("sans-espace", 1_000, None),
            record("musique", 1_000, Some("!musique:s")),
        ];
        let (kept, due) = sweep(records, &["musique"], 200);
        assert!(due.is_empty());
        assert_eq!(kept.iter().map(|r| r.token.as_str()).collect::<Vec<_>>(), vec!["jeux", "musique"]);
        assert_eq!(kept[0].used, Some(200));
        // Une seconde lecture garde la date de la première.
        let (mut kept, _) = sweep(kept, &[], 500);
        assert_eq!(kept[0].used, Some(200));
        assert_eq!(kept[1].used, Some(500));
        // L'espace rejoint le plus récent l'emporte ; un espace quitté non.
        assert_eq!(suggested_space(&kept, &["!jeux:s", "!musique:s"]).map(|(space, _)| space).as_deref(), Some("!musique:s"));
        assert_eq!(suggested_space(&kept, &["!jeux:s"]).map(|(space, _)| space).as_deref(), Some("!jeux:s"));
        assert!(mark_admitted(&mut kept, "!musique:s", "@lea:s"));
        assert!(!mark_admitted(&mut kept, "!musique:s", "@paul:s"));
        assert_eq!(suggested_space(&kept, &["!jeux:s", "!musique:s"]).map(|(space, _)| space).as_deref(), Some("!jeux:s"));
        // Attribuée, la fiche s'oublie ; utilisée depuis plus de 30 jours aussi.
        let (kept, _) = sweep(kept, &[], 500 + 31 * 24 * 3600);
        assert!(kept.is_empty());
    }

    #[test]
    fn the_space_address_joins_through_its_server_and_the_invitation_server() {
        assert_eq!(
            space_address("!jeux:autre.org", "sionchat.fr"),
            "https://matrix.to/#/%21jeux%3Aautre.org?via=autre.org&via=sionchat.fr"
        );
        assert_eq!(space_address("!jeux:sionchat.fr", "sionchat.fr"), "https://matrix.to/#/%21jeux%3Asionchat.fr?via=sionchat.fr");
        assert_eq!(space_address("!opaque", "sionchat.fr"), "https://matrix.to/#/%21opaque?via=sionchat.fr");
    }

    #[test]
    fn the_mail_link_has_no_recipient_and_encodes_lines() {
        assert_eq!(
            mail_link("Invitation sur Sion", "Salut !\nLien : https://x.fr/#/a?b=c&d=e"),
            "mailto:?subject=Invitation%20sur%20Sion&body=Salut%20%21%0D%0ALien%20%3A%20https%3A%2F%2Fx.fr%2F%23%2Fa%3Fb%3Dc%26d%3De"
        );
    }

    #[test]
    fn the_invitation_server_is_the_account_server() {
        assert_eq!(own_server("@flamme:sionchat.fr").as_deref(), Some("sionchat.fr"));
        assert_eq!(own_server("@flamme:"), None);
        assert_eq!(own_server(""), None);
    }
}
