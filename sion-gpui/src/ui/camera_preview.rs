//! Modale d'aperçu privé de la caméra — parité `CameraPreviewModal.tsx`.
//!
//! Le bouton caméra n'active rien : il ouvre cette modale, le moteur démarre
//! une capture **privée** (`VoiceCommand::CameraPreview`) et seule l'action
//! « Activer » publie la tentative affichée. Fermer, Échap, le voile ou un
//! changement de salon envoient `CameraStop` avec le jeton de la tentative
//! vue : aucune piste tardive ne survit à l'annulation.
//!
//! L'image ne passe jamais par `videos`/`FrameMailbox` : elle est lue depuis
//! `VoiceService::camera_preview_frame()` et convertie hors du fil GPUI, une
//! seule conversion à la fois, dédupliquée par `PreviewFrame::seq`.

use super::*;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};

/// État local de la modale. La phase, la tentative et l'erreur viennent du
/// moteur (`VoiceSnapshot::camera_state`) ; rien n'est dupliqué ici.
pub(super) struct CameraModal {
    pub selected: Option<String>,
    pub awaiting_publish: bool,
    /// Tentative et session demandées par le clic « Activer » courant : seul
    /// un ACK `Published` portant ces deux jetons ferme l'aperçu.
    pub publish: Option<(u64, u64)>,
    pub seq_seen: u64,
    /// Tentative dont l'image est affichée : un changement de tentative vide
    /// l'image précédente.
    pub attempt_seen: u64,
    /// Révision d'effets de l'image affichée : une préparation ou un commit
    /// différent retire la copie privée sans attendre la prochaine frame.
    pub revision_seen: u64,
    pub local_error: Option<String>,
    /// Panneau d'effets ouvert dans l'aperçu (défaut Tauri : ouvert quand la
    /// caméra est déjà publiée, fermé en aperçu privé).
    pub effects_open: bool,
    /// Onglet actif : 0 fond, 1 filtre, 2 réglages, 3 accessoire.
    pub effects_tab: u8,
    /// Réveil d'annulation du pump d'aperçu. Le canal se ferme quand la
    /// modale disparaît (fermeture, départ, changement de salon), ce qui
    /// réveille la tâche même si le moteur n'envoie plus d'image.
    pub pump_cancel: tokio::sync::watch::Sender<u64>,
    /// Champs de la fixture uniquement (compteurs de preuve).
    #[cfg(debug_assertions)]
    pub _unused: (),
}

impl Default for CameraModal {
    fn default() -> Self {
        let (pump_cancel, _) = tokio::sync::watch::channel(0u64);
        Self {
            selected: None,
            awaiting_publish: false,
            publish: None,
            seq_seen: 0,
            attempt_seen: 0,
            revision_seen: 0,
            local_error: None,
            effects_open: false,
            effects_tab: 0,
            pump_cancel,
            #[cfg(debug_assertions)]
            _unused: (),
        }
    }
}

impl SionApp {
    /// Point d'entrée du bouton caméra : publier ne s'y produit jamais.
    /// Une caméra déjà publiée se coupe au second clic.
    pub(super) fn camera_button_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "native-voice")]
        {
            let status = self.voice.camera_state.clone();
            if status.published() {
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    self.preview_camera_counts[1] += 1;
                    self.voice.camera = false;
                    self.voice.camera_state = Default::default();
                    self.preview_camera_write();
                    cx.notify();
                    return;
                }
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::CameraStop {
                        attempt: status.attempt,
                    });
                return;
            }
        }
        self.open_camera_modal(window, cx);
    }

    pub(super) fn open_camera_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !cfg!(feature = "native-voice") {
            return;
        }
        if self.camera_modal.is_some() {
            return;
        }
        self.camera_modal_token = self.camera_modal_token.wrapping_add(1);
        let published = self.voice.camera_state.published();
        self.camera_modal = Some(CameraModal {
            selected: (!self.preferences.camera_device.is_empty())
                .then(|| self.preferences.camera_device.clone()),
            attempt_seen: self.voice.camera_state.attempt,
            effects_open: published,
            ..Default::default()
        });
        self.camera_devices_loading = true;
        self.camera_devices.clear();
        self.camera_effects_status_error = None;
        self.camera_effects_apply_error = None;
        self.drop_camera_image(window);
        // Pas d'activation par défaut : le focus reste sur la racine, où le
        // piège à Tab et Échap de la fenêtre fonctionne.
        self.focus.focus(window, cx);
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_camera_open(window, cx);
            cx.notify();
            return;
        }
        #[cfg(feature = "native-voice")]
        {
            self.backend
                .voice
                .dispatch(crate::voice::VoiceCommand::CameraDevices);
            let phase = self.voice.camera_state.phase;
            if !phase.active() {
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::CameraPreview(None));
            }
            self.spawn_camera_preview_pump(window, cx);
        }
        if published {
            self.start_camera_effects_poll(window, cx);
        }
        cx.notify();
    }

    /// Entrée ✦ de la tuile locale publiée : même modale, panneau ouvert, sans
    /// redémarrer capture ni piste.
    pub(super) fn open_camera_effects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.camera_modal.is_none() {
            self.open_camera_modal(window, cx);
        }
        if let Some(modal) = self.camera_modal.as_mut() {
            modal.effects_open = true;
        }
        self.start_camera_effects_poll(window, cx);
        cx.notify();
    }

    /// Libère la surface d'aperçu sans toucher à la caméra : publication
    /// confirmée, fin d'appel ou changement de salon. Aucun `CameraStop`,
    /// aucun rollback d'effets (un réglage demandé juste avant l'ACK reste en
    /// place) et aucune entrée de `videos` retirée.
    pub(super) fn release_camera_modal(&mut self, window: &mut Window, cx: &mut App) {
        if self.camera_modal.take().is_none() {
            return;
        }
        self.camera_background_requests.cancel();
        self.camera_pump_running = false;
        self.camera_effects_polling = false;
        self.drop_camera_image(window);
        self.focus.focus(window, cx);
    }

    /// Ferme la modale sans envoyer d'arrêt : le moteur a déjà invalidé la
    /// tentative (changement de salon, fin d'appel, état non actif).
    pub(super) fn abandon_camera_modal(&mut self, window: &mut Window, cx: &mut App) {
        self.release_camera_modal(window, cx);
    }

    /// Ferme la modale. Une caméra publiée (éditeur en direct) reste publiée ;
    /// une tentative encore privée est annulée avec son jeton.
    pub(super) fn close_camera_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(_modal) = self.camera_modal.take() else {
            return;
        };
        // Un import encore en cours devient tardif : son résultat ne doit plus
        // s'appliquer à la prochaine ouverture.
        self.camera_background_requests.cancel();
        self.camera_pump_running = false;
        self.camera_effects_polling = false;
        // Une édition non confirmée n'est pas conservée à la fermeture.
        self.camera_effects.rollback();
        self.drop_camera_image(window);
        #[cfg(debug_assertions)]
        if self.preview_mode {
            if !self.voice.camera_state.published() {
                self.preview_camera_stopped(cx);
            } else {
                self.preview_camera_write();
            }
            cx.notify();
            return;
        }
        if !self.voice.camera_state.published() {
            let attempt = self.voice.camera_state.attempt;
            if attempt != 0 {
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::CameraStop { attempt });
            }
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// « Activer » : uniquement la tentative prête que l'UI affiche. Le même
    /// prédicat que le bouton peint (`can_activate`) : un échec réseau
    /// réessayable laisse la phase `Ready` et doit rester cliquable.
    pub(super) fn activate_camera(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.camera_modal.as_mut() else {
            return;
        };
        let status = self.voice.camera_state.clone();
        if !crate::camera_effects_service::can_activate(
            status.phase,
            modal.awaiting_publish,
            modal.local_error.as_deref(),
        ) {
            return;
        }
        modal.publish = Some((status.attempt, status.session));
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_camera_activated(window, cx);
            return;
        }
        #[cfg(not(debug_assertions))]
        let _ = window;
        modal.awaiting_publish = true;
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::CameraPublish {
                attempt: status.attempt,
                session: status.session,
            });
        cx.notify();
    }

    /// Sélecteur : le périphérique choisi est mémorisé puis la nouvelle
    /// tentative remplace l'ancienne (jeton neuf, ancienne capture coupée).
    pub(super) fn select_camera_device(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self.camera_modal.as_mut() else {
            return;
        };
        modal.selected = Some(id.clone());
        modal.awaiting_publish = false;
        modal.local_error = None;
        self.preferences.camera_device = id.clone();
        self.persist();
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_camera_device(id, window, cx);
            return;
        }
        #[cfg(not(debug_assertions))]
        let _ = window;
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::CameraPreview(Some(id)));
        cx.notify();
    }

    pub(super) fn retry_camera_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(not(debug_assertions))]
        let _ = window;
        let Some(modal) = self.camera_modal.as_mut() else {
            return;
        };
        modal.awaiting_publish = false;
        modal.local_error = None;
        let device = modal.selected.clone();
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_camera_device(device.unwrap_or_default(), window, cx);
            return;
        }
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::CameraPreview(device));
        cx.notify();
    }

    /// Réaction à `VoiceEvent::State`. Rend vrai si la modale a été fermée.
    pub(super) fn sync_camera_state(
        &mut self,
        state: &crate::voice::VoiceSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.camera_modal.is_none() {
            return false;
        }
        if state.room.is_none() {
            // Changement de salon / fin d'appel : le moteur a déjà invalidé la
            // tentative, on ne renvoie pas d'arrêt et on libère l'image.
            self.release_camera_modal(window, cx);
            return true;
        }
        let status = &state.camera_state;
        let mut clear_image = false;
        let mut wake_preview = false;
        let mut published = false;
        let mut retryable = false;
        {
            let Some(modal) = self.camera_modal.as_mut() else {
                return false;
            };
            if modal.attempt_seen != status.attempt {
                modal.attempt_seen = status.attempt;
                modal.seq_seen = 0;
                modal.revision_seen = 0;
                clear_image = true;
                // Une première trame a pu arriver avant cet événement : sans
                // réveil, le pump attendrait une deuxième image qui peut ne
                // jamais venir (caméra lente ou arrêtée après la première).
                wake_preview = true;
            }
            if !status.phase.active() {
                clear_image = true;
            }
            // Seul l'ACK de la tentative ET de la session demandées par le
            // clic « Activer » ferme l'aperçu. Un état publié rejoué après
            // réouverture (éditeur en direct) ou une piste tardive d'une
            // autre tentative ne referme pas une autre modale.
            if let Some((attempt, session)) = modal.publish {
                if status.attempt == attempt
                    && status.session == session
                    && status.phase == crate::camera_state::CameraPhase::Published
                {
                    published = true;
                } else if status.attempt == attempt
                    && status.session == session
                    && ((status.phase == crate::camera_state::CameraPhase::Ready
                        && status.error.is_some())
                        || status.phase == crate::camera_state::CameraPhase::Error)
                {
                    // Échec réseau réessayable (Ready + erreur) : la capture
                    // reste prête, la modale reste ouverte avec l'erreur et
                    // « Activer » repart sur la même tentative. Un échec
                    // définitif garde aussi la surface pour lire l'erreur.
                    retryable = true;
                    modal.awaiting_publish = false;
                    modal.publish = None;
                }
            }
        }
        if wake_preview {
            self.backend.voice.notify_camera_preview();
        }
        if clear_image {
            self.drop_camera_image(window);
        }
        if retryable {
            cx.notify();
        }
        if published {
            // Publication confirmée : l'aperçu privé a rempli son rôle. On
            // libère la surface sans `CameraStop` et sans rollback : la piste
            // publiée, la tuile et le réglage demandé restent en place.
            self.release_camera_modal(window, cx);
            cx.notify();
            return true;
        }
        false
    }

    fn drop_camera_image(&mut self, window: &mut Window) {
        if let Some(image) = self.camera_image.take() {
            let _ = window.drop_image(image);
        }
    }

    /// Une seule tâche bornée : lecture de la dernière image moteur,
    /// conversion I420 → RGBA hors du fil GPUI, remplacement de `RenderImage`
    /// (l'ancienne est libérée). Le moteur réveille par un canal `watch`
    /// coalescé (dernière version seulement) : aucune file de frames, la
    /// première lecture se fait sans attendre, puis `seq` déduplique.
    #[cfg(feature = "native-voice")]
    fn spawn_camera_preview_pump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.camera_pump_running {
            return;
        }
        let Some(cancel) = self
            .camera_modal
            .as_ref()
            .map(|modal| modal.pump_cancel.subscribe())
        else {
            return;
        };
        self.camera_pump_running = true;
        let voice = self.backend.voice.clone();
        let token = self.camera_modal_token;
        let mut updates = voice.camera_preview_updates();
        cx.spawn_in(window, async move |view, cx| {
            let mut cancel = cancel;
            loop {
                let open = view
                    .update_in(cx, |this, _, _| {
                        this.camera_modal.is_some() && this.camera_modal_token == token
                    })
                    .unwrap_or(false);
                if !open {
                    break;
                }
                // Première lecture immédiate : le canal étant « dernière
                // version », une trame déjà présente n'attend pas un tick.
                if let Some((attempt, frame)) = voice.camera_preview_frame() {
                    let stamp = crate::camera::PreviewStamp {
                        attempt,
                        seq: frame.seq,
                        revision: frame.revision,
                    };
                    // Amorçage immédiat : le moteur fait foi même si l'UI n'a
                    // pas encore reçu l'événement State de cette tentative.
                    // On rebase la modale et on jette l'image de l'ancienne.
                    let (last_seq, rebased) = view
                        .update_in(cx, |this, _, _| {
                            this.camera_modal.as_ref().map_or((0, false), |modal| {
                                let (base_attempt, last_seq) = crate::camera::preview_rebase(
                                    modal.attempt_seen,
                                    modal.seq_seen,
                                    stamp,
                                );
                                (last_seq, base_attempt != modal.attempt_seen)
                            })
                        })
                        .unwrap_or((0, false));
                    if voice.camera_preview_is(attempt, stamp.seq, stamp.revision, last_seq) {
                        if rebased {
                            let _ = view.update_in(cx, |this, window, _| {
                                if this.camera_modal_token != token {
                                    return;
                                }
                                let Some(modal) = this.camera_modal.as_mut() else {
                                    return;
                                };
                                modal.attempt_seen = attempt;
                                modal.seq_seen = 0;
                                modal.revision_seen = 0;
                                this.drop_camera_image(window);
                            });
                        }
                        let seq = stamp.seq;
                        let revision = stamp.revision;
                        let image = cx
                            .background_executor()
                            .spawn(async move { camera_render_image(frame) })
                            .await;
                        let _ = view.update_in(cx, |this, window, cx| {
                            // La modale a pu être fermée, rouverte, ou la
                            // capture remplacée pendant la conversion : cette
                            // frame appartient à l'ancienne surface et ne doit
                            // pas être adoptée.
                            if this.camera_modal_token != token {
                                return;
                            }
                            let Some(modal) = this.camera_modal.as_mut() else {
                                return;
                            };
                            // Fin : même règle bon marché que le moteur ; le
                            // slot, la tentative ou la révision ont pu changer
                            // pendant la conversion.
                            let last_seq = modal.seq_seen;
                            if !this
                                .backend
                                .voice
                                .camera_preview_is(attempt, seq, revision, last_seq)
                            {
                                return;
                            }
                            modal.seq_seen = seq;
                            modal.revision_seen = revision;
                            if let Some(image) = image {
                                if let Some(old) = this.camera_image.replace(image) {
                                    let _ = window.drop_image(old);
                                }
                            }
                            cx.notify();
                        });
                    }
                } else {
                    // Slot vide ou révision d'effets remplacée : la copie
                    // affichée n'est plus celle demandée. On la retire une
                    // seule fois ; une rafale de la même révision ne clignote
                    // pas.
                    let _ = view.update_in(cx, |this, window, _| {
                        if this.camera_modal_token != token {
                            return;
                        }
                        let Some(modal) = this.camera_modal.as_mut() else {
                            return;
                        };
                        let control = crate::camera_effects::control();
                        let revision = control.revision();
                        if this.camera_image.is_some()
                            && (control.applying() || modal.revision_seen != revision)
                        {
                            modal.revision_seen = revision;
                            this.drop_camera_image(window);
                        }
                    });
                }
                // Aucune image nouvelle : attendre le réveil du moteur, ou
                // la fermeture de la modale (le canal d'annulation se ferme
                // quand `CameraModal` est libérée). `changed()` est
                // cancel-safe : aucune trame n'est perdue entre deux tours.
                let closed = tokio::select! {
                    changed = updates.changed() => changed.is_err(),
                    _ = cancel.changed() => true,
                };
                if closed {
                    break;
                }
            }
            let _ = view.update_in(cx, |this, _, _| {
                // Seul le pump de la modale courante rend le drapeau : un
                // ancien pump qui s'arrête après une réouverture ne doit pas
                // autoriser une seconde tâche en parallèle.
                if this.camera_modal_token == token {
                    this.camera_pump_running = false;
                }
            });
        })
        .detach();
    }

    #[cfg(not(feature = "native-voice"))]
    fn spawn_camera_preview_pump(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// Panneau d'effets — implémentation partagée avec Paramètres → Caméra
    /// dans `camera_effects_ui.rs` (mêmes tuiles, mêmes actions).
    fn camera_effects_slot(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.camera_effects_panel(cx)
    }

    /// Pas de flou Tauri : 4–24, pas de 2, bornes incluses.
    pub(super) fn adjust_camera_blur(&mut self, steps: i8, cx: &mut Context<Self>) {
        let current = self.camera_effects.editing["blur"]
            .as_u64()
            .unwrap_or(12)
            .clamp(4, 24) as u8;
        let next = if steps <= -99 {
            4
        } else if steps >= 99 {
            24
        } else {
            crate::camera_effects_service::blur_step(current, steps)
        };
        self.apply_camera_effect_patch("blur", json!(next), cx);
    }

    /// Une seule logique d'effets : édition immédiate, version croissante,
    /// succès seul persisté, échec = retour à la dernière configuration
    /// confirmée par le moteur.
    pub(super) fn apply_camera_effect_patch(
        &mut self,
        key: &str,
        value: Value,
        cx: &mut Context<Self>,
    ) {
        let next =
            crate::camera_effects_service::patch(self.camera_effects.editing.clone(), key, value);
        self.apply_camera_effects_value(next, cx);
    }

    /// Applique un objet complet (import d'un fond : chemin + nom + mode en
    /// une seule version, pour ne jamais persister un état intermédiaire).
    pub(super) fn apply_camera_effects_value(&mut self, next: Value, cx: &mut Context<Self>) {
        let next =
            crate::camera_effects_service::with_accent(next, &theme::tokens(&self.preferences));
        let version = self.camera_effects.request(next.clone());
        self.camera_effects_apply_error = None;
        self.camera_effects_ready = false;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_camera_effects_apply(version, next, cx);
            return;
        }
        #[cfg(feature = "native-voice")]
        {
            let settings =
                serde_json::from_value::<sion_camera_effects::Settings>(next).unwrap_or_default();
            self.backend
                .voice
                .dispatch(crate::voice::VoiceCommand::CameraEffects { version, settings });
        }
        cx.notify();
    }

    pub(super) fn reset_camera_effects(&mut self, cx: &mut Context<Self>) {
        let next = crate::camera_effects_service::reset_keeping_background(
            self.camera_effects.editing.clone(),
        );
        let next =
            crate::camera_effects_service::with_accent(next, &theme::tokens(&self.preferences));
        let version = self.camera_effects.request(next.clone());
        self.camera_effects_apply_error = None;
        self.camera_effects_ready = false;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_camera_effects_apply(version, next, cx);
            return;
        }
        #[cfg(feature = "native-voice")]
        {
            let settings =
                serde_json::from_value::<sion_camera_effects::Settings>(next).unwrap_or_default();
            self.backend
                .voice
                .dispatch(crate::voice::VoiceCommand::CameraEffects { version, settings });
        }
        cx.notify();
    }

    /// Sonde l'état du processeur toutes les 800 ms, une seule tâche, arrêtée
    /// avec le panneau (Tauri : `getCameraEffectsStatus` en boucle).
    pub(super) fn start_camera_effects_poll(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.camera_effects_polling {
            return;
        }
        self.camera_effects_polling = true;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.camera_effects_ready = self.voice.camera_state.attempt != 0;
            return;
        }
        #[cfg(feature = "native-voice")]
        {
            let voice = self.backend.voice.clone();
            cx.spawn_in(window, async move |view, cx| {
                loop {
                    let open = view
                        .update_in(cx, |this, _, _| {
                            this.camera_modal
                                .as_ref()
                                .is_some_and(|modal| modal.effects_open)
                        })
                        .unwrap_or(false);
                    if !open {
                        break;
                    }
                    voice.dispatch(crate::voice::VoiceCommand::CameraEffectsStatus);
                    cx.background_executor()
                        .timer(Duration::from_millis(800))
                        .await;
                }
                let _ = view.update_in(cx, |this, _, _| {
                    this.camera_effects_polling = false;
                });
            })
            .detach();
        }
        #[cfg(not(feature = "native-voice"))]
        let _ = window;
    }

    pub(super) fn render_camera_preview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(modal) = self.camera_modal.as_ref() else {
            return div().into_any_element();
        };
        let p = self.palette;
        let status = self.voice.camera_state.clone();
        let published = status.published();
        let effects_open = modal.effects_open;
        let busy = matches!(status.phase, crate::camera_state::CameraPhase::Publishing);
        let selected_label = modal
            .selected
            .as_ref()
            .and_then(|id| {
                self.camera_devices
                    .iter()
                    .find(|device| &device.id == id)
                    .map(|device| device.label.clone())
            })
            .or_else(|| {
                status.device_id.as_ref().and_then(|id| {
                    self.camera_devices
                        .iter()
                        .find(|device| &device.id == id)
                        .map(|device| device.label.clone())
                })
            })
            .unwrap_or_else(|| t("camera.device").to_owned());
        let error = modal
            .local_error
            .clone()
            .or_else(|| self.camera_effects_apply_error.clone())
            .or_else(|| status.error.clone());
        // Erreur de publication : Tauri garde la capture prête et permet de
        // réessayer. Seule une erreur locale (périphérique, import) bloque.
        let can_activate = crate::camera_effects_service::can_activate(
            status.phase,
            modal.awaiting_publish,
            modal.local_error.as_deref(),
        );

        let mut preview = div()
            .id("camera-preview-frame")
            .relative()
            .w_full()
            .h(px(232.))
            .rounded(px(14.))
            .overflow_hidden()
            .bg(rgb(0x000000))
            .child(self.record_bounds("camera-preview-frame"));
        if let Some(image) = self.camera_image.clone() {
            preview = preview.child(
                img(image)
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::ScaleDown),
            );
        } else {
            let waiting = if self.camera_devices_loading {
                t("chat.loading").to_owned()
            } else if self.camera_devices.is_empty() {
                t("camera.noDevice").to_owned()
            } else {
                t("camera.waiting").to_owned()
            };
            preview = preview.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(0xffffff))
                    .text_size(px(12.))
                    .child(waiting)
                    .child(self.record_bounds("camera-waiting")),
            );
        }

        preview = preview.child(
            self.control("camera-effects-toggle", UiAction::CameraEffectsToggle, cx)
                .absolute()
                .bottom(px(7.))
                .right(px(7.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5.))
                .h(px(30.))
                .px(px(9.))
                .rounded(px(9.))
                .border_1()
                .border_color(if effects_open {
                    p.accent
                } else {
                    p.outline_variant
                })
                .bg(p.high)
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.accent)
                .child("✦")
                .child(t("camera.effects.title"))
                .child(self.record_bounds("camera-effects-toggle")),
        );

        let mut left = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(14.))
            .child(preview);

        if !published && !self.camera_devices.is_empty() {
            let view = cx.entity().downgrade();
            let choices = self
                .camera_devices
                .iter()
                .map(|device| (device.id.clone(), device.label.clone()))
                .collect::<Vec<_>>();
            let field = Button::new("camera-device")
                .ghost()
                .w_full()
                .h(px(38.))
                .px(px(12.))
                .rounded(px(12.))
                .border_1()
                .border_color(p.border)
                .bg(p.high)
                .text_size(px(13.))
                .text_color(p.text)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(selected_label.clone()),
                )
                .dropdown_caret(true)
                .dropdown_menu(move |mut menu, _, _| {
                    for (id, label) in &choices {
                        let view = view.clone();
                        let id = id.clone();
                        menu = menu.item(PopupMenuItem::new(label.clone()).on_click(
                            move |_, window, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.act(UiAction::CameraDevice(id.clone()), window, cx)
                                });
                            },
                        ));
                    }
                    menu
                });
            left = left.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(t("camera.device"))
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .child(field)
                            .child(self.record_bounds("camera-device")),
                    ),
            );
        }

        if !published
            && status.phase == crate::camera_state::CameraPhase::Error
            && !self.camera_devices.is_empty()
        {
            left = left.child(
                self.control("camera-retry", UiAction::CameraRetry, cx)
                    .relative()
                    .w_full()
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.high)
                    .text_size(px(12.))
                    .text_color(p.text)
                    .child(t("camera.retry"))
                    .child(self.record_bounds("camera-retry")),
            );
        }

        let effects = self.camera_effects_slot(cx);
        let narrow = f32::from(window.viewport_size().width) < 900.;
        let mut body = div()
            .id("camera-modal-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(14.))
            .overflow_y_scroll();
        if let Some(effects) = effects {
            let layout = if narrow {
                div().flex().flex_col().gap(px(16.)).child(left)
            } else {
                div()
                    .flex()
                    .items_start()
                    .gap(px(24.))
                    .child(left)
                    .child(div().w(px(1.5)).flex_shrink_0())
            };
            body = body.child(layout.child(effects));
        } else {
            body = body.child(left);
        }

        if error
            .as_deref()
            .is_some_and(|error| !error.trim().is_empty())
        {
            body = body.child(
                div()
                    .relative()
                    .text_size(px(12.))
                    .text_color(p.error)
                    .child(error.clone().unwrap_or_default())
                    .child(self.record_bounds("camera-error")),
            );
        }

        let mut footer = div()
            .flex()
            .flex_shrink_0()
            .justify_end()
            .items_center()
            .gap(px(8.))
            .mt(px(20.))
            .pt(px(16.))
            .border_t_1()
            .border_color(p.border);
        // Éditeur en direct (caméra publiée) : aucun pied « Terminer ». On le
        // referme par ×, Échap ou le voile, sans arrêter la caméra.
        if !published {
            footer = footer
                .child(
                    self.control("camera-cancel", UiAction::CameraModalClose, cx)
                        .px(px(15.))
                        .py(px(9.))
                        .min_h(px(36.))
                        .rounded(px(12.))
                        .bg(p.high)
                        .text_size(px(12.))
                        .text_color(p.text)
                        .child(t("camera.cancel"))
                        .child(self.record_bounds("camera-cancel")),
                )
                .child(if can_activate {
                    self.filled_button(
                        "camera-activate",
                        t("camera.activate").to_owned(),
                        UiAction::CameraActivate,
                        cx,
                    )
                    .relative()
                    .child(self.record_bounds("camera-activate"))
                } else {
                    div()
                        .id("camera-activate")
                        .relative()
                        .flex()
                        .items_center()
                        .justify_center()
                        .px(px(15.))
                        .py(px(9.))
                        .min_h(px(36.))
                        .rounded(px(12.))
                        .bg(p.accent.opacity(0.45))
                        .text_size(px(13.))
                        .text_color(p.on_accent.opacity(0.6))
                        .child(t("camera.activate"))
                        .child(self.record_bounds("camera-activate"))
                });
        }

        let dialog = div()
            .id("camera-dialog")
            .relative()
            .flex()
            .flex_col()
            .w(px(if effects_open { 840. } else { 460. }))
            .max_w_full()
            .max_h(relative(0.94))
            .p(px(24.))
            .rounded(px(20.))
            .border_1()
            .border_color(p.border)
            .bg(p.surface)
            .text_color(p.text)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.record_bounds("camera-dialog"));
        let header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(Icon::new(IconName::CameraOn).size(px(18.)))
                    .child(t("camera.title"))
                    .child(self.record_bounds("camera-title")),
            )
            .child(
                self.icon_control("camera-close", IconName::X, UiAction::CameraModalClose, cx)
                    .w(px(32.))
                    .h(px(32.))
                    .rounded(px(10.))
                    .tooltip(|window, cx| {
                        gpui_component::tooltip::Tooltip::new(t("chat.close")).build(window, cx)
                    })
                    .relative()
                    .child(self.record_bounds("camera-close")),
            );
        let hint = div()
            .flex_shrink_0()
            .my(px(12.))
            .text_size(px(12.))
            .text_color(p.muted)
            .child(t(if published {
                "camera.effects.liveHint"
            } else {
                "camera.previewHint"
            }));
        let status_line = if busy {
            Some(t("chat.loading").to_owned())
        } else {
            None
        };
        let mut dialog = dialog
            .child(header)
            .child(hint)
            .when_some(status_line, |dialog, line| {
                dialog.child(
                    div()
                        .flex_shrink_0()
                        .pb(px(8.))
                        .text_size(px(12.))
                        .text_color(p.accent)
                        .child(line),
                )
            })
            .child(self.with_scrollbar(
                "camera-modal-body",
                ScrollbarAxis::Vertical,
                body,
            ));
        if !published {
            dialog = dialog.child(footer);
        }

        self.modal_backdrop(
            "camera-backdrop",
            gpui::rgba(0x000000aa),
            Some(Self::camera_backdrop_close),
            cx,
        )
        .flex()
        .items_center()
        .justify_center()
        .p(px(16.))
        .child(dialog)
        .into_any_element()
    }

    fn camera_backdrop_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_camera_modal(window, cx);
    }
}

#[cfg(debug_assertions)]
impl SionApp {
    fn preview_camera_devices() -> Vec<crate::camera::CameraDevice> {
        vec![
            crate::camera::CameraDevice {
                id: "fixture-camera-0".into(),
                label: "Caméra de test".into(),
                front: true,
            },
            crate::camera::CameraDevice {
                id: "fixture-camera-1".into(),
                label: "Caméra miroir".into(),
                front: false,
            },
        ]
    }

    pub(super) fn preview_camera_write(&self) {
        let status = &self.voice.camera_state;
        let modal = self.camera_modal.as_ref();
        let value = json!({
            "attempt": status.attempt,
            "session": status.session,
            "phase": status.phase.label(),
            "published": status.published(),
            "camera": self.voice.camera,
            "device": status.device_id,
            "activations": self.preview_camera_counts[0],
            "stops": self.preview_camera_counts[1],
            "previews": self.preview_camera_counts[2],
            "open": modal.is_some(),
            "room": self.voice.room,
            "effects": self.camera_effects.editing,
            "effectsApplied": self.camera_effects.applied,
            "effectsVersion": self.camera_effects.version,
            "effectsReady": self.camera_effects_ready,
            "effectsError": self.camera_effects_apply_error,
            "backgroundImportPending": self.camera_background_requests.pending().is_some(),
            "effectsTab": modal.map(|modal| modal.effects_tab),
            "effectsOpen": modal.map(|modal| modal.effects_open),
            "cameraSettings": self.preferences.camera_settings,
        });
        let _ = std::fs::write(
            self.backend.directory.join("preview-camera.json"),
            value.to_string(),
        );
    }

    pub(super) fn preview_camera_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let live = self.voice.camera_state.published();
        let devices = Self::preview_camera_devices();
        let selected = self
            .camera_modal
            .as_ref()
            .and_then(|modal| modal.selected.clone())
            .or_else(|| devices.first().map(|device| device.id.clone()));
        self.camera_devices = devices;
        self.camera_devices_loading = false;
        self.preview_camera_command(window, cx);
        if live {
            // Éditeur en direct depuis ✦ : la tentative publiée et la capture
            // restent intactes, aucune nouvelle préparation.
            if let Some(modal) = self.camera_modal.as_mut() {
                modal.selected = self
                    .voice
                    .camera_state
                    .device_id
                    .clone()
                    .or(selected);
                modal.attempt_seen = self.voice.camera_state.attempt;
            }
            self.preview_camera_write();
            cx.notify();
            return;
        }
        if let Some(modal) = self.camera_modal.as_mut() {
            modal.selected = selected.clone();
            modal.attempt_seen = 1;
        }
        self.voice.camera = false;
        self.voice.camera_state = crate::camera_state::CameraStatus {
            attempt: 1,
            session: 1,
            phase: crate::camera_state::CameraPhase::Preparing,
            device_id: selected,
            error: None,
        };
        self.preview_camera_write();
        self.preview_camera_ready_later(1, 1, 1400, window, cx);
        cx.notify();
    }

    /// Canal de contrôle de la fixture : rejoue un ACK de publication déjà
    /// constaté après réouverture de l'éditeur en direct. Il ne doit fermer
    /// aucune surface.
    fn preview_camera_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use std::sync::atomic::{AtomicBool, Ordering};
        static STARTED: AtomicBool = AtomicBool::new(false);
        if STARTED.swap(true, Ordering::Relaxed) {
            return;
        }
        let command = self
            .backend
            .directory
            .join("preview-camera-command.json");
        cx.spawn_in(window, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(30))
                    .await;
                let Ok(bytes) = std::fs::read(&command) else {
                    continue;
                };
                let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
                    continue;
                };
                let _ = std::fs::remove_file(&command);
                let updated = view.update_in(cx, |this, window, cx| {
                    if value["action"].as_str() == Some("replay-published") {
                        let mut state = this.voice.clone();
                        state.camera_state.phase = crate::camera_state::CameraPhase::Published;
                        state.camera_state.error = None;
                        // Même chemin que le moteur : l'état passe par
                        // `sync_camera_state` avant son affectation.
                        let _ = this.sync_camera_state(&state, window, cx);
                        this.voice = state;
                        this.preview_camera_write();
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn preview_camera_ready_later(
        &mut self,
        attempt: u64,
        seq: u64,
        delay: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay))
                .await;
            let _ = view.update_in(cx, |this, window, cx| {
                if this.voice.camera_state.attempt != attempt || this.camera_modal.is_none() {
                    return;
                }
                this.voice.camera_state.phase = crate::camera_state::CameraPhase::Ready;
                if let Some(fixture) = this.camera_modal.as_mut() {
                    fixture.seq_seen = 0;
                }
                if let Some(old) = this.camera_image.replace(preview_camera_fixture_image(seq)) {
                    let _ = window.drop_image(old);
                }
                this.preview_camera_write();
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn preview_camera_activated(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(modal) = self.camera_modal.as_mut() else {
            return;
        };
        modal.awaiting_publish = true;
        self.preview_camera_counts[0] += 1;
        // Première activation sous ce drapeau : échec réseau réessayable, comme
        // `CameraMachine::publish_failed` (phase prête, jeton inchangé).
        let fail = std::env::var_os("SION_GPUI_PREVIEW_CAMERA_FAIL_FIRST").is_some()
            && self.preview_camera_counts[0] == 1;
        self.voice.camera_state.phase = crate::camera_state::CameraPhase::Publishing;
        self.voice.camera_state.error = None;
        self.preview_camera_write();
        let attempt = self.voice.camera_state.attempt;
        let session = self.voice.camera_state.session;
        cx.spawn_in(window, async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(260))
                .await;
            let _ = view.update_in(cx, |this, window, cx| {
                if this.voice.camera_state.attempt != attempt || this.camera_modal.is_none() {
                    return;
                }
                let mut state = this.voice.clone();
                if fail {
                    state.camera_state.phase = crate::camera_state::CameraPhase::Ready;
                    state.camera_state.error =
                        Some("Publication caméra refusée (essai de contrôle)".into());
                    state.camera = false;
                } else {
                    state.camera_state.phase = crate::camera_state::CameraPhase::Published;
                    state.camera_state.session = session;
                    state.camera_state.error = None;
                    state.camera = true;
                }
                // Même chemin que le moteur : `sync_camera_state` reçoit
                // l'état AVANT son affectation et décide seul de fermer.
                let _ = this.sync_camera_state(&state, window, cx);
                this.voice = state;
                this.preview_camera_write();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Fixture : applique un réglage après un court délai, comme le moteur
    /// (préparation puis prêt). Aucun appareil, aucun appel.
    pub(super) fn preview_camera_effects_apply(
        &mut self,
        version: u64,
        settings: Value,
        cx: &mut Context<Self>,
    ) {
        self.preview_camera_write();
        cx.spawn(async move |view, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(260))
                .await;
            let _ = view.update(cx, |this, cx| {
                if this.camera_effects.applied(version, settings.clone()) {
                    this.preferences.camera_settings = settings;
                    this.camera_effects_ready = true;
                    this.camera_effects_apply_error = None;
                    this.persist();
                }
                this.preview_camera_write();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn preview_camera_stopped(&mut self, cx: &mut Context<Self>) {
        self.preview_camera_counts[1] += 1;
        self.voice.camera = false;
        self.voice.camera_state = Default::default();
        self.preview_camera_write();
        cx.notify();
    }

    pub(super) fn preview_camera_device(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(modal) = self.camera_modal.as_mut() else {
            return;
        };
        modal.awaiting_publish = false;
        modal.selected = Some(id.clone());
        self.preview_camera_counts[2] += 1;
        self.voice.camera = false;
        self.voice.camera_state = crate::camera_state::CameraStatus {
            attempt: self.voice.camera_state.attempt + 1,
            session: self.voice.camera_state.session,
            phase: crate::camera_state::CameraPhase::Preparing,
            device_id: Some(id),
            error: None,
        };
        let attempt = self.voice.camera_state.attempt;
        self.preview_camera_write();
        self.preview_camera_ready_later(attempt, attempt, 320, window, cx);
        cx.notify();
    }
}

#[cfg(debug_assertions)]
fn preview_camera_fixture_image(seed: u64) -> Arc<RenderImage> {
    // Image de preuve : dégradé coloré, jamais une webcam réelle.
    let (width, height) = (320u32, 180u32);
    let mut rgba = image::RgbaImage::new(width, height);
    for (x, y, pixel) in rgba.enumerate_pixels_mut() {
        let r = (40 + (x * 180 / width) + (seed as u32 % 23)) as u8;
        let g = (60 + (y * 120 / height)) as u8;
        let b = (90 + ((x + y) * 70 / (width + height))) as u8;
        *pixel = image::Rgba([r, g, b, 255]);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]))
}

/// Conversion I420 → RGBA hors du fil GPUI. La même API que `video_pump`
/// (`to_argb`, tampon RGBA) évite une seconde convention de canaux.
#[cfg(feature = "native-voice")]
fn camera_render_image(frame: crate::camera::PreviewFrame) -> Option<Arc<RenderImage>> {
    crate::camera::preview_render_image(frame)
}
