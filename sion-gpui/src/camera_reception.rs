//! Pure rules for receiving the remote cameras.
//!
//! A remote camera is identified by its key `camera:<identity>` **and** by the
//! SID of its current track. The SID is essential: after a track was replaced
//! (mute/unmute, LiveKit republication, new subscription), a late
//! `TrackUnsubscribed` or `TrackMuted` carries the old SID and must neither
//! remove the new picture nor reopen a hidden tile. This module knows neither
//! LiveKit nor GPUI: `voice.rs` executes, the UI reads `is_active`.
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
struct CameraTrack {
    sid: String,
    active: bool,
}

/// What the engine must do with the surface after an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraUpdate {
    /// Nothing changes (idempotent event or stale SID).
    None,
    /// The camera becomes visible again: the next current frame can be painted.
    Show,
    /// The camera must no longer be painted: picture, mailbox and PiP are
    /// removed.
    Hide,
}

#[derive(Default, Debug)]
pub struct CameraTracks {
    tracks: HashMap<String, CameraTrack>,
}

impl CameraTracks {
    /// Subscription (or new subscription) to a camera. `active` reflects the
    /// initial mute state of the publication: a camera already off shows
    /// nothing and starts no pump until a `TrackUnmuted` arrives.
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

    /// Mute announced for this SID. A mute of a replaced track is ignored.
    pub fn muted(&mut self, key: &str, sid: &str) -> CameraUpdate {
        match self.tracks.get_mut(key) {
            Some(track) if track.sid == sid && track.active => {
                track.active = false;
                CameraUpdate::Hide
            }
            _ => CameraUpdate::None,
        }
    }

    /// Unmute of this SID. An unmute of a replaced track is ignored: it must
    /// not show the new camera again without a current frame.
    pub fn unmuted(&mut self, key: &str, sid: &str) -> CameraUpdate {
        match self.tracks.get_mut(key) {
            Some(track) if track.sid == sid && !track.active => {
                track.active = true;
                CameraUpdate::Show
            }
            _ => CameraUpdate::None,
        }
    }

    /// End of the subscription to this SID. Returns `Hide` only when the
    /// removed track was the current and visible one; a late end of
    /// subscription of the old track does not touch the new one.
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

    /// End of the session: no camera survives the departure.
    pub fn forget_all(&mut self) {
        self.tracks.clear();
    }

    /// Peer disconnected: forget their camera, even when hidden.
    pub fn forget(&mut self, key: &str) -> bool {
        self.tracks.remove(key).is_some()
    }

    /// True when a frame of this camera can still be painted: the current track
    /// is subscribed and not muted. A frame left in the mailbox or in transit
    /// to the UI/PiP at the time of the mute is thus rejected.
    pub fn is_active(&self, key: &str) -> bool {
        self.tracks.get(key).is_some_and(|track| track.active)
    }

    #[cfg(test)]
    fn current_sid(&self, key: &str) -> Option<&str> {
        self.tracks.get(key).map(|track| track.sid.as_str())
    }

    /// Graphical fixture only: installs a SID and its mute state without going
    /// through a LiveKit transport (no account or real call).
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
        // Replaced track: the new SID becomes the current one.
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
