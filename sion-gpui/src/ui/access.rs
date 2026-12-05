//! Accès « sur demande » côté modérateurs, partagé par les fenêtres de salon
//! et d'Espace : liste des demandes (Accepter = inviter, Refuser = expulser
//! l'adhésion `knock`) et visibilité dans l'annuaire du serveur.
use super::*;

/// Fenêtre qui affiche la section : ses mutations passent par
/// `room_mutate` ou `space_mutate`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AccessHost {
    Room,
    Space,
}

impl AccessHost {
    fn prefix(self) -> &'static str {
        match self {
            Self::Room => "roomdlg",
            Self::Space => "space",
        }
    }
}

/// Retire une demande traitée de la liste affichée, sans attendre la
/// relecture (la synchro peut avoir un temps de retard).
pub(super) fn drop_request(overview: &mut Value, key: &str, user: &str) {
    if let Some(requests) = overview.get_mut(key).and_then(Value::as_array_mut) {
        requests.retain(|request| request["userId"].as_str() != Some(user));
    }
}

/// Une version de salon accepte-t-elle cette règle ? `knock` arrive en v7,
/// `knock_restricted` en v10 ; une version non numérique (expérimentale)
/// est laissée au serveur.
pub(super) fn room_version_allows(version: &str, rule: &str) -> bool {
    let minimum = match rule {
        "knock" => 7,
        "knock_restricted" => 10,
        _ => return true,
    };
    version.trim().parse::<u32>().map_or(true, |v| v >= minimum)
}

impl SionApp {
    /// « Demandes d'accès » : une ligne par personne, avec son message.
    pub(super) fn render_access_requests(
        &self,
        host: AccessHost,
        requests: &[Value],
        can_answer: bool,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let prefix = host.prefix();
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(t_args(
                        "gpui.access.requestsTitle",
                        &[("count", requests.len().to_string())],
                    ))
                    .child(self.record_bounds(&format!("{prefix}-knock-title"))),
            );
        if requests.is_empty() {
            return section.child(
                div()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(t("gpui.access.requestsEmpty"))
                    .child(self.record_bounds(&format!("{prefix}-knock-empty"))),
            );
        }
        for (index, request) in requests.iter().enumerate() {
            let user = request["userId"].as_str().unwrap_or_default().to_owned();
            let name = request["displayName"].as_str().unwrap_or(&user).to_owned();
            let reason = request["reason"].as_str().unwrap_or_default().trim().to_owned();
            let mut text = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(12.)).text_color(p.text).child(name))
                .child(div().text_size(px(10.)).text_color(p.muted).child(user.clone()));
            if !reason.is_empty() {
                text = text.child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.text)
                        .italic()
                        .child(format!("« {reason} »")),
                );
            }
            let mut row = div()
                .relative()
                .flex()
                .items_center()
                .gap(px(8.))
                .p(px(8.))
                .rounded(px(10.))
                .bg(p.high)
                .child(text)
                .child(self.record_bounds(&format!("{prefix}-knock-{index}")));
            if can_answer {
                for (accept, label) in [
                    (true, t("gpui.access.accept")),
                    (false, t("gpui.access.decline")),
                ] {
                    let key = format!(
                        "{prefix}-knock-{}-{index}",
                        if accept { "accept" } else { "decline" }
                    );
                    let user = user.clone();
                    let control = key.clone();
                    let hover = if accept { self.hover_fill(p.accent) } else { p.highest };
                    row = row.child(
                        self.bare_control(SharedString::from(key.clone()), UiAction::Noop, cx)
                            .relative()
                            .px(px(10.))
                            .py(px(5.))
                            .rounded(px(8.))
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .hover(move |style| style.bg(hover))
                            .when(accept, |d| d.bg(p.accent).text_color(p.on_accent))
                            .when(!accept, |d| {
                                d.border_1().border_color(p.outline_variant).text_color(p.text)
                            })
                            .when(busy, |d| d.opacity(0.6))
                            .child(label)
                            .child(self.record_bounds(&key))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if !busy {
                                    this.access_answer(host, user.clone(), accept, &control, window, cx);
                                }
                            })),
                    );
                }
            }
            section = section.child(row);
        }
        section
    }

    /// « Visible dans Découvrir » : `visible` vaut `None` quand le serveur
    /// n'a pas répondu (l'interrupteur est alors caché).
    pub(super) fn render_directory_switch(
        &self,
        host: AccessHost,
        visible: bool,
        can_change: bool,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let key = format!("{}-directory", host.prefix());
        let control = key.clone();
        // Comme l'interrupteur des Paramètres : la piste garde sa teinte au
        // survol au lieu de passer au gris.
        let hover = if visible { self.hover_fill(p.accent) } else { p.highest };
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(12.)).text_color(p.text).child(t("gpui.access.directorySwitch")))
                    .child(div().text_size(px(11.)).text_color(p.muted).child(t("gpui.access.directorySwitchHelp"))),
            )
            .child(
                self.bare_control(SharedString::from(key.clone()), UiAction::Noop, cx)
                    .relative()
                    .w(px(44.))
                    .h(px(24.))
                    .rounded_full()
                    .bg(if visible { p.accent } else { p.high })
                    .hover(move |style| style.bg(hover))
                    .when(!can_change || busy, |d| d.opacity(0.5).cursor_default())
                    .child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .left(px(if visible { 23. } else { 3. }))
                            .size(px(18.))
                            .rounded_full()
                            .bg(if visible { p.on_accent } else { p.muted }),
                    )
                    .child(self.record_bounds(&key))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if can_change && !busy {
                            this.access_publish(host, !visible, &control, window, cx);
                        }
                    })),
            )
    }

    /// « Qui peut rejoindre l'Espace » : sur invitation ou sur demande. Les
    /// autres règles (publique, restreinte) restent affichées sans être
    /// proposées : elles se règlent à la création.
    pub(super) fn render_space_join_rule(
        &self,
        current: &str,
        can_change: bool,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = self.palette;
        let mut row = div().flex().flex_wrap().items_center().gap(px(6.));
        for (rule, label) in [
            ("invite", t("gpui.access.ruleInvite")),
            ("knock", t("gpui.access.ruleKnock")),
        ] {
            let selected = current == rule;
            let key = format!("space-join-{rule}");
            let hover = if selected { p.accent_container } else { p.highest };
            row = row.child(
                self.bare_control(SharedString::from(key.clone()), UiAction::Noop, cx)
                    .relative()
                    .px(px(12.))
                    .py(px(6.))
                    .rounded(px(10.))
                    .text_size(px(12.))
                    .hover(move |style| style.bg(hover))
                    .border_1()
                    .border_color(if selected { p.accent } else { p.outline_variant })
                    .bg(if selected { p.accent_container } else { p.high })
                    .text_color(if selected { p.accent } else { p.text })
                    .when(!can_change || busy, |d| d.opacity(0.6).cursor_default())
                    .child(label)
                    .child(self.record_bounds(&key))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if can_change && !busy && !selected {
                            this.space_mutate(
                                Mutation::RoomJoinRule,
                                String::new(),
                                json!({ "rule": rule }),
                                window,
                                cx,
                            );
                        }
                    })),
            );
        }
        let current_label = match current {
            "public" => Some(t("gpui.access.rulePublic")),
            "restricted" => Some(t("gpui.access.ruleRestricted")),
            "knock_restricted" => Some(t("gpui.access.ruleKnockRestricted")),
            _ => None,
        };
        let mut section = div().flex().flex_col().gap(px(6.)).child(row);
        if let Some(label) = current_label {
            section = section.child(
                div()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(t_args("gpui.access.currentRule", &[("rule", label.to_owned())])),
            );
        }
        section
    }

    fn access_answer(
        &mut self,
        host: AccessHost,
        user: String,
        accept: bool,
        control: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (host, accept) {
            (AccessHost::Room, true) => {
                self.room_mutate(Mutation::Invite, user, json!({ "knock": true }), control, window, cx)
            }
            (AccessHost::Room, false) => self.room_mutate(
                Mutation::Kick,
                user,
                json!({ "reason": "", "knock": true }),
                control,
                window,
                cx,
            ),
            (AccessHost::Space, true) => {
                self.space_mutate(Mutation::SpaceInvite, user, json!({ "knock": true }), window, cx)
            }
            (AccessHost::Space, false) => self.space_mutate(
                Mutation::Kick,
                user,
                json!({ "reason": "", "knock": true }),
                window,
                cx,
            ),
        }
    }

    fn access_publish(
        &mut self,
        host: AccessHost,
        visible: bool,
        control: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fields = json!({ "visible": visible });
        match host {
            AccessHost::Room => self.room_mutate(
                Mutation::DirectoryVisibility,
                String::new(),
                fields,
                control,
                window,
                cx,
            ),
            AccessHost::Space => {
                self.space_mutate(Mutation::DirectoryVisibility, String::new(), fields, window, cx)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{drop_request, room_version_allows};
    use serde_json::json;

    #[test]
    fn les_regles_sur_demande_suivent_la_version_du_salon() {
        assert!(!room_version_allows("6", "knock"));
        assert!(room_version_allows("7", "knock"));
        assert!(!room_version_allows("9", "knock_restricted"));
        assert!(room_version_allows("10", "knock_restricted"));
        assert!(room_version_allows("12", "knock_restricted"));
        assert!(room_version_allows("org.example.v42", "knock"));
        assert!(room_version_allows("1", "invite"));
    }

    #[test]
    fn une_demande_traitee_quitte_la_liste() {
        let mut overview = json!({"demandes": [{"userId": "@a:s"}, {"userId": "@b:s"}]});
        drop_request(&mut overview, "demandes", "@a:s");
        assert_eq!(overview["demandes"], json!([{"userId": "@b:s"}]));
    }
}
