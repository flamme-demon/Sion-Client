//! Règles pures de réception des caméras distantes.
//!
//! Une caméra distante est identifiée par sa clé `camera:<identité>` **et**
//! par le SID de sa piste courante. Le SID est indispensable : après un
//! remplacement de piste (mute/unmute, republication LiveKit, réabonnement),
//! un `TrackUnsubscribed` ou un `TrackMuted` tardif porte l'ancien SID et ne
//! doit ni retirer la nouvelle image, ni rouvrir une tuile masquée. Ce module
//! ne connaît ni LiveKit ni GPUI : `voice.rs` exécute, l'UI lit `is_active`.
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
struct CameraTrack {
    sid: String,
    active: bool,
}

/// Ce que le moteur doit faire de la surface après un événement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraUpdate {
    /// Rien ne change (événement idempotent ou SID périmé).
    None,
    /// La caméra redevient visible : le prochain frame courant peut être peint.
    Show,
    /// La caméra ne doit plus être peinte : image, mailbox et PiP sont retirés.
    Hide,
}

#[derive(Default, Debug)]
pub struct CameraTracks {
    tracks: HashMap<String, CameraTrack>,
}

impl CameraTracks {
    /// Abonnement (ou réabonnement) d'une caméra. `active` reflète l'état mute
    /// initial de la publication : une caméra déjà coupée n'affiche rien et
    /// ne démarre pas de pompe tant qu'aucun `TrackUnmuted` n'est arrivé.
    pub fn subscribed(&mut self, key: &str, sid: &str, active: bool) -> CameraUpdate {
        match self.tracks.get(key) {
            Some(track) if track.sid == sid => {
                if track.active == active {
                    CameraUpdate::None
                } else {
                    if let Some(track) = self.tracks.get_mut(key) {
                        track.active = active;
                    }
                    if active {
                        CameraUpdate::Show
                    } else {
                        CameraUpdate::Hide
                    }
                }
            }
            Some(track) => {
                let was_active = track.active;
                self.tracks.insert(
                    key.to_owned(),
                    CameraTrack {
                        sid: sid.to_owned(),
                        active,
                    },
                );
                if active {
                    CameraUpdate::Show
                } else if was_active {
                    CameraUpdate::Hide
                } else {
                    CameraUpdate::None
                }
            }
            None => {
                self.tracks.insert(
                    key.to_owned(),
                    CameraTrack {
                        sid: sid.to_owned(),
                        active,
                    },
                );
                if active {
                    CameraUpdate::Show
                } else {
                    CameraUpdate::None
                }
            }
        }
    }

    /// Coupure annoncée pour ce SID. Un mute d'une piste remplacée est ignoré.
    pub fn muted(&mut self, key: &str, sid: &str) -> CameraUpdate {
        match self.tracks.get_mut(key) {
            Some(track) if track.sid == sid && track.active => {
                track.active = false;
                CameraUpdate::Hide
            }
            _ => CameraUpdate::None,
        }
    }

    /// Démutage de ce SID. Un démutage d'une piste remplacée est ignoré : il
    /// ne doit pas réafficher la nouvelle caméra sans frame courante.
    pub fn unmuted(&mut self, key: &str, sid: &str) -> CameraUpdate {
        match self.tracks.get_mut(key) {
            Some(track) if track.sid == sid && !track.active => {
                track.active = true;
                CameraUpdate::Show
            }
            _ => CameraUpdate::None,
        }
    }

    /// Désabonnement de ce SID. Retourne `Hide` seulement si la piste retirée
    /// était la piste courante et visible ; un désabonnement tardif de
    /// l'ancienne piste ne touche pas la nouvelle.
    pub fn unsubscribed(&mut self, key: &str, sid: &str) -> CameraUpdate {
        match self.tracks.get(key) {
            Some(track) if track.sid == sid => {
                let active = track.active;
                self.tracks.remove(key);
                if active {
                    CameraUpdate::Hide
                } else {
                    CameraUpdate::None
                }
            }
            _ => CameraUpdate::None,
        }
    }

    /// LiveKit a republié la piste avec un nouveau SID après une reconnexion.
    /// Seule la piste courante est mise à jour ; l'ancien SID devient périmé.
    #[allow(dead_code)] // Règle pure testée ; le republish local passe par `Camera.sid`.
    pub fn republished(&mut self, key: &str, previous_sid: &str, new_sid: &str) -> bool {
        match self.tracks.get_mut(key) {
            Some(track) if track.sid == previous_sid => {
                track.sid = new_sid.to_owned();
                true
            }
            _ => false,
        }
    }

    /// Fin de session : aucune caméra ne survit au départ.
    pub fn forget_all(&mut self) {
        self.tracks.clear();
    }

    /// Pair déconnecté : oublie sa caméra, même masquée.
    pub fn forget(&mut self, key: &str) -> bool {
        self.tracks.remove(key).is_some()
    }

    /// Vrai si une frame de cette caméra peut encore être peinte : la piste
    /// courante est abonnée et non coupée. Une frame restée dans la mailbox ou
    /// en transit sur l'UI/PiP au moment du mute est ainsi rejetée.
    pub fn is_active(&self, key: &str) -> bool {
        self.tracks.get(key).is_some_and(|track| track.active)
    }

    #[cfg(test)]
    fn current_sid(&self, key: &str) -> Option<&str> {
        self.tracks.get(key).map(|track| track.sid.as_str())
    }

    /// Fixture graphique uniquement : installe un SID et son état mute sans
    /// passer par un transport LiveKit (aucun compte ni appel réel).
    #[cfg(debug_assertions)]
    pub fn preview_set(&mut self, key: &str, sid: &str, active: bool) {
        self.tracks.insert(
            key.to_owned(),
            CameraTrack {
                sid: sid.to_owned(),
                active,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{CameraTracks, CameraUpdate};

    const KEY: &str = "camera:@alice:sion.test";

    #[test]
    fn une_camera_deja_coupee_ne_peint_rien_avant_la_premiere_frame_courante() {
        let mut tracks = CameraTracks::default();
        assert_eq!(
            tracks.subscribed(KEY, "sid-1", false),
            CameraUpdate::None,
            "un mute initial ne doit pas demander d'affichage"
        );
        assert!(!tracks.is_active(KEY), "aucune frame ne doit passer");
        assert_eq!(tracks.unmuted(KEY, "sid-1"), CameraUpdate::Show);
        assert!(tracks.is_active(KEY), "la frame suivant le démutage passe");
    }

    #[test]
    fn un_mute_tardif_d_une_ancienne_piste_ne_masque_pas_la_nouvelle() {
        let mut tracks = CameraTracks::default();
        assert_eq!(tracks.subscribed(KEY, "sid-1", true), CameraUpdate::Show);
        // Remplacement de piste : le nouveau SID devient le courant.
        assert_eq!(tracks.subscribed(KEY, "sid-2", true), CameraUpdate::Show);
        assert_eq!(tracks.current_sid(KEY), Some("sid-2"));
        assert_eq!(
            tracks.muted(KEY, "sid-1"),
            CameraUpdate::None,
            "le mute de l'ancienne piste est ignoré"
        );
        assert!(tracks.is_active(KEY));
        assert_eq!(
            tracks.unsubscribed(KEY, "sid-1"),
            CameraUpdate::None,
            "le désabonnement de l'ancienne piste est ignoré"
        );
        assert_eq!(tracks.current_sid(KEY), Some("sid-2"));
    }

    #[test]
    fn le_mute_du_sid_courant_retire_la_tuile_et_bloque_les_frames_en_transit() {
        let mut tracks = CameraTracks::default();
        assert_eq!(tracks.subscribed(KEY, "sid-1", true), CameraUpdate::Show);
        assert_eq!(tracks.muted(KEY, "sid-1"), CameraUpdate::Hide);
        assert!(!tracks.is_active(KEY), "la frame déjà dans la mailbox est rejetée");
        assert_eq!(
            tracks.muted(KEY, "sid-1"),
            CameraUpdate::None,
            "un second mute est idempotent"
        );
        assert_eq!(tracks.unmuted(KEY, "sid-1"), CameraUpdate::Show);
        assert!(tracks.is_active(KEY), "le démutage rouvre la voie");
    }

    #[test]
    fn un_demutage_du_sid_courant_est_requis_pour_reafficher() {
        let mut tracks = CameraTracks::default();
        tracks.subscribed(KEY, "sid-1", false);
        assert_eq!(
            tracks.unmuted(KEY, "sid-0"),
            CameraUpdate::None,
            "un démutage d'un ancien SID ne rouvre pas la tuile"
        );
        assert!(!tracks.is_active(KEY));
        assert_eq!(tracks.unmuted(KEY, "sid-1"), CameraUpdate::Show);
    }

    #[test]
    fn un_desabonnement_du_sid_courant_retire_la_piste() {
        let mut tracks = CameraTracks::default();
        tracks.subscribed(KEY, "sid-1", true);
        assert_eq!(tracks.unsubscribed(KEY, "sid-1"), CameraUpdate::Hide);
        assert!(!tracks.is_active(KEY));
        assert_eq!(tracks.current_sid(KEY), None);
        assert_eq!(
            tracks.unsubscribed(KEY, "sid-1"),
            CameraUpdate::None,
            "un second retrait est idempotent"
        );
    }

    #[test]
    fn une_republication_remplace_le_sid_sans_rouvrir_une_camera_coupee() {
        let mut tracks = CameraTracks::default();
        tracks.subscribed(KEY, "sid-1", false);
        assert!(tracks.republished(KEY, "sid-1", "sid-2"));
        assert_eq!(tracks.current_sid(KEY), Some("sid-2"));
        // L'ancien mute/unsubscribe est désormais périmé.
        assert_eq!(tracks.muted(KEY, "sid-1"), CameraUpdate::None);
        assert_eq!(tracks.unsubscribed(KEY, "sid-1"), CameraUpdate::None);
        // La piste republiée reste coupée tant qu'aucun démutage courant.
        assert!(!tracks.is_active(KEY));
        assert_eq!(tracks.unmuted(KEY, "sid-2"), CameraUpdate::Show);
        assert!(!tracks.republished(KEY, "sid-1", "sid-3"));
    }

    #[test]
    fn une_reabonnement_idempotent_ne_relance_pas_de_pompe() {
        let mut tracks = CameraTracks::default();
        assert_eq!(tracks.subscribed(KEY, "sid-1", true), CameraUpdate::Show);
        assert_eq!(tracks.subscribed(KEY, "sid-1", true), CameraUpdate::None);
        assert_eq!(tracks.subscribed(KEY, "sid-1", false), CameraUpdate::Hide);
        assert_eq!(tracks.subscribed(KEY, "sid-1", false), CameraUpdate::None);
    }

    #[test]
    fn oublier_un_pair_retire_sa_camera_meme_masquee() {
        let mut tracks = CameraTracks::default();
        tracks.subscribed(KEY, "sid-1", false);
        assert!(tracks.forget(KEY));
        assert!(!tracks.is_active(KEY));
        assert_eq!(tracks.unmuted(KEY, "sid-1"), CameraUpdate::None);
        assert!(!tracks.forget(KEY));
    }
}
