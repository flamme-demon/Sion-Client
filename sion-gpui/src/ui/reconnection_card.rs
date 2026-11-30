//! Carte de reprise vocale (CarteReconnexion.tsx).
//!
//! Session perdue en cours de reprise : salon visé, numéro d'essai et bouton
//! d'abandon. En rail, la carte se réduit au point et au bouton, le texte
//! passant en infobulle.
use super::*;

/// Textes de la carte, purs : testables FR/EN sans dépendre de l'état global.
fn textes_reconnexion(language: &str, salon: Option<&str>, essai: u32) -> (String, Option<String>) {
    let nom = salon.unwrap_or("…").to_owned();
    let texte = crate::i18n::args_in(language, "voice.reconnectingTo", &[("salon", nom)]);
    let detail = (essai > 0).then(|| {
        crate::i18n::args_in(
            language,
            "voice.reconnectAttempt",
            &[("essai", essai.to_string())],
        )
    });
    (texte, detail)
}

impl SionApp {
    pub(super) fn render_reconnexion_card(
        &mut self,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(reprise) = self.voice.reprise.clone() else {
            return div().into_any_element();
        };
        let p = self.palette;
        let nom = self
            .rooms
            .iter()
            .find(|room| room.id == reprise.room)
            .map(|room| room.name.clone());
        let (texte, essai) =
            textes_reconnexion(crate::i18n::language(), nom.as_deref(), reprise.attempt);
        let point = div()
            .flex_shrink_0()
            .size(px(8.))
            .rounded_full()
            .bg(p.orange);
        let bouton = self
            .danger_control("voice-reconnect-cancel", UiAction::CancelVoiceReprise, cx)
            .p(px(7.))
            .child(Icon::new(IconName::PhoneOff).size(px(IconName::PhoneOff.pixels())))
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("voice.reconnectCancel")).build(window, cx)
            })
            .child(self.record_bounds("voice-reconnect-cancel"));
        if compact {
            let resume = match &essai {
                Some(essai) => format!("{texte} ({essai})"),
                None => texte.clone(),
            };
            return div()
                .id("voice-reconnect-card")
                .w_full()
                .flex_shrink_0()
                .py(px(8.))
                .rounded(px(12.))
                .bg(p.high)
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(resume.clone()).build(window, cx)
                })
                .child(point)
                .child(bouton)
                .into_any_element();
        }
        div()
            .w_full()
            .flex_shrink_0()
            .p(px(10.))
            .rounded(px(12.))
            .bg(p.high)
            .flex()
            .items_center()
            .gap(px(8.))
            .child(point)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(p.orange)
                            .text_ellipsis()
                            .child(texte),
                    )
                    .when_some(essai, |d, essai| {
                        d.child(div().text_size(px(11.)).text_color(p.muted).child(essai))
                    }),
            )
            .child(bouton)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::textes_reconnexion;

    #[test]
    fn les_textes_de_reprise_suivent_la_langue() {
        let (fr, essai) = textes_reconnexion("fr", Some("Général"), 2);
        assert_eq!(fr, "Reconnexion à Général…");
        assert_eq!(essai.as_deref(), Some("essai 2"));
        let (en, _) = textes_reconnexion("en", None, 0);
        assert!(en.starts_with("Reconnecting to"));
    }
}
