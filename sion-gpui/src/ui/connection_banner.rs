//! Connection state banner.
//!
//! It only shows a degraded state: Matrix first (error, then resumption),
//! LiveKit next and only in a voice room. Placed at the top of the window,
//! opaque, without any clickable area: it must never intercept a click.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BandeauConnexion {
    ServeurPerdu,
    ServeurReconnexion,
    VocalReconnexion,
}

/// Priority of the banner: Matrix (error then resumption), then LiveKit only
/// when a voice session is really established.
pub(super) fn bandeau_connexion(
    etat: &EtatConnexion,
    restauration: bool,
    session_ouverte: bool,
    vocal_connecte: bool,
    vocal_reconnexion: bool,
) -> Option<BandeauConnexion> {
    match etat {
        EtatConnexion::Erreur { .. } if session_ouverte => Some(BandeauConnexion::ServeurPerdu),
        EtatConnexion::Connexion if restauration => Some(BandeauConnexion::ServeurReconnexion),
        _ if vocal_connecte && vocal_reconnexion => Some(BandeauConnexion::VocalReconnexion),
        _ => None,
    }
}

/// The workspace stays displayed as long as a session is known: a network cut
/// does not bring the sign-in form back. An unknown identity (offline start,
/// never connected in this process) keeps the form, for lack of an account to
/// show.
pub(super) fn affiche_espace(
    etat: &EtatConnexion,
    session_ouverte: bool,
    identite_connue: bool,
) -> bool {
    matches!(etat, EtatConnexion::Connecte { .. })
        || (session_ouverte
            && identite_connue
            && !matches!(etat, EtatConnexion::Deconnecte))
}

/// The global toast only serves a connection or sign-in attempt: a
/// synchronisation error on an existing session is carried by the banner.
pub(super) fn toast_erreur_connexion(
    login_busy: bool,
    restauration: bool,
    session_ouverte: bool,
) -> bool {
    login_busy && !restauration && !session_ouverte
}

impl SionApp {
    /// Paints the banner over the content. No identifier, no listener, no
    /// `.occlude()`: the strip lets the clicks through.
    pub(super) fn render_connection_banner(&mut self) -> AnyElement {
        let (vocal_connecte, vocal_reconnexion) = (self.voice.connected, self.voice.reconnecting);
        let Some(bandeau) = bandeau_connexion(
            &self.connection,
            self.restoring,
            self.session_ouverte,
            vocal_connecte,
            vocal_reconnexion,
        ) else {
            return div().into_any_element();
        };
        let p = self.palette;
        let (fond, encre, pastille, cle) = match bandeau {
            BandeauConnexion::ServeurPerdu => (
                p.error_container,
                p.error,
                p.error,
                "gpui.ui.connection_server_lost",
            ),
            BandeauConnexion::ServeurReconnexion => (
                p.tertiary_container,
                p.on_tertiary_container,
                p.tertiary,
                "gpui.ui.connection_server_reconnecting",
            ),
            BandeauConnexion::VocalReconnexion => (
                p.tertiary_container,
                p.on_tertiary_container,
                p.tertiary,
                "gpui.ui.connection_voice_reconnecting",
            ),
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .px(px(16.))
            .py(px(8.))
            .bg(fond)
            .text_color(encre)
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .child(
                div()
                    .flex_shrink_0()
                    .size(px(8.))
                    .rounded_full()
                    .bg(pastille),
            )
            .child(div().child(t(cle)))
            .child(self.record_bounds("connection-banner"))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{affiche_espace, bandeau_connexion, toast_erreur_connexion, BandeauConnexion};
    use sion_matrix::EtatConnexion;

    fn erreur() -> EtatConnexion {
        EtatConnexion::Erreur {
            message: "serveur injoignable".into(),
        }
    }

    #[test]
    fn le_bandeau_suit_les_priorites_de_tauri() {
        assert_eq!(
            bandeau_connexion(&erreur(), false, true, true, true),
            Some(BandeauConnexion::ServeurPerdu)
        );
        assert_eq!(
            bandeau_connexion(&EtatConnexion::Connexion, true, false, true, true),
            Some(BandeauConnexion::ServeurReconnexion)
        );
        assert_eq!(
            bandeau_connexion(
                &EtatConnexion::Connecte {
                    utilisateur: "@a:b".into(),
                    appareil: "X".into(),
                    navigateur: false
                },
                false,
                true,
                true,
                true
            ),
            Some(BandeauConnexion::VocalReconnexion)
        );
        assert_eq!(
            bandeau_connexion(&EtatConnexion::Connexion, false, false, false, false),
            None
        );
        // Sign-in error without a session: neither a banner nor a duplicate of
        // the toast.
        assert_eq!(
            bandeau_connexion(&erreur(), false, false, false, false),
            None
        );
    }

    #[test]
    fn l_espace_suit_la_session_comme_tauri() {
        assert!(affiche_espace(
            &EtatConnexion::Connecte {
                utilisateur: "@a:b".into(),
                appareil: "X".into(),
                navigateur: false
            },
            false,
            false
        ));
        // Network cut: open session and known identity, the workspace stays.
        assert!(affiche_espace(&erreur(), true, true));
        // Reconnection: same thing.
        assert!(affiche_espace(&EtatConnexion::Connexion, true, true));
        // Failed sign-in: no open session, the form comes back.
        assert!(!affiche_espace(&erreur(), false, true));
        // Explicit sign-out: the form, even when the session lingers.
        assert!(!affiche_espace(&EtatConnexion::Deconnecte, true, true));
        // Offline start, never connected: form.
        assert!(!affiche_espace(&erreur(), true, false));
    }

    #[test]
    fn le_toast_ne_double_que_les_tentatives_sans_session() {
        assert!(toast_erreur_connexion(true, false, false));
        assert!(!toast_erreur_connexion(true, true, false));
        assert!(!toast_erreur_connexion(false, false, true));
        assert!(!toast_erreur_connexion(true, false, true));
    }
}
