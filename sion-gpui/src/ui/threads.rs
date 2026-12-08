//! Fils de discussion (`m.thread`), affichage « Conversation » : les réponses
//! d'un fil restent dans le salon, à leur heure, avec le nom du fil au-dessus
//! de la bulle ; le message de départ porte une ligne « N réponses dans ce
//! fil ». Le moteur (`sion_matrix::DansFil`, `ResumeFil`) fournit la place de
//! chaque message ; « Répondre » garde la réponse dans son fil, côté moteur.
use super::*;

/// Longueur maximale de l'extrait du message de départ, en caractères.
const EXTRAIT_MAX: usize = 40;

/// Fil où part une réponse à `target`, d'après les messages chargés : celui
/// de la cible, ou celui qu'elle a lancé. Même règle que le moteur
/// (`racine_de_reponse`), pour l'indication de la saisie et l'écho local.
pub(super) fn reply_thread(target: &Message) -> Option<sion_matrix::DansFil> {
    if let Some(thread) = &target.thread {
        return Some(sion_matrix::DansFil {
            falling_back: false,
            ..thread.clone()
        });
    }
    target
        .thread_summary
        .as_ref()
        .map(|_| sion_matrix::DansFil {
            root_id: target.event_id.clone(),
            root_sender_id: Some(target.sender_id.clone()),
            root_user: Some(target.user.clone()),
            root_text: Some(pins::plain_preview(&target.text)).filter(|text| !text.is_empty()),
            falling_back: false,
        })
}

/// Extrait d'une ligne, coupé au mot quand c'est possible.
fn extrait(text: &str) -> String {
    let plat = pins::plain_preview(text);
    let plat = plat.split_whitespace().collect::<Vec<_>>().join(" ");
    if plat.chars().count() <= EXTRAIT_MAX {
        return plat;
    }
    let coupe: String = plat.chars().take(EXTRAIT_MAX).collect();
    let coupe = match coupe.rfind(' ') {
        Some(espace) if espace > EXTRAIT_MAX / 2 => coupe[..espace].to_owned(),
        _ => coupe,
    };
    format!("{}…", coupe.trim_end())
}

/// Nom de l'auteur du départ du fil, s'il est connu.
fn root_name(thread: &sion_matrix::DansFil) -> Option<String> {
    thread
        .root_user
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .map(str::to_owned)
}

/// Libellé du fil au-dessus d'une réponse.
fn tag_label(language: &str, thread: &sion_matrix::DansFil) -> String {
    match root_name(thread) {
        Some(name) => crate::i18n::args_in(language, "gpui.threads.tag", &[("name", name)]),
        None => crate::i18n::in_language(language, "gpui.threads.tagUnknown").to_owned(),
    }
}

/// « 4 réponses dans ce fil · dernière à 09:41 ».
fn summary_label(language: &str, count: usize, latest: &str) -> String {
    let count = crate::i18n::args_in(
        language,
        "gpui.threads.summary",
        &[("count", count.to_string())],
    );
    if latest.is_empty() {
        return count;
    }
    let latest = crate::i18n::args_in(language, "gpui.threads.latest", &[("time", latest.to_owned())]);
    format!("{count} · {latest}")
}

/// Indication sous la cible d'une réponse, dans la saisie.
pub(super) fn composer_hint(language: &str, thread: &sion_matrix::DansFil) -> String {
    match root_name(thread) {
        Some(name) => crate::i18n::args_in(language, "gpui.threads.composerHint", &[("name", name)]),
        None => crate::i18n::in_language(language, "gpui.threads.composerHintUnknown").to_owned(),
    }
}

impl SionApp {
    /// Nom du fil au-dessus de la bulle ; un clic mène au message de départ.
    pub(super) fn thread_tag(
        &self,
        message_id: &str,
        thread: &sion_matrix::DansFil,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let action = UiAction::Jump(thread.root_id.clone());
        div()
            .id(SharedString::from(format!("thread-tag-{message_id}")))
            .relative()
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("thread-tag-{message_id}")))
            })
            .flex()
            .items_center()
            .gap(px(5.))
            .px_1()
            .mb_1()
            .max_w_full()
            .min_w_0()
            .text_size(px(11.))
            .text_color(p.accent)
            .cursor_pointer()
            .hover(|d| d.underline())
            .child(Icon::new(IconName::MessageCircle).size(px(12.)))
            .child(div().flex_shrink_0().child(tag_label(crate::i18n::language(), thread)))
            .children(thread.root_text.as_deref().map(|text| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(p.muted)
                    .child(format!("« {} »", extrait(text)))
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.act(action.clone(), window, cx)
            }))
    }

    /// Ligne sous le message de départ ; un clic mène à la dernière réponse.
    pub(super) fn thread_summary_line(
        &self,
        message_id: &str,
        summary: &sion_matrix::ResumeFil,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let latest = chrono::DateTime::from_timestamp_millis(summary.latest_ts)
            .map(|date| date.with_timezone(&chrono::Local).format("%H:%M").to_string())
            .unwrap_or_default();
        let action = UiAction::Jump(summary.latest_event_id.clone());
        div()
            .id(SharedString::from(format!("thread-summary-{message_id}")))
            .relative()
            .when(self.preview_mode, |d| {
                d.child(self.record_bounds(&format!("thread-summary-{message_id}")))
            })
            .mt_1()
            .px_1()
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.accent)
            .cursor_pointer()
            .hover(|d| d.underline())
            .child(summary_label(crate::i18n::language(), summary.count, &latest))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.act(action.clone(), window, cx)
            }))
    }
}

#[cfg(test)]
mod tests {
    // Pas de `use super::*` : la glob de `gpui` y ferait de `#[test]` la
    // macro de GPUI.
    use super::{composer_hint, extrait, reply_thread, summary_label, tag_label, EXTRAIT_MAX};
    use sion_matrix::Message;

    fn message(id: &str, user: &str, text: &str) -> Message {
        Message {
            id: id.into(),
            event_id: id.into(),
            transaction_id: None,
            sender_id: format!("@{}:hs", user.to_lowercase()),
            user: user.into(),
            role: "user",
            avatar_url: None,
            ts: 0,
            text: text.into(),
            formatted_body: None,
            msgtype: Some("m.text".into()),
            attachments: None,
            edited: None,
            reply_to: None,
            reactions: None,
            poll: None,
            thread: None,
            thread_summary: None,
        }
    }

    #[test]
    fn reponse_a_un_message_ordinaire_reste_hors_fil() {
        assert_eq!(reply_thread(&message("$a", "Sam", "ce soir ?")), None);
    }

    #[test]
    fn reponse_a_une_reponse_de_fil_va_dans_son_fil() {
        let mut lou = message("$lou", "Lou", "chez moi aussi");
        lou.thread = Some(sion_matrix::DansFil {
            root_id: "$racine".into(),
            root_sender_id: Some("@camille:hs".into()),
            root_user: Some("Camille".into()),
            root_text: Some("Salut !".into()),
            falling_back: true,
        });
        let fil = reply_thread(&lou).unwrap();
        assert_eq!((fil.root_id.as_str(), fil.root_user.as_deref()), ("$racine", Some("Camille")));
        // Une réponse choisie est une vraie réponse, jamais un repli.
        assert!(!fil.falling_back);
    }

    #[test]
    fn reponse_au_depart_d_un_fil_va_dans_ce_fil() {
        let mut racine = message("$racine", "Camille", "Salut **tout le monde**");
        racine.thread_summary = Some(sion_matrix::ResumeFil {
            count: 4,
            participants: vec!["@alex:hs".into()],
            latest_event_id: "$z".into(),
            latest_ts: 0,
        });
        let fil = reply_thread(&racine).unwrap();
        assert_eq!(fil.root_id, "$racine");
        assert_eq!(fil.root_user.as_deref(), Some("Camille"));
    }

    #[test]
    fn extrait_coupe_au_mot() {
        assert_eq!(extrait("Salut !"), "Salut !");
        let long = "Quelqu’un a testé la nouvelle version de Sion ce matin avant le café ?";
        let coupe = extrait(long);
        assert!(coupe.ends_with('…') && coupe.chars().count() <= EXTRAIT_MAX + 1, "{coupe}");
        assert!(long.starts_with(coupe.trim_end_matches('…')), "{coupe}");
    }

    #[test]
    fn libelles_en_francais_et_en_anglais() {
        assert_eq!(summary_label("fr", 1, "09:41"), "1 réponse dans ce fil · dernière à 09:41");
        assert_eq!(summary_label("fr", 4, ""), "4 réponses dans ce fil");
        assert_eq!(summary_label("en", 1, ""), "1 reply in this thread");
        assert_eq!(summary_label("en", 4, "09:41"), "4 replies in this thread · last at 09:41");
        let mut fil = sion_matrix::DansFil {
            root_id: "$r".into(),
            root_sender_id: None,
            root_user: Some("Camille".into()),
            root_text: None,
            falling_back: false,
        };
        assert_eq!(tag_label("fr", &fil), "Fil de Camille");
        assert_eq!(tag_label("en", &fil), "Camille’s thread");
        assert_eq!(composer_hint("fr", &fil), "Reste dans le fil de Camille");
        assert_eq!(composer_hint("en", &fil), "Stays in Camille’s thread");
        fil.root_user = None;
        assert_eq!(tag_label("fr", &fil), "Dans un fil");
        assert_eq!(composer_hint("en", &fil), "Stays in this thread");
    }
}
