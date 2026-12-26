//! Pure rules of the life cycle of the local camera.
//!
//! Three separate moments: a preview **attempt** (private capture, nothing
//! published), an **explicit publication** asked by the user once the first
//! usable frame and the effects are ready, and a **stop** that releases the
//! camera even when the network removal fails. This module knows neither
//! LiveKit, nor GPUI, nor the translations: it decides, `voice.rs` executes.
//! The tests cover the transitions, the late attempts and the double
//! publication without a real camera.
use std::time::Duration;

/// Without a first usable frame after 12 s, the attempt fails explicitly
/// instead of leaving an empty published track.
pub const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraPhase {
    /// No capture: neither preview nor publication.
    #[default]
    Idle,
    /// Capture requested, first usable frame not there yet.
    Preparing,
    /// First usable frame received and effects ready: "Enable" is possible.
    Ready,
    /// Network publication in progress for this attempt.
    Publishing,
    /// Published track: the only state where `VoiceSnapshot::camera` is true.
    Published,
    /// Explicit failure (device, frame, effects); the attempt is closed.
    Error,
}

impl CameraPhase {
    pub fn published(self) -> bool {
        self == Self::Published
    }

    /// A capture exists (preview or publication), including during the
    /// publication.
    pub fn active(self) -> bool {
        !matches!(self, Self::Idle | Self::Error)
    }

    /// Name of the phase in the state files of the previews.
    #[cfg(debug_assertions)]
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Preparing => "preparing",
            Self::Ready => "ready",
            Self::Publishing => "publishing",
            Self::Published => "published",
            Self::Error => "error",
        }
    }
}

/// Identifiable state of an attempt: device, phase, error.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CameraStatus {
    /// Token of the attempt (0 = none). A result that does not carry this token
    /// never touches the state.
    pub attempt: u64,
    /// Generation of the voice session that opened the attempt.
    pub session: u64,
    pub phase: CameraPhase,
    pub device_id: Option<String>,
    pub error: Option<String>,
}

impl CameraStatus {
    pub fn published(&self) -> bool {
        self.phase.published()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishRequest {
    /// Publish the track of the current capture.
    Begin,
    /// Already published or being published: do nothing again.
    Already,
    Refused(PublishRefusal),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishRefusal {
    NotPreviewing,
    NotReady,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishOutcome {
    /// The attempt is still the right one: record the `TrackSid`.
    Install,
    /// Publication given up (cancellation, replacement, end of the call):
    /// remove the network track and cut the local feed.
    Unpublish,
}

/// Decision per frame. A non-conforming frame **never** leaves for the
/// `NativeVideoSource`, even when the effects processor returns the raw
/// background as a fallback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FrameDecision {
    Send,
    EffectsPending,
    EffectsFailed(String),
}

pub fn frame_decision(
    effects_enabled: bool,
    effects_ready: bool,
    effects_error: Option<&str>,
) -> FrameDecision {
    if effects_enabled {
        if let Some(error) = effects_error {
            return FrameDecision::EffectsFailed(error.to_owned());
        }
        if !effects_ready {
            return FrameDecision::EffectsPending;
        }
    }
    FrameDecision::Send
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameWait {
    /// No raw frame received.
    NoFrame,
    /// Frames arrive but none is usable (effects pending).
    EffectsPending,
}

pub fn first_frame_wait(frames_seen: u64) -> FrameWait {
    if frames_seen == 0 {
        FrameWait::NoFrame
    } else {
        FrameWait::EffectsPending
    }
}

/// Machine of a voice session: a single attempt at a time, explicitly replaced
/// or invalidated. Each method checks `(attempt, session)`: a late result can
/// neither publish, nor become "ready" again, nor bring back a state after a
/// cancellation.
#[derive(Debug, Default)]
pub struct CameraMachine {
    status: CameraStatus,
}

impl CameraMachine {
    pub fn status(&self) -> &CameraStatus {
        &self.status
    }

    /// Opens an attempt: invalidates the previous one at once, whatever its
    /// state (preparation, preview, publication in flight, published).
    pub fn preview(&mut self, attempt: u64, session: u64, device: Option<String>) -> CameraStatus {
        debug_assert!(attempt != 0);
        self.status = CameraStatus {
            attempt,
            session,
            phase: CameraPhase::Preparing,
            device_id: device,
            error: None,
        };
        self.status.clone()
    }

    pub fn is_current(&self, attempt: u64, session: u64) -> bool {
        attempt != 0
            && self.status.attempt == attempt
            && self.status.session == session
            && self.status.phase.active()
    }

    /// First usable frame (conforming effects). Never downgrades a publication:
    /// a late frame only does Preparing → Ready.
    pub fn frame_ready(&mut self, attempt: u64, session: u64) -> bool {
        if !self.is_current(attempt, session) {
            return false;
        }
        if self.status.phase == CameraPhase::Preparing {
            self.status.phase = CameraPhase::Ready;
            return true;
        }
        false
    }

    pub fn request_publish(&mut self, attempt: u64, session: u64) -> PublishRequest {
        if !self.is_current(attempt, session) {
            return PublishRequest::Refused(PublishRefusal::NotPreviewing);
        }
        match self.status.phase {
            CameraPhase::Publishing | CameraPhase::Published => PublishRequest::Already,
            CameraPhase::Ready => {
                self.status.phase = CameraPhase::Publishing;
                self.status.error = None;
                PublishRequest::Begin
            }
            CameraPhase::Preparing => PublishRequest::Refused(PublishRefusal::NotReady),
            CameraPhase::Idle | CameraPhase::Error => {
                PublishRequest::Refused(PublishRefusal::NotPreviewing)
            }
        }
    }

    /// Resolution of `publish_track`: `Install` only when the attempt is still
    /// the one that asked for the publication; otherwise the track that has
    /// just been created must be removed.
    pub fn publish_landed(&mut self, attempt: u64, session: u64) -> PublishOutcome {
        if self.is_current(attempt, session) && self.status.phase == CameraPhase::Publishing {
            self.status.phase = CameraPhase::Published;
            PublishOutcome::Install
        } else {
            PublishOutcome::Unpublish
        }
    }

    /// Resolution of `publish_track` **after the network flight**: the session
    /// generation and the presence of the capture are read again at the same
    /// time as the machine. A departure, a stop or a replacement during the
    /// wait returns the track to remove, even when `publish_landed` would still
    /// see the attempt.
    pub fn settle_publish(
        &mut self,
        attempt: u64,
        session: u64,
        current_generation: u64,
        camera_present: bool,
    ) -> PublishOutcome {
        if current_generation != session || !camera_present {
            return PublishOutcome::Unpublish;
        }
        self.publish_landed(attempt, session)
    }

    /// Network failure of the publication: the capture stays as a ready
    /// preview, with the visible error, and can be tried again.
    pub fn publish_failed(&mut self, attempt: u64, session: u64, error: String) -> bool {
        if !self.is_current(attempt, session) || self.status.phase != CameraPhase::Publishing {
            return false;
        }
        self.status.phase = CameraPhase::Ready;
        self.status.error = Some(error);
        true
    }

    /// Refusal read **before** the network sending (frame no longer available,
    /// effects being prepared again) on an attempt still ready: the error is
    /// attached to this attempt, like a publication failure that can be
    /// retried, so that the waiting UI receives an ACK for the right pair.
    /// Another attempt, a stale session or a publication already in flight are
    /// never changed.
    pub fn publish_refused(&mut self, attempt: u64, session: u64, error: String) -> bool {
        if !self.is_current(attempt, session) || self.status.phase != CameraPhase::Ready {
            return false;
        }
        self.status.error = Some(error);
        true
    }

    /// Explicit failure (device, frame, effects, delay): the attempt is closed
    /// and no late result opens it again.
    pub fn fail(&mut self, attempt: u64, session: u64, error: String) -> bool {
        if !self.is_current(attempt, session) {
            return false;
        }
        self.status.phase = CameraPhase::Error;
        self.status.error = Some(error);
        true
    }

    /// Stop requested: the state falls back to `Idle` even when the network
    /// removal fails; the caller never keeps a published state.
    pub fn stop(&mut self) -> CameraStatus {
        self.status = CameraStatus::default();
        self.status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CameraMachine, CameraPhase, FrameDecision, FrameWait, PublishOutcome,
        PublishRefusal, PublishRequest, first_frame_wait, frame_decision,
    };

    fn ready_machine() -> (CameraMachine, u64) {
        let mut machine = CameraMachine::default();
        let attempt = machine.preview(7, 3, Some("/dev/video0".into())).attempt;
        assert!(machine.frame_ready(attempt, 3));
        (machine, attempt)
    }

    #[test]
    fn cycle_complet_apercu_pret_publication_arret() {
        let mut machine = CameraMachine::default();
        let attempt = machine.preview(11, 4, Some("/dev/video2".into())).attempt;
        assert_eq!(machine.status().phase, CameraPhase::Preparing);
        assert!(!machine.status().published());

        assert!(machine.frame_ready(attempt, 4));
        assert_eq!(machine.status().phase, CameraPhase::Ready);
        assert_eq!(
            machine.request_publish(attempt, 4),
            PublishRequest::Begin
        );
        assert_eq!(machine.status().phase, CameraPhase::Publishing);
        assert!(!machine.status().published(), "publier n'est pas publié");
        assert_eq!(
            machine.publish_landed(attempt, 4),
            PublishOutcome::Install
        );
        assert!(machine.status().published());

        let stopped = machine.stop();
        assert_eq!(stopped.phase, CameraPhase::Idle);
        assert!(!stopped.published());
        assert!(!machine.is_current(attempt, 4));
    }

    #[test]
    fn annulation_depuis_chaque_etat_invalide_la_tentative() {
        for phase in [
            CameraPhase::Preparing,
            CameraPhase::Ready,
            CameraPhase::Publishing,
            CameraPhase::Published,
            CameraPhase::Error,
        ] {
            let mut machine = CameraMachine::default();
            let attempt = machine.preview(1, 1, None).attempt;
            if phase != CameraPhase::Preparing {
                assert!(machine.frame_ready(attempt, 1));
            }
            if matches!(phase, CameraPhase::Publishing | CameraPhase::Published) {
                assert_eq!(machine.request_publish(attempt, 1), PublishRequest::Begin);
            }
            if phase == CameraPhase::Published {
                assert_eq!(machine.publish_landed(attempt, 1), PublishOutcome::Install);
            }
            if phase == CameraPhase::Error {
                assert!(machine.fail(attempt, 1, "panne".into()));
            }
            machine.stop();
            assert_eq!(machine.status().phase, CameraPhase::Idle);
            // No late transition opens this attempt again.
            assert!(!machine.frame_ready(attempt, 1));
            assert_eq!(
                machine.request_publish(attempt, 1),
                PublishRequest::Refused(PublishRefusal::NotPreviewing)
            );
            assert_eq!(machine.publish_landed(attempt, 1), PublishOutcome::Unpublish);
            assert!(!machine.status().published());
        }
    }

    #[test]
    fn aucun_double_publish() {
        let (mut machine, attempt) = ready_machine();
        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Begin);
        // Second click during the network flight: nothing more to publish.
        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Already);
        assert_eq!(machine.publish_landed(attempt, 3), PublishOutcome::Install);
        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Already);
    }

    #[test]
    fn publier_sans_image_utilisable_est_refuse() {
        let mut machine = CameraMachine::default();
        let attempt = machine.preview(2, 1, None).attempt;
        assert_eq!(
            machine.request_publish(attempt, 1),
            PublishRequest::Refused(PublishRefusal::NotReady)
        );
        assert!(!machine.status().published());
    }

    #[test]
    fn une_publication_qui_aboutit_apres_annulation_est_retiree() {
        let (mut machine, attempt) = ready_machine();
        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Begin);
        // Cancellation requested while the network is working.
        machine.stop();
        // The network answers afterwards: the track must not be kept.
        assert_eq!(machine.publish_landed(attempt, 3), PublishOutcome::Unpublish);
        assert!(!machine.status().published());
    }

    #[test]
    fn remplacer_la_tentative_invalide_la_publication_en_vol() {
        let (mut machine, attempt) = ready_machine();
        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Begin);
        let next = machine.preview(99, 3, Some("/dev/video1".into())).attempt;
        assert_ne!(next, attempt);
        assert_eq!(
            machine.publish_landed(attempt, 3),
            PublishOutcome::Unpublish
        );
        assert_eq!(machine.status().phase, CameraPhase::Preparing);
    }

    #[test]
    fn un_echec_publication_reste_retentable() {
        let (mut machine, attempt) = ready_machine();
        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Begin);
        assert!(machine.publish_failed(attempt, 3, "Activation caméra : refus".into()));
        assert_eq!(machine.status().phase, CameraPhase::Ready);
        assert_eq!(
            machine.status().error.as_deref(),
            Some("Activation caméra : refus")
        );
        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Begin);
    }

    #[test]
    fn une_fin_d_appel_invalide_la_tentative() {
        let (mut machine, attempt) = ready_machine();
        // New session generation: the old attempt no longer exists.
        assert!(!machine.frame_ready(attempt, 4));
        assert_eq!(
            machine.request_publish(attempt, 4),
            PublishRequest::Refused(PublishRefusal::NotPreviewing)
        );
        assert!(!machine.fail(attempt, 4, "tardif".into()));
        assert_eq!(machine.status().phase, CameraPhase::Ready);
    }

    #[test]
    fn aucune_publication_avant_la_demande_explicite_et_une_seule_fois() {
        // Simulated transport: only `Begin` would call `publish_track`.
        let mut machine = CameraMachine::default();
        let mut publications = 0u32;
        let attempt = machine.preview(21, 5, Some("/dev/video0".into())).attempt;
        // The preview receives usable frames: still no track.
        assert!(machine.frame_ready(attempt, 5));
        assert_eq!(publications, 0, "l'aperçu privé ne publie jamais");
        // A single explicit confirmation, even with a double click.
        for _ in 0..2 {
            if machine.request_publish(attempt, 5) == PublishRequest::Begin {
                publications += 1;
            }
        }
        assert_eq!(publications, 1, "une seule piste pour une confirmation");
        // A new preview replaces the attempt: nothing publishes any more.
        let replacement = machine.preview(22, 5, None).attempt;
        assert_eq!(
            machine.publish_landed(attempt, 5),
            PublishOutcome::Unpublish
        );
        assert_eq!(publications, 1);
        // The replacement inherits neither the ready state nor the right to
        // publish.
        assert_eq!(
            machine.request_publish(attempt, 5),
            PublishRequest::Refused(PublishRefusal::NotPreviewing)
        );
        assert_eq!(
            machine.request_publish(replacement, 5),
            PublishRequest::Refused(PublishRefusal::NotReady)
        );
        assert_eq!(publications, 1);
    }

    #[test]
    fn un_echec_d_effets_clot_la_tentative_sans_rien_publier() {
        let mut machine = CameraMachine::default();
        let attempt = machine.preview(31, 6, None).attempt;
        // FrameDecision guarantees that no raw frame is pushed; the machine has
        // therefore never reached "ready" and the failure is explicit.
        assert!(machine.fail(attempt, 6, "modèle de détourage absent".into()));
        assert_eq!(machine.status().phase, CameraPhase::Error);
        assert!(!machine.status().published());
        assert_eq!(
            machine.request_publish(attempt, 6),
            PublishRequest::Refused(PublishRefusal::NotPreviewing)
        );
    }

    #[test]
    fn une_image_tardive_ne_repasse_pas_la_tentative_en_pret() {
        let mut machine = CameraMachine::default();
        let attempt = machine.preview(5, 2, None).attempt;
        assert!(machine.fail(attempt, 2, "aucune image".into()));
        assert!(!machine.frame_ready(attempt, 2));
        assert_eq!(machine.status().phase, CameraPhase::Error);
    }

    #[test]
    fn le_delai_sans_image_choisit_le_bon_motif() {
        assert_eq!(first_frame_wait(0), FrameWait::NoFrame);
        assert_eq!(first_frame_wait(1), FrameWait::EffectsPending);
        assert_eq!(first_frame_wait(500), FrameWait::EffectsPending);
        // 12 s: same value as `camera_state` (voice_engine.rs).
        assert_eq!(super::FIRST_FRAME_TIMEOUT.as_secs(), 12);
    }

    #[test]
    fn les_effets_en_attente_ou_en_erreur_bloquent_l_image() {
        assert_eq!(
            frame_decision(true, false, None),
            FrameDecision::EffectsPending
        );
        assert_eq!(
            frame_decision(true, true, Some("modèle absent")),
            FrameDecision::EffectsFailed("modèle absent".into())
        );
        // An effect error wins over a usable frame: the raw background must not
        // leave, even when it is otherwise ready.
        assert_eq!(
            frame_decision(true, true, Some("tract")),
            FrameDecision::EffectsFailed("tract".into())
        );
        assert_eq!(frame_decision(true, true, None), FrameDecision::Send);
        // Without requested effects, the raw frame conforms: no pixel threshold
        // decides that a dark picture would be a bootstrap (the native module
        // only emits decoded frames).
        assert_eq!(frame_decision(false, false, None), FrameDecision::Send);
    }

    #[test]
    fn un_resultat_reseau_tardif_ne_survit_pas_a_un_arret_un_remplacement_ou_un_depart() {
        // Real control path: the machine and the tokens used by `voice.rs` to
        // decide what becomes of a track that lands too late.
        for action in ["stop", "replace", "leave"] {
            let (mut machine, attempt) = ready_machine();
            assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Begin);
            let camera_present = match action {
                "stop" => {
                    machine.stop();
                    false
                }
                "replace" => {
                    let next = machine.preview(99, 3, None).attempt;
                    assert_ne!(next, attempt);
                    false
                }
                _ => {
                    // The departure increments the generation before the
                    // machine is reset: both must be read again.
                    assert!(!machine.frame_ready(attempt, 4));
                    true
                }
            };
            let generation = if action == "leave" { 4 } else { 3 };
            assert_eq!(
                machine.settle_publish(attempt, 3, generation, camera_present),
                PublishOutcome::Unpublish,
                "{action} : une piste tardive doit être retirée"
            );
            assert!(!machine.status().published(), "{action}");
        }
        // Positive control: without a change, the track is kept once.
        let (mut machine, attempt) = ready_machine();
        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Begin);
        assert_eq!(
            machine.settle_publish(attempt, 3, 3, true),
            PublishOutcome::Install
        );
        assert!(machine.status().published());
    }

    #[test]
    fn un_refus_de_preflight_reste_retentable_sur_la_tentative_courante() {
        // The "Enable" click makes the UI wait for an ACK for this pair
        // (attempt, session). A refusal read before the network sending
        // (effects being prepared, frame no longer available) must therefore
        // mark THIS attempt with a visible error in Ready, never with a global
        // failure that would leave the dialog waiting.
        let (mut machine, attempt) = ready_machine();
        assert!(machine.publish_refused(
            attempt,
            3,
            "Effets webcam : préparation".into()
        ));
        assert_eq!(machine.status().phase, CameraPhase::Ready);
        assert_eq!(
            machine.status().error.as_deref(),
            Some("Effets webcam : préparation")
        );
        // Still the same attempt, which the same button can still retry.
        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Begin);
        assert_eq!(machine.publish_landed(attempt, 3), PublishOutcome::Install);
        assert!(machine.status().published());
    }

    #[test]
    fn un_refus_de_preflight_ne_touche_jamais_une_autre_tentative_ni_une_publication() {
        let (mut machine, attempt) = ready_machine();
        assert!(!machine.publish_refused(attempt + 1, 3, "tardif".into()));
        assert!(!machine.publish_refused(attempt, 4, "autre session".into()));
        assert_eq!(machine.status().error, None);
        // During the network sending, `publish_failed` decides; a preflight
        // refusal does not change the Publishing phase.
        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Begin);
        assert!(!machine.publish_refused(attempt, 3, "course".into()));
        assert_eq!(machine.status().phase, CameraPhase::Publishing);
        assert_eq!(machine.status().error, None);
    }

}
