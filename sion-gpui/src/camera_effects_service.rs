//! Versioned application of the camera effects: a single logic for the preview
//! dialog and the Settings → Camera page.
//!
//! The growing version rejects the stale answers, only a success updates
//! `applied`, and a failure gives back the last configuration really applied.
//! The engine command persists this same pair.

use crate::sync_ext::LockExt;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Effective configuration of the webcam effects: the only authority after the
/// first application. The persisted preferences only serve the bootstrap, when
/// first needed; a capture never reads them again.
#[derive(Clone, Debug)]
pub struct EffectiveCamEffects {
    /// Version of the request that gave these settings (0 = bootstrap).
    pub version: u64,
    /// Settings really installed by the engine, limits included.
    pub settings: sion_camera_effects::Settings,
    /// Revision of the engine at the commit: a difference signals a drift
    /// (stale work or external reconfiguration) to repair.
    pub revision: u64,
}

/// Result of a request.
#[derive(Debug)]
pub enum ApplyOutcome {
    /// The engine carries this configuration, recorded under this version.
    Applied(EffectiveCamEffects),
    /// Version already satisfied: nothing was reconfigured.
    Stale,
    /// A more recent request was declared during the work: nothing is recorded,
    /// the winning request will configure the engine.
    Superseded,
    /// The engine refused (missing local background, etc.): the old
    /// configuration stays active and the version does not move.
    Failed(String),
}

/// In-memory authority, serialised by a lock: bootstrap and applications cannot
/// interleave. All the methods call the engine and must run on a blocking job,
/// never on the GPUI thread or in a callback.
pub struct CameraEffectsAuthority {
    /// Persisted settings of the start, defaults included like the UI.
    bootstrap: sion_camera_effects::Settings,
    state: Mutex<Option<EffectiveCamEffects>>,
    /// Last version declared by a request, even before its work: an older
    /// result must never be recorded.
    requested: AtomicU64,
}

impl CameraEffectsAuthority {
    /// `stored` is read **only once**: `Preferences::camera_settings` at
    /// startup. A partial object receives the defaults.
    pub fn new(stored: Value) -> Self {
        let bootstrap = serde_json::from_value::<sion_camera_effects::Settings>(normalized(stored))
            .unwrap_or_default();
        Self {
            bootstrap,
            state: Mutex::new(None),
            requested: AtomicU64::new(0),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<EffectiveCamEffects>> {
        self.state.lock_or_recover()
    }

    /// Installs `settings` under `version` and returns what the engine really
    /// kept (bounded blur, etc.). To call with the lock held.
    fn install(
        &self,
        control: &sion_camera_effects::Control,
        version: u64,
        settings: &sion_camera_effects::Settings,
    ) -> Result<EffectiveCamEffects, String> {
        control.configure(settings.clone())?;
        Ok(EffectiveCamEffects {
            version,
            settings: control.settings(),
            revision: control.revision(),
        })
    }

    /// Brings the engine to the effective configuration, only once.
    ///
    /// - first need: applies the persisted bootstrap;
    /// - drifted engine (revision changed by stale work): installs the
    ///   remembered configuration again, never a preference read again;
    /// - engine already at this revision: does not reconfigure, so no needless
    ///   revision nor a new one at restart.
    ///
    /// An invalid bootstrap (missing local background) returns the error: the
    /// caller keeps the failure and does not fall back to default settings.
    pub fn ensure(
        &self,
        control: &sion_camera_effects::Control,
    ) -> Result<EffectiveCamEffects, String> {
        let mut state = self.lock();
        if let Some(installed) = state.as_ref() {
            if control.revision() == installed.revision {
                return Ok(installed.clone());
            }
            // Drift: the engine moved without the authority recording it. The
            // last real configuration is installed again, same version.
            let repaired = self.install(control, installed.version, &installed.settings)?;
            *state = Some(repaired.clone());
            return Ok(repaired);
        }
        let installed = self.install(control, 0, &self.bootstrap)?;
        *state = Some(installed.clone());
        Ok(installed)
    }

    /// Applies a versioned request. The version check and the commit happen
    /// under the same lock as `ensure`; a result whose version is no longer the
    /// last declared one is never recorded.
    pub fn apply(
        &self,
        control: &sion_camera_effects::Control,
        version: u64,
        settings: sion_camera_effects::Settings,
    ) -> ApplyOutcome {
        self.requested.fetch_max(version, Ordering::AcqRel);
        let mut state = self.lock();
        if let Some(installed) = state.as_ref()
            && version <= installed.version {
                return ApplyOutcome::Stale;
            }
        match control.configure(settings) {
            Ok(()) => {}
            Err(error) => return ApplyOutcome::Failed(error),
        }
        // Lock still held: a more recent request already declared makes this
        // work obsolete. Neither version nor settings are recorded; the winning
        // request takes the lock right after.
        if self.requested.load(Ordering::Acquire) > version {
            return ApplyOutcome::Superseded;
        }
        let effective = EffectiveCamEffects {
            version,
            settings: control.settings(),
            revision: control.revision(),
        };
        *state = Some(effective.clone());
        ApplyOutcome::Applied(effective)
    }

    /// Declares a more recent request without running it: reproduces the real
    /// state where a newer command has already taken its turn while an old one
    /// still configures the engine.
    #[cfg(test)]
    pub fn declare_request(&self, version: u64) {
        self.requested.fetch_max(version, Ordering::AcqRel);
    }
}

/// Backgrounds, in the order in which they are offered.
pub const BACKGROUNDS: [&str; 5] = ["none", "blur", "aurora", "sion", "image"];
pub const FILTERS: [&str; 5] = ["none", "mono", "cinema", "vhs", "pixel"];
pub const ACCESSORIES: [&str; 4] = ["none", "glasses", "moustache", "laugh"];

/// Editable settings and last configuration confirmed by the engine.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectsFlow {
    /// Version of the last request sent.
    pub version: u64,
    /// Version of the last recorded success (0 = bootstrap). An intermediate
    /// success, more recent than this one but not the last request yet, proves
    /// what the engine really carries: it must be persisted without replacing
    /// an edit being prepared.
    pub confirmed_version: u64,
    /// Displayed settings (may differ from `applied` during the sending).
    pub editing: Value,
    /// Last configuration whose application the engine confirmed.
    pub applied: Value,
}

impl EffectsFlow {
    pub fn new(settings: Value) -> Self {
        let settings = normalized(settings);
        Self {
            version: 0,
            confirmed_version: 0,
            editing: settings.clone(),
            applied: settings,
        }
    }

    /// Opens a request: new version, immediate edit. Returns the version to
    /// attach to the engine command.
    pub fn request(&mut self, settings: Value) -> u64 {
        self.version += 1;
        self.editing = settings;
        self.version
    }

    /// Success of a version more recent than the last confirmed one. The result
    /// tells whether the configuration must be persisted: an intermediate
    /// success (a more recent request has already left) does represent the
    /// state of the engine and must be. Only the ACK of the last request
    /// replaces `editing`; an answer already confirmed is ignored.
    pub fn applied(&mut self, version: u64, settings: Value) -> bool {
        if version <= self.confirmed_version || version > self.version {
            return false;
        }
        self.confirmed_version = version;
        self.applied = settings.clone();
        if version == self.version {
            self.editing = settings;
        }
        true
    }

    /// Failure: only when it carries the last requested version and is not
    /// already confirmed. The edit goes back to the last configuration really
    /// applied and the error is returned.
    pub fn failed(&mut self, version: u64, error: String) -> Option<String> {
        if version != self.version || version <= self.confirmed_version {
            return None;
        }
        self.editing = self.applied.clone();
        Some(error)
    }

    /// Local rollback (closing, cancelled import): nothing is sent.
    pub fn rollback(&mut self) {
        self.editing = self.applied.clone();
    }
}

/// Completes a partial persisted object with the defaults, so that a first
/// setting does not erase the remembered blur or accent.
pub fn normalized(settings: Value) -> Value {
    let mut defaults = serde_json::to_value(sion_camera_effects::Settings::default())
        .unwrap_or_else(|_| json!({}));
    if let (Some(base), Some(stored)) = (defaults.as_object_mut(), settings.as_object()) {
        for (key, value) in stored {
            base.insert(key.clone(), value.clone());
        }
    }
    defaults
}

/// A complete setting with the accent of the theme, written again before each
/// application.
pub fn with_accent(mut settings: Value, tokens: &std::collections::BTreeMap<String, String>) -> Value {
    if let Some(primary) = tokens.get("primary").filter(|value| valid_hex(value)) {
        settings["accent"] = json!(primary);
    }
    settings
}

pub fn valid_hex(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// Flou Tauri : `min=4 max=24 step=2`, bornes incluses.
pub fn blur_step(current: u8, delta: i8) -> u8 {
    let next = current as i16 + delta as i16 * 2;
    next.clamp(4, 24) as u8
}

/// Reset: all the effects by default, but the imported personal background
/// (path and name) is kept.
pub fn reset_keeping_background(mut settings: Value) -> Value {
    let path = settings
        .get("backgroundPath")
        .cloned()
        .unwrap_or_else(|| json!(""));
    let name = settings
        .get("backgroundName")
        .cloned()
        .unwrap_or_else(|| json!(""));
    settings = json!({
        "background": "none",
        "backgroundPath": path,
        "backgroundName": name,
        "blur": 12,
        "filter": "none",
        "light": false,
        "autoFrame": false,
        "outline": false,
        "accessory": "none",
    });
    settings
}

/// Changes a setting in the persisted JSON object. `device` is not an effect:
/// it is remembered by `Preferences::camera_device`, never here.
pub fn patch(mut settings: Value, key: &str, value: Value) -> Value {
    if let Some(object) = settings.as_object_mut() {
        object.insert(key.to_owned(), value);
    }
    settings
}

/// Capture without a usable frame: "Enable" stays inert. A **publication**
/// error (network) leaves the same attempt ready to be tried again: it keeps
/// its message but does not block the button. A local error (device, import)
/// blocks.
pub fn can_activate(phase: crate::camera_state::CameraPhase, awaiting: bool, local_error: Option<&str>) -> bool {
    phase == crate::camera_state::CameraPhase::Ready && !awaiting && local_error.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera_state::CameraPhase;

    fn settings() -> Value {
        json!({
            "background": "none",
            "backgroundPath": "",
            "backgroundName": "",
            "blur": 12,
            "filter": "none",
            "light": false,
            "autoFrame": false,
            "outline": false,
            "accent": "#78c8b0",
            "accessory": "none",
        })
    }

    #[test]
    fn un_objet_persiste_partiel_recoit_les_defauts_tauri() {
        let flow = EffectsFlow::new(json!({}));
        assert_eq!(flow.editing["blur"], 12);
        assert_eq!(flow.editing["background"], "none");
        assert_eq!(flow.editing["filter"], "none");
        assert_eq!(flow.editing["accent"], "#78c8b0");
        let partial = EffectsFlow::new(json!({"filter": "vhs"}));
        assert_eq!(partial.editing["filter"], "vhs");
        assert_eq!(partial.editing["blur"], 12);
    }

    #[test]
    fn un_succes_intermediaire_confirme_le_moteur_sans_ecraser_l_edition() {
        let mut flow = EffectsFlow::new(settings());
        let first = flow.request(patch(settings(), "filter", json!("mono")));
        let second = flow.request(patch(settings(), "filter", json!("vhs")));
        assert!(first < second);
        // The answer of the first request arrives after the second: it
        // describes what the engine really carries, so it is persisted.
        assert!(flow.applied(first, patch(settings(), "filter", json!("mono"))));
        assert_eq!(flow.applied["filter"], "mono");
        // The selection being prepared stays intact.
        assert_eq!(flow.editing["filter"], "vhs");
        // A duplicate of this same ACK no longer persists anything.
        assert!(!flow.applied(first, patch(settings(), "filter", json!("cinema"))));
        assert_eq!(flow.applied["filter"], "mono");
        // Only the ACK of the last request replaces the edit.
        assert!(flow.applied(second, patch(settings(), "filter", json!("vhs"))));
        assert_eq!(flow.editing["filter"], "vhs");
    }

    #[test]
    fn un_ack_flou_arrive_apres_une_demande_image_echouee_reste_effectif() {
        // Sequence: Aurora as the bootstrap, Blur accepted by the engine, then
        // the UI asks for Image before it handled the Blur ACK.
        let mut flow = EffectsFlow::new(patch(settings(), "background", json!("aurora")));
        let blur = flow.request(patch(settings(), "background", json!("blur")));
        let image = flow.request(patch(settings(), "background", json!("image")));
        // Intermediate success: the engine carries Blur, which must be
        // persisted without replacing the Image being prepared.
        assert!(flow.applied(blur, patch(settings(), "background", json!("blur"))));
        assert_eq!(flow.applied["background"], "blur");
        assert_eq!(flow.editing["background"], "image");
        // Image fails (invalid personal background): back to the last setting
        // really installed, Blur, never the earlier Aurora.
        let error = flow.failed(image, "fond personnel introuvable".into());
        assert_eq!(error.as_deref(), Some("fond personnel introuvable"));
        assert_eq!(flow.editing["background"], "blur");
        assert_eq!(flow.applied["background"], "blur");
        // An older ACK, already confirmed, no longer changes anything.
        assert!(!flow.applied(blur, patch(settings(), "background", json!("aurora"))));
        assert_eq!(flow.applied["background"], "blur");
        assert_eq!(flow.editing["background"], "blur");
    }

    #[test]
    fn un_succes_tardif_isole_n_ecrase_pas_une_selection_en_preparation() {
        let mut flow = EffectsFlow::new(settings());
        let blur = flow.request(patch(settings(), "blur", json!(16)));
        let vhs = flow.request(patch(settings(), "filter", json!("vhs")));
        // The Blur success arrives while VHS is already prepared: it confirms
        // the engine without touching the displayed selection.
        assert!(flow.applied(blur, patch(settings(), "blur", json!(16))));
        assert_eq!(flow.applied["blur"], 16);
        assert_eq!(flow.editing["filter"], "vhs");
        assert_eq!(flow.editing["blur"], 12);
        // The ACK of the current request does update the edit.
        assert!(flow.applied(vhs, patch(settings(), "filter", json!("vhs"))));
        assert_eq!(flow.editing["filter"], "vhs");
        assert_eq!(flow.applied["filter"], "vhs");
    }

    #[test]
    fn un_echec_restaure_la_derniere_configuration_appliquee() {
        let mut flow = EffectsFlow::new(settings());
        let version = flow.request(patch(settings(), "background", json!("image")));
        let error = flow.failed(version, "image illisible".into());
        assert_eq!(error.as_deref(), Some("image illisible"));
        assert_eq!(flow.editing["background"], "none");
        // A stale failure touches neither the edit nor the error.
        let stale = flow.request(patch(settings(), "blur", json!(16)));
        assert!(flow.failed(version, "tardif".into()).is_none());
        assert_eq!(flow.editing["blur"], 16);
        assert!(flow.applied(stale, patch(settings(), "blur", json!(16))));
    }

    #[test]
    fn le_flou_suit_le_pas_de_deux_et_les_bornes_incluses() {
        assert_eq!(blur_step(4, -1), 4);
        assert_eq!(blur_step(4, 1), 6);
        assert_eq!(blur_step(22, 1), 24);
        assert_eq!(blur_step(24, 1), 24);
        assert_eq!(blur_step(12, 0), 12);
    }

    #[test]
    fn la_reinitialisation_conserve_le_fond_personnel_nomme() {
        let mut edited = patch(settings(), "background", json!("image"));
        edited = patch(edited, "backgroundPath", json!("/profil/fond.png"));
        edited = patch(edited, "backgroundName", json!("mon-fond.png"));
        edited = patch(edited, "filter", json!("vhs"));
        edited = patch(edited, "outline", json!(true));
        let reset = reset_keeping_background(edited);
        assert_eq!(reset["background"], "none");
        assert_eq!(reset["backgroundPath"], "/profil/fond.png");
        assert_eq!(reset["backgroundName"], "mon-fond.png");
        assert_eq!(reset["filter"], "none");
        assert_eq!(reset["outline"], false);
    }

    #[test]
    fn l_accent_vient_du_theme_et_un_jeton_invalide_est_ignore() {
        let mut tokens = std::collections::BTreeMap::new();
        tokens.insert("primary".to_owned(), "#ff8800".to_owned());
        let accent = with_accent(settings(), &tokens);
        assert_eq!(accent["accent"], "#ff8800");
        tokens.insert("primary".to_owned(), "var(--primary)".to_owned());
        let unchanged = with_accent(settings(), &tokens);
        assert_eq!(unchanged["accent"], "#78c8b0");
    }

    #[test]
    fn une_erreur_de_publication_reste_retentable() {
        // `CameraMachine::publish_failed` leaves Ready + error: the button must
        // stay active to try the same capture again.
        assert!(can_activate(CameraPhase::Ready, false, None));
        assert!(!can_activate(CameraPhase::Preparing, false, None));
        assert!(!can_activate(CameraPhase::Ready, true, None));
        assert!(!can_activate(CameraPhase::Ready, false, Some("Caméra occupée")));
    }

    fn camera_settings(value: Value) -> sion_camera_effects::Settings {
        serde_json::from_value(normalized(value)).expect("réglage caméra complet")
    }

    fn applied(outcome: ApplyOutcome) -> EffectiveCamEffects {
        match outcome {
            ApplyOutcome::Applied(effective) => effective,
            other => panic!("demande acceptée attendue, obtenu {other:?}"),
        }
    }

    #[test]
    fn le_choix_flou_survit_a_une_capture_apres_des_preferences_aurore() {
        // Persisted preferences still on Aurora (separate backend, not
        // synchronised), Blur accepted by the engine, then a new capture.
        // Reading `preferences.camera_settings` again would install Aurora.
        let control = sion_camera_effects::Control::default();
        let authority = CameraEffectsAuthority::new(json!({"background": "aurora"}));
        let chosen = applied(authority.apply(
            &control,
            1,
            camera_settings(json!({"background": "blur", "blur": 18})),
        ));
        assert_eq!(
            chosen.settings.background,
            sion_camera_effects::BackgroundMode::Blur
        );
        let revision = control.revision();

        // New capture: the authority returns Blur, the engine already carries
        // it.
        let installed = authority.ensure(&control).expect("capture");
        assert_eq!(
            installed.settings.background,
            sion_camera_effects::BackgroundMode::Blur
        );
        assert_eq!(installed.settings.blur, 18);
        assert_eq!(installed.version, 1);
        assert_eq!(
            control.settings().background,
            sion_camera_effects::BackgroundMode::Blur
        );
        // Same revision read again: no needless reconfiguration.
        assert_eq!(control.revision(), revision);
        let again = authority.ensure(&control).expect("capture suivante");
        assert_eq!(control.revision(), revision);
        assert_eq!(again.version, 1);
    }

    #[test]
    fn une_capture_amorce_les_preferences_une_seule_fois_puis_suit_le_choix() {
        let control = sion_camera_effects::Control::default();
        let authority = CameraEffectsAuthority::new(json!({"background": "aurora"}));
        let first = authority.ensure(&control).expect("amorçage");
        assert_eq!(first.version, 0);
        assert_eq!(
            control.settings().background,
            sion_camera_effects::BackgroundMode::Aurora
        );
        // Blur accepted while the capture runs.
        applied(authority.apply(&control, 1, camera_settings(json!({"background": "blur"}))));
        // Next capture: Blur, never the Aurora of the preferences.
        let next = authority.ensure(&control).expect("capture suivante");
        assert_eq!(
            next.settings.background,
            sion_camera_effects::BackgroundMode::Blur
        );
    }

    #[test]
    fn une_demande_ancienne_ne_reconfigure_ni_n_ecrase_un_choix_plus_recent() {
        let control = sion_camera_effects::Control::default();
        let authority = CameraEffectsAuthority::new(json!({"background": "aurora"}));
        applied(authority.apply(&control, 2, camera_settings(json!({"background": "blur"}))));
        let revision = control.revision();
        // A concurrent capture started before the choice reads the authority
        // again.
        assert_eq!(
            authority.ensure(&control).unwrap().settings.background,
            sion_camera_effects::BackgroundMode::Blur
        );
        // Stale answer of the same choice, then an older request.
        assert!(matches!(
            authority.apply(&control, 2, camera_settings(json!({"background": "aurora"}))),
            ApplyOutcome::Stale
        ));
        assert!(matches!(
            authority.apply(&control, 1, camera_settings(json!({"background": "aurora"}))),
            ApplyOutcome::Stale
        ));
        assert_eq!(
            control.settings().background,
            sion_camera_effects::BackgroundMode::Blur
        );
        assert_eq!(control.revision(), revision);
    }

    #[test]
    fn un_travail_perime_n_est_jamais_enregistre_et_la_capture_repare() {
        let control = sion_camera_effects::Control::default();
        let authority = CameraEffectsAuthority::new(json!({"background": "aurora"}));
        applied(authority.apply(&control, 1, camera_settings(json!({"background": "blur"}))));
        // A more recent request has already taken its turn during the work.
        authority.declare_request(3);
        assert!(matches!(
            authority.apply(&control, 2, camera_settings(json!({"background": "sion"}))),
            ApplyOutcome::Superseded
        ));
        // Nothing was recorded: the version stays that of the Blur choice, and
        // the next capture installs the last real configuration again.
        assert_eq!(authority.ensure(&control).unwrap().version, 1);
        assert_eq!(
            control.settings().background,
            sion_camera_effects::BackgroundMode::Blur
        );
    }

    #[test]
    fn un_amorcage_invalide_garde_l_erreur_sans_repli_brut() {
        let control = sion_camera_effects::Control::default();
        let authority = CameraEffectsAuthority::new(json!({
            "background": "image",
            "backgroundPath": "/nonexistent/sion-fond-aurore.png",
        }));
        let error = authority.ensure(&control).expect_err("fond local absent");
        assert!(error.contains("Fond webcam"), "{error}");
        // No fallback: the engine received no default settings and no version
        // was recorded.
        assert_eq!(
            control.settings().background,
            sion_camera_effects::BackgroundMode::None
        );
        assert_eq!(control.revision(), 0);
        let chosen = applied(authority.apply(
            &control,
            1,
            camera_settings(json!({"background": "blur"})),
        ));
        assert_eq!(
            chosen.settings.background,
            sion_camera_effects::BackgroundMode::Blur
        );
    }

    #[test]
    fn un_echec_d_application_garde_la_derniere_vraie_configuration() {
        let control = sion_camera_effects::Control::default();
        let authority = CameraEffectsAuthority::new(json!({"background": "aurora"}));
        applied(authority.apply(&control, 1, camera_settings(json!({"background": "blur"}))));
        let revision = control.revision();
        match authority.apply(
            &control,
            2,
            camera_settings(json!({
                "background": "image",
                "backgroundPath": "/nonexistent/sion-fond.png",
            })),
        ) {
            ApplyOutcome::Failed(error) => assert!(error.contains("Fond webcam"), "{error}"),
            other => panic!("échec attendu, obtenu {other:?}"),
        }
        // The old configuration stays active, the version does not move.
        assert_eq!(
            control.settings().background,
            sion_camera_effects::BackgroundMode::Blur
        );
        assert_eq!(control.revision(), revision);
        assert_eq!(authority.ensure(&control).unwrap().version, 1);
    }

    #[test]
    fn le_flou_est_borne_par_le_moteur_et_l_autorite_enregistre_l_effectif() {
        let control = sion_camera_effects::Control::default();
        let authority = CameraEffectsAuthority::new(json!({}));
        let effective = applied(authority.apply(
            &control,
            1,
            camera_settings(json!({"background": "blur", "blur": 99})),
        ));
        assert_eq!(effective.settings.blur, 24);
        // The authority records the effective snapshot of the engine, not the
        // raw request (blur asked at 99, installed at 24).
        assert_eq!(
            serde_json::to_value(&effective.settings).expect("sérialisation"),
            serde_json::to_value(control.settings()).expect("sérialisation"),
        );
        assert_eq!(control.settings().blur, 24);
    }

    #[test]
    fn le_reglage_effectif_atteint_le_vrai_processeur_de_pixels() {
        // End-to-end proof without a model or a network: the Mono filter is
        // deterministic and triggers neither segmentation nor face analysis. A
        // red pixel must come out grey after `Processor::process`, which means
        // that the configuration of the authority is the one the processor
        // applies to the frame.
        let control = std::sync::Arc::new(sion_camera_effects::Control::default());
        let authority = CameraEffectsAuthority::new(json!({"background": "aurora"}));
        applied(authority.apply(
            control.as_ref(),
            1,
            camera_settings(json!({"filter": "mono"})),
        ));
        assert_eq!(
            control.as_ref().settings().filter,
            sion_camera_effects::Filter::Mono
        );
        let mut pixels = Vec::new();
        for _ in 0..64 {
            pixels.extend_from_slice(&[255, 0, 0, 255]);
        }
        let image = sion_camera_effects::RgbaImage::from_raw(8, 8, pixels).expect("frame RGBA");
        let mut processor = sion_camera_effects::Processor::new(control);
        assert!(processor.enabled());
        let output = processor.process(image);
        let pixel = output.get_pixel(0, 0);
        assert_eq!(pixel[0], pixel[1], "mono : rouge = vert");
        assert_eq!(pixel[1], pixel[2], "mono : vert = bleu");
        assert!(pixel[0] < 120, "le rouge doit être assombri : {pixel:?}");
    }
}
