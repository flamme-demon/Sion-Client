//! Règles pures du cycle de vie de la caméra locale.
//!
//! Tauri sépare trois moments que le port GPUI confondait : une **tentative**
//! d'aperçu (capture privée, rien de publié), une **publication explicite**
//! demandée par l'utilisateur une fois la première image utilisable et les
//! effets prêts, et un **arrêt** qui libère la caméra même si le retrait
//! réseau échoue. Ce module ne connaît ni LiveKit, ni GPUI, ni les i18n : il
//! décide, `voice.rs` exécute. Les tests couvrent les transitions, les
//! tentatives tardives et le double publish sans caméra réelle.
use serde::Serialize;
use std::time::Duration;

/// Même délai que `camera_state` côté Tauri : sans première image utilisable
/// au bout de 12 s, la tentative échoue explicitement au lieu de laisser une
/// piste publiée vide.
pub const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraPhase {
    /// Aucune capture : ni aperçu, ni publication.
    #[default]
    Idle,
    /// Capture demandée, première image utilisable pas encore arrivée.
    Preparing,
    /// Première image utilisable reçue et effets prêts : « Activer » possible.
    Ready,
    /// Publication réseau en cours pour cette tentative.
    Publishing,
    /// Piste publiée : c'est le seul état où `VoiceSnapshot::camera` est vrai.
    Published,
    /// Échec explicite (périphérique, image, effets) ; la tentative est close.
    Error,
}

impl CameraPhase {
    pub fn published(self) -> bool {
        self == Self::Published
    }

    /// Une capture existe (aperçu ou publication). Tauri expose `previewing`
    /// à partir de là, y compris pendant la publication.
    pub fn active(self) -> bool {
        !matches!(self, Self::Idle | Self::Error)
    }

    #[allow(dead_code)] // Contrat JSON consommé par l'UI L2 et les tests.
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

/// État identifiable d'une tentative : c'est le contrat de la future modale
/// L2 (périphérique, phase, erreur) et le miroir de `CameraState` Tauri.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CameraStatus {
    /// Jeton de la tentative (0 = aucune). Un résultat qui ne porte pas ce
    /// jeton ne touche jamais l'état.
    pub attempt: u64,
    /// Génération de la session vocale qui a ouvert la tentative.
    pub session: u64,
    pub phase: CameraPhase,
    pub device_id: Option<String>,
    pub error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CameraStateJson<'a> {
    attempt: u64,
    session: u64,
    phase: &'a str,
    previewing: bool,
    ready: bool,
    published: bool,
    device_id: Option<&'a str>,
    error: Option<&'a str>,
}

#[allow(dead_code)]
// Contrat de la modale d'aperçu L2 (`camera_state` Tauri) : converti en JSON
// par les tests et par l'UI à venir ; aucun chemin GPUI ne le lit encore.
impl CameraStatus {
    pub fn published(&self) -> bool {
        self.phase.published()
    }

    /// Vrai quand la capture peut être publiée : première image utilisable et
    /// effets conformes. `Publishing` et `Published` l'impliquent.
    pub fn ready(&self) -> bool {
        matches!(
            self.phase,
            CameraPhase::Ready | CameraPhase::Publishing | CameraPhase::Published
        )
    }

    /// Même forme que `camera_state` de Tauri, plus le jeton de tentative et
    /// la session nécessaires aux retours asynchrones de GPUI.
    pub fn json(&self) -> serde_json::Value {
        serde_json::to_value(CameraStateJson {
            attempt: self.attempt,
            session: self.session,
            phase: self.phase.label(),
            previewing: self.phase.active(),
            ready: self.ready(),
            published: self.published(),
            device_id: self.device_id.as_deref(),
            error: self.error.as_deref(),
        })
        .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraIntent {
    /// Demande d'aperçu privé (aucune publication).
    Preview,
    /// Ferme la tentative en cours (préparation, aperçu, publication ou
    /// publiée). Jamais « démarrer et publier ».
    Stop,
}

/// Ce que fait le bouton caméra historique. Tauri ouvre l'aperçu ; un second
/// clic pendant la préparation annule au lieu de publier.
pub fn camera_intent(phase: CameraPhase) -> CameraIntent {
    if phase.active() {
        CameraIntent::Stop
    } else {
        CameraIntent::Preview
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PublishRequest {
    /// Publier la piste de la capture courante.
    Begin,
    /// Déjà publiée ou publication en cours : ne rien refaire.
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
    /// La tentative est toujours la bonne : enregistrer le `TrackSid`.
    Install,
    /// Publication abandonnée (annulation, remplacement, fin d'appel) :
    /// retirer la piste réseau et couper l'alimentation locale.
    Unpublish,
}

/// Décision par image. Une image non conforme ne part **jamais** vers la
/// `NativeVideoSource`, même si le processeur d'effets rend le fond brut en
/// secours.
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
    /// Aucune image brute reçue.
    NoFrame,
    /// Des images arrivent mais aucune n'est utilisable (effets en attente).
    EffectsPending,
}

pub fn first_frame_wait(frames_seen: u64) -> FrameWait {
    if frames_seen == 0 {
        FrameWait::NoFrame
    } else {
        FrameWait::EffectsPending
    }
}

/// Machine d'une session vocale : une seule tentative à la fois, remplacée ou
/// invalidée explicitement. Toute méthode vérifie `(attempt, session)` : un
/// retour tardif ne peut ni publier, ni repasser « prête », ni ressusciter un
/// état après annulation.
#[derive(Debug, Default)]
pub struct CameraMachine {
    status: CameraStatus,
}

impl CameraMachine {
    pub fn status(&self) -> &CameraStatus {
        &self.status
    }

    /// Ouvre une tentative : invalide immédiatement la précédente, quel que
    /// soit son état (préparation, aperçu, publication en vol, publiée).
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

    /// Première image utilisable (effets conformes). Ne dégrade jamais une
    /// publication : une image tardive ne fait que Preparing → Ready.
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

    /// Résolution de `publish_track` : `Install` seulement si la tentative est
    /// encore celle qui a demandé la publication ; sinon il faut retirer la
    /// piste qui vient d'être créée.
    pub fn publish_landed(&mut self, attempt: u64, session: u64) -> PublishOutcome {
        if self.is_current(attempt, session) && self.status.phase == CameraPhase::Publishing {
            self.status.phase = CameraPhase::Published;
            PublishOutcome::Install
        } else {
            PublishOutcome::Unpublish
        }
    }

    /// Résolution de `publish_track` **après le vol réseau** : la génération de
    /// session et la présence de la capture sont relues au même instant que la
    /// machine. Un départ, un arrêt ou un remplacement survenu pendant
    /// l'attente rend la piste à retirer, même si `publish_landed` verrait
    /// encore la tentative.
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

    /// Échec réseau de la publication : la capture reste en aperçu prêt, avec
    /// l'erreur visible, et peut être retentée (Tauri garde l'aperçu).
    pub fn publish_failed(&mut self, attempt: u64, session: u64, error: String) -> bool {
        if !self.is_current(attempt, session) || self.status.phase != CameraPhase::Publishing {
            return false;
        }
        self.status.phase = CameraPhase::Ready;
        self.status.error = Some(error);
        true
    }

    /// Refus lu **avant** l'envoi réseau (image devenue indisponible, effets
    /// repassés en préparation) sur une tentative encore prête : l'erreur est
    /// attachée à cette tentative, comme un échec de publication réessayable,
    /// pour que l'UI en attente reçoive un ACK pour le bon couple. Une autre
    /// tentative, une session périmée ou une publication déjà en vol ne sont
    /// jamais modifiées.
    pub fn publish_refused(&mut self, attempt: u64, session: u64, error: String) -> bool {
        if !self.is_current(attempt, session) || self.status.phase != CameraPhase::Ready {
            return false;
        }
        self.status.error = Some(error);
        true
    }

    /// Échec explicite (périphérique, image, effets, délai) : la tentative est
    /// close et aucun retour tardif ne la rouvre.
    pub fn fail(&mut self, attempt: u64, session: u64, error: String) -> bool {
        if !self.is_current(attempt, session) {
            return false;
        }
        self.status.phase = CameraPhase::Error;
        self.status.error = Some(error);
        true
    }

    /// Arrêt demandé : l'état retombe à `Idle` même si le retrait réseau
    /// échoue ; l'appelant ne conserve jamais un état publié.
    pub fn stop(&mut self) -> CameraStatus {
        self.status = CameraStatus::default();
        self.status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CameraIntent, CameraMachine, CameraPhase, FrameDecision, FrameWait, PublishOutcome,
        PublishRefusal, PublishRequest, camera_intent, first_frame_wait, frame_decision,
    };

    fn ready_machine() -> (CameraMachine, u64) {
        let mut machine = CameraMachine::default();
        let attempt = machine.preview(7, 3, Some("/dev/video0".into())).attempt;
        assert!(machine.frame_ready(attempt, 3));
        (machine, attempt)
    }

    #[test]
    fn un_clic_sur_la_camera_ne_publie_jamais() {
        // Le geste historique de GPUI démarrait ET publiait ; Tauri ouvre un
        // aperçu privé. La règle doit rester « démarrer » sur une caméra idle.
        assert_eq!(camera_intent(CameraPhase::Idle), CameraIntent::Preview);
        assert_eq!(camera_intent(CameraPhase::Error), CameraIntent::Preview);
        // Pendant une préparation ou un aperçu, un second clic annule : il ne
        // publie pas la capture qui vient de démarrer.
        assert_eq!(camera_intent(CameraPhase::Preparing), CameraIntent::Stop);
        assert_eq!(camera_intent(CameraPhase::Ready), CameraIntent::Stop);
        assert_eq!(camera_intent(CameraPhase::Publishing), CameraIntent::Stop);
        assert_eq!(camera_intent(CameraPhase::Published), CameraIntent::Stop);
    }

    #[test]
    fn cycle_complet_apercu_pret_publication_arret() {
        let mut machine = CameraMachine::default();
        let attempt = machine.preview(11, 4, Some("/dev/video2".into())).attempt;
        assert_eq!(machine.status().phase, CameraPhase::Preparing);
        assert!(!machine.status().ready());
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
        assert!(machine.status().ready());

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
            // Aucune transition tardive ne rouvre cette tentative.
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
        // Second clic pendant le vol réseau : rien de plus à publier.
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
        // Annulation demandée pendant que le réseau travaille.
        machine.stop();
        // Le réseau répond ensuite : la piste ne doit pas être conservée.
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
        // Nouvelle génération de session : l'ancienne tentative n'existe plus.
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
        // Transport simulé : seul `Begin` appellerait `publish_track`.
        let mut machine = CameraMachine::default();
        let mut publications = 0u32;
        let attempt = machine.preview(21, 5, Some("/dev/video0".into())).attempt;
        // L'aperçu reçoit des images utilisables : toujours aucune piste.
        assert!(machine.frame_ready(attempt, 5));
        assert_eq!(publications, 0, "l'aperçu privé ne publie jamais");
        // Confirmation explicite une seule fois, même avec un double clic.
        for _ in 0..2 {
            if machine.request_publish(attempt, 5) == PublishRequest::Begin {
                publications += 1;
            }
        }
        assert_eq!(publications, 1, "une seule piste pour une confirmation");
        // Un nouvel aperçu remplace la tentative : plus rien ne publie.
        let replacement = machine.preview(22, 5, None).attempt;
        assert_eq!(
            machine.publish_landed(attempt, 5),
            PublishOutcome::Unpublish
        );
        assert_eq!(publications, 1);
        // Le remplacement n'hérite ni de l'état prêt ni du droit de publier.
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
        // FramesDecision garantit qu'aucune image brute n'est poussée ; la
        // machine n'a donc jamais atteint « prête » et l'échec est explicite.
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
        assert!(!machine.status().ready());
    }

    #[test]
    fn le_delai_sans_image_choisit_le_bon_motif() {
        assert_eq!(first_frame_wait(0), FrameWait::NoFrame);
        assert_eq!(first_frame_wait(1), FrameWait::EffectsPending);
        assert_eq!(first_frame_wait(500), FrameWait::EffectsPending);
        // 12 s : même valeur que `camera_state` (voice_engine.rs).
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
        // Une erreur d'effets prime sur une image utilisable : le fond brut
        // ne doit pas partir, même prêt par ailleurs.
        assert_eq!(
            frame_decision(true, true, Some("tract")),
            FrameDecision::EffectsFailed("tract".into())
        );
        assert_eq!(frame_decision(true, true, None), FrameDecision::Send);
        // Sans effets demandés, le brut est conforme : aucun seuil de pixel ne
        // décide qu'une image sombre serait un bootstrap (le module natif
        // n'émet que des images décodées).
        assert_eq!(frame_decision(false, false, None), FrameDecision::Send);
    }

    #[test]
    fn un_resultat_reseau_tardif_ne_survit_pas_a_un_arret_un_remplacement_ou_un_depart() {
        // Chemin de contrôle réel : la machine et les jetons employés par
        // `voice.rs` pour décider du sort d'une piste qui aboutit après coup.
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
                    // Le départ incrémente la génération avant que la machine
                    // ne soit remise à zéro : les deux doivent être relus.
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
        // Contrôle positif : sans changement, la piste est conservée une fois.
        let (mut machine, attempt) = ready_machine();
        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Begin);
        assert_eq!(
            machine.settle_publish(attempt, 3, 3, true),
            PublishOutcome::Install
        );
        assert!(machine.status().published());
    }

    #[test]
    fn le_json_de_camera_state_suit_le_contrat_l2() {
        let mut machine = CameraMachine::default();
        let attempt = machine.preview(8, 3, Some("/dev/video0".into())).attempt;
        let preparing = machine.status().json();
        assert_eq!(preparing["attempt"], attempt);
        assert_eq!(preparing["session"], 3);
        assert_eq!(preparing["phase"], "preparing");
        assert_eq!(preparing["previewing"], true);
        assert_eq!(preparing["ready"], false);
        assert_eq!(preparing["published"], false);
        assert_eq!(preparing["deviceId"], "/dev/video0");
        assert_eq!(preparing["error"], serde_json::Value::Null);

        assert!(machine.frame_ready(attempt, 3));
        let ready = machine.status().json();
        assert_eq!(ready["phase"], "ready");
        assert!(ready.get("previewing").is_some());
        assert!(ready.get("deviceId").is_some());
        assert_eq!(ready["published"], false);

        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Begin);
        assert_eq!(machine.publish_landed(attempt, 3), PublishOutcome::Install);
        let published = machine.status().json();
        assert_eq!(published["phase"], "published");
        assert_eq!(published["published"], true);
        assert_eq!(published["ready"], true);

        machine.stop();
        let idle = machine.status().json();
        assert_eq!(idle["phase"], "idle");
        assert_eq!(idle["attempt"], 0);
        assert_eq!(idle["previewing"], false);
        assert_eq!(idle["published"], false);
        assert_eq!(idle["deviceId"], serde_json::Value::Null);
    }

    #[test]
    fn un_refus_de_preflight_reste_retentable_sur_la_tentative_courante() {
        // Le clic « Activer » bascule l'UI en attente d'un ACK pour ce couple
        // (attempt, session). Un refus lu avant l'envoi réseau (effets en
        // préparation, image devenue indisponible) doit donc marquer CETTE
        // tentative d'une erreur visible en Ready, jamais d'un échec global
        // qui laisserait la modale en attente.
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
        // Toujours la même tentative, toujours retentable par le même bouton.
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
        // Pendant l'envoi réseau, c'est `publish_failed` qui décide ; un refus
        // de préflight ne change pas la phase Publishing.
        assert_eq!(machine.request_publish(attempt, 3), PublishRequest::Begin);
        assert!(!machine.publish_refused(attempt, 3, "course".into()));
        assert_eq!(machine.status().phase, CameraPhase::Publishing);
        assert_eq!(machine.status().error, None);
    }

    #[test]
    fn le_statut_est_serialisable_sans_champ_oublie() {
        // Garde de forme : le contrat JSON ne dépend pas de la dérivation
        // accidentelle d'un champ interne (session, phase brute).
        let status = super::CameraStatus::default();
        let json = status.json();
        let expected = [
            "attempt",
            "session",
            "phase",
            "previewing",
            "ready",
            "published",
            "deviceId",
            "error",
        ];
        let object = json.as_object().expect("objet JSON");
        assert_eq!(object.len(), expected.len());
        for key in expected {
            assert!(object.contains_key(key), "clé absente : {key}");
        }
    }
}
