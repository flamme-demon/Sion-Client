//! Bandeau d'état de connexion (ConnectionStatusBanner.tsx).
//!
//! Il ne s'affiche que dégradé : Matrix d'abord (erreur, puis reprise), LiveKit
//! ensuite et seulement en vocal. Posé en haut de la fenêtre, opaque, sans
//! aucune zone cliquable : il ne doit jamais intercepter un clic.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BandeauConnexion {
    ServeurPerdu,
    ServeurReconnexion,
    VocalReconnexion,
}

/// Priorité du bandeau, identique à Tauri : Matrix (erreur puis reprise), puis
/// LiveKit uniquement si une session vocale est réellement établie.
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

/// L'espace de travail reste affiché tant qu'une session est connue : Tauri ne
/// rend `<LoginPage/>` que sans `credentials`, pas sur une coupure réseau. Une
/// identité inconnue (lancement hors ligne, jamais connecté dans ce processus)
/// garde le formulaire, faute de compte à montrer.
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

/// Le toast global ne sert qu'à une tentative de connexion ou de login : une
/// erreur de synchro sur une session existante est portée par le bandeau.
pub(super) fn toast_erreur_connexion(
    login_busy: bool,
    restauration: bool,
    session_ouverte: bool,
) -> bool {
    login_busy && !restauration && !session_ouverte
}

impl SionApp {
    /// Peint le bandeau au-dessus du contenu. Aucun identifiant, aucun
    /// écouteur, aucun `.occlude()` : la bande laisse passer les clics.
    pub(super) fn render_connection_banner(&mut self) -> AnyElement {
        #[cfg(feature = "native-voice")]
        let (vocal_connecte, vocal_reconnexion) = (self.voice.connected, self.voice.reconnecting);
        #[cfg(not(feature = "native-voice"))]
        let (vocal_connecte, vocal_reconnexion) = (false, false);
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
        // Erreur de login sans session : ni bandeau ni doublon du toast.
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
        // Coupure réseau : session ouverte et identité connue, l'espace reste.
        assert!(affiche_espace(&erreur(), true, true));
        // Reconnexion : même chose.
        assert!(affiche_espace(&EtatConnexion::Connexion, true, true));
        // Login raté : aucune session ouverte, le formulaire revient.
        assert!(!affiche_espace(&erreur(), false, true));
        // Déconnexion explicite : le formulaire, même si la session traîne.
        assert!(!affiche_espace(&EtatConnexion::Deconnecte, true, true));
        // Lancement hors ligne, jamais connecté : formulaire.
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
