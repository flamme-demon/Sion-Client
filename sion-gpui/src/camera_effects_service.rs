//! Application versionnée des effets caméra — une seule logique pour la
//! modale d'aperçu et la page Paramètres → Caméra.
//!
//! Tauri sérialise les demandes (`cameraEffectsService.ts` file d'attente) et
//! ne mémorise le réglage qu'une fois la commande native réussie ; un échec
//! réaffiche l'état sauvegardé. Le port GPUI reprend ces règles en Rust pur :
//! la version croissante rejette les réponses périmées, le succès seul met à
//! jour `applied`, et un échec rend la dernière configuration réellement
//! appliquée. La commande moteur persiste ce même couple.

use crate::sync_ext::LockExt;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Configuration effective des effets webcam : seule autorité après la
/// première application. Les préférences persistées ne servent qu'à
/// l'amorçage, au premier besoin ; une capture ne les relit jamais.
#[derive(Clone, Debug)]
pub struct EffectiveCamEffects {
    /// Version de la demande qui a produit ces réglages (0 = amorçage).
    pub version: u64,
    /// Réglages réellement installés par le moteur, bornes comprises.
    pub settings: sion_camera_effects::Settings,
    /// Révision du moteur au moment du commit : une différence signale une
    /// dérive (travail périmé ou reconfiguration externe) à réparer.
    pub revision: u64,
}

/// Résultat d'une demande d'application.
#[derive(Debug)]
pub enum ApplyOutcome {
    /// Le moteur porte cette configuration, enregistrée sous cette version.
    Applied(EffectiveCamEffects),
    /// Version déjà satisfaite : rien n'a été reconfiguré.
    Stale,
    /// Une demande plus récente a été déclarée pendant le travail : rien
    /// n'est enregistré, la demande gagnante configurera le moteur.
    Superseded,
    /// Le moteur a refusé (fond local absent, etc.) : l'ancienne
    /// configuration reste active et la version n'avance pas.
    Failed(String),
}

/// Autorité en mémoire, sérialisée par un verrou : amorçage et applications
/// ne peuvent pas s'entrelacer. Toutes les méthodes appellent le moteur et
/// doivent être exécutées sur un job bloquant, jamais sur le fil GPUI ni
/// dans un callback.
pub struct CameraEffectsAuthority {
    /// Réglages persistés du lancement, défauts joints comme l'UI.
    bootstrap: sion_camera_effects::Settings,
    state: Mutex<Option<EffectiveCamEffects>>,
    /// Dernière version déclarée par une demande, avant même son travail :
    /// un résultat plus ancien ne doit jamais être enregistré.
    requested: AtomicU64,
}

impl CameraEffectsAuthority {
    /// `stored` est lu **une seule fois** : `Preferences::camera_settings`
    /// au démarrage. Un objet partiel reçoit les défauts Tauri.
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

    /// Installe `settings` sous `version` et rend ce que le moteur a
    /// réellement retenu (flou borné, etc.). À appeler verrou tenu.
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

    /// Amène le moteur à la configuration effective, une seule fois.
    ///
    /// - premier besoin : applique l'amorçage persisté ;
    /// - moteur dérivé (révision changée par un travail périmé) : réinstalle
    ///   la configuration mémorisée, jamais une préférence relue ;
    /// - moteur déjà à cette révision : ne reconfigure pas, donc aucune
    ///   révision gratuite ni nouvelle revision au redémarrage.
    ///
    /// Un amorçage invalide (fond local absent) rend l'erreur : l'appelant
    /// garde l'échec et ne retombe pas sur des réglages par défaut.
    pub fn ensure(
        &self,
        control: &sion_camera_effects::Control,
    ) -> Result<EffectiveCamEffects, String> {
        let mut state = self.lock();
        if let Some(installed) = state.as_ref() {
            if control.revision() == installed.revision {
                return Ok(installed.clone());
            }
            // Dérive : le moteur a bougé sans que l'autorité l'enregistre.
            // On réinstalle la dernière vraie configuration, même version.
            let repaired = self.install(control, installed.version, &installed.settings)?;
            *state = Some(repaired.clone());
            return Ok(repaired);
        }
        let installed = self.install(control, 0, &self.bootstrap)?;
        *state = Some(installed.clone());
        Ok(installed)
    }

    /// Applique une demande versionnée. Le contrôle de version et le commit
    /// se font sous le même verrou que `ensure` ; un résultat dont la
    /// version n'est plus la dernière déclarée n'est jamais enregistré.
    pub fn apply(
        &self,
        control: &sion_camera_effects::Control,
        version: u64,
        settings: sion_camera_effects::Settings,
    ) -> ApplyOutcome {
        self.requested.fetch_max(version, Ordering::AcqRel);
        let mut state = self.lock();
        if let Some(installed) = state.as_ref() {
            if version <= installed.version {
                return ApplyOutcome::Stale;
            }
        }
        match control.configure(settings) {
            Ok(()) => {}
            Err(error) => return ApplyOutcome::Failed(error),
        }
        // Verrou encore tenu : une demande plus récente déjà déclarée rend
        // ce travail obsolète. On n'enregistre ni version ni réglages ; la
        // demande gagnante prend le verrou juste après.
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

    /// Déclare une demande plus récente sans l'exécuter : reproduit l'état
    /// réel où une commande plus récente a déjà pris date pendant qu'un
    /// ancien travail configure encore le moteur.
    #[cfg(test)]
    pub fn declare_request(&self, version: u64) {
        self.requested.fetch_max(version, Ordering::AcqRel);
    }
}

/// Nombre d'effets tels que Tauri les énumère (`CameraEffectsPanel.tsx`).
pub const BACKGROUNDS: [&str; 5] = ["none", "blur", "aurora", "sion", "image"];
pub const FILTERS: [&str; 5] = ["none", "mono", "cinema", "vhs", "pixel"];
pub const ACCESSORIES: [&str; 4] = ["none", "glasses", "moustache", "laugh"];

/// Réglages éditables et dernière configuration confirmée par le moteur.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectsFlow {
    /// Version de la dernière demande émise.
    pub version: u64,
    /// Version du dernier succès enregistré (0 = amorçage). Un succès
    /// intermédiaire, plus récent que celui-ci mais pas encore la dernière
    /// demande, prouve ce que le moteur porte réellement : il doit être
    /// persisté sans pour autant remplacer une édition en préparation.
    pub confirmed_version: u64,
    /// Réglages affichés (peuvent différer de `applied` pendant l'envoi).
    pub editing: Value,
    /// Dernière configuration dont le moteur a confirmé l'application.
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

    /// Ouvre une demande : version nouvelle, édition immédiate. Rend la
    /// version à joindre à la commande moteur.
    pub fn request(&mut self, settings: Value) -> u64 {
        self.version += 1;
        self.editing = settings;
        self.version
    }

    /// Succès d'une version plus récente que le dernier confirmé. Le retour
    /// dit si la configuration doit être persistée : un succès intermédiaire
    /// (une demande plus récente est déjà partie) représente bien l'état du
    /// moteur et doit l'être. Seul l'ACK de la dernière demande remplace
    /// toutefois `editing` ; une réponse déjà confirmée est ignorée.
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

    /// Échec : seulement s'il porte la dernière version demandée et qu'elle
    /// n'est pas déjà confirmée. L'édition revient à la dernière
    /// configuration réellement appliquée et l'erreur est rendue.
    pub fn failed(&mut self, version: u64, error: String) -> Option<String> {
        if version != self.version || version <= self.confirmed_version {
            return None;
        }
        self.editing = self.applied.clone();
        Some(error)
    }

    /// Retour arrière local (fermeture, import annulé) : rien n'est envoyé.
    pub fn rollback(&mut self) {
        self.editing = self.applied.clone();
    }
}

/// Complète un objet persisté partiel avec les défauts Tauri
/// (`savedCameraEffects` : `{...DEFAULT_CAMERA_EFFECTS, ...stored}`), pour
/// qu'un premier réglage n'efface pas le flou ou l'accent mémorisés.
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

/// Un réglage complet avec l'accent du thème, comme `CameraEffectsPanel.tsx`
/// qui réécrit `--color-primary` avant chaque application.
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

/// Réinitialisation : tous les effets par défaut, mais le fond personnel
/// importé (chemin et nom) est conservé — `CameraEffectsPanel.tsx:85`.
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

/// Change un réglage dans l'objet JSON persisté. `device` n'est pas un effet :
/// il est mémorisé par `Preferences::camera_device`, jamais ici.
pub fn patch(mut settings: Value, key: &str, value: Value) -> Value {
    if let Some(object) = settings.as_object_mut() {
        object.insert(key.to_owned(), value);
    }
    settings
}

/// Capture sans image utilisable : Tauri laisse « Activer » inerte. Une erreur
/// de **publication** (réseau) rend la même tentative prête et retentable :
/// elle garde son message mais ne bloque pas le bouton. Une erreur locale
/// (périphérique, import) bloque.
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
        // La réponse de la première demande arrive après la seconde : elle
        // décrit ce que le moteur porte réellement, donc elle se persiste.
        assert!(flow.applied(first, patch(settings(), "filter", json!("mono"))));
        assert_eq!(flow.applied["filter"], "mono");
        // La sélection en préparation reste intacte.
        assert_eq!(flow.editing["filter"], "vhs");
        // Un doublon de ce même ACK ne persiste plus rien.
        assert!(!flow.applied(first, patch(settings(), "filter", json!("cinema"))));
        assert_eq!(flow.applied["filter"], "mono");
        // Seul l'ACK de la dernière demande remplace l'édition.
        assert!(flow.applied(second, patch(settings(), "filter", json!("vhs"))));
        assert_eq!(flow.editing["filter"], "vhs");
    }

    #[test]
    fn un_ack_flou_arrive_apres_une_demande_image_echouee_reste_effectif() {
        // Séquence rapportée : Aurore amorcée, Flou accepté par le moteur,
        // puis l'UI demande Image avant d'avoir traité l'ACK Flou.
        let mut flow = EffectsFlow::new(patch(settings(), "background", json!("aurora")));
        let blur = flow.request(patch(settings(), "background", json!("blur")));
        let image = flow.request(patch(settings(), "background", json!("image")));
        // Succès intermédiaire : le moteur porte Flou, il faut le persister,
        // sans remplacer la préparation Image.
        assert!(flow.applied(blur, patch(settings(), "background", json!("blur"))));
        assert_eq!(flow.applied["background"], "blur");
        assert_eq!(flow.editing["background"], "image");
        // Image échoue (fond personnel invalide) : retour au dernier réglage
        // réellement installé, Flou, jamais l'Aurore d'avant.
        let error = flow.failed(image, "fond personnel introuvable".into());
        assert_eq!(error.as_deref(), Some("fond personnel introuvable"));
        assert_eq!(flow.editing["background"], "blur");
        assert_eq!(flow.applied["background"], "blur");
        // Un ACK plus ancien, déjà confirmé, ne change plus rien.
        assert!(!flow.applied(blur, patch(settings(), "background", json!("aurora"))));
        assert_eq!(flow.applied["background"], "blur");
        assert_eq!(flow.editing["background"], "blur");
    }

    #[test]
    fn un_succes_tardif_isole_n_ecrase_pas_une_selection_en_preparation() {
        let mut flow = EffectsFlow::new(settings());
        let blur = flow.request(patch(settings(), "blur", json!(16)));
        let vhs = flow.request(patch(settings(), "filter", json!("vhs")));
        // Le succès Flou arrive alors que VHS est déjà préparé : il confirme
        // le moteur sans toucher la sélection affichée.
        assert!(flow.applied(blur, patch(settings(), "blur", json!(16))));
        assert_eq!(flow.applied["blur"], 16);
        assert_eq!(flow.editing["filter"], "vhs");
        assert_eq!(flow.editing["blur"], 12);
        // L'ACK de la demande courante, lui, met bien l'édition à jour.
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
        // Un échec périmé ne touche ni l'édition ni l'erreur.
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
        // `CameraMachine::publish_failed` laisse Ready + error : le bouton doit
        // rester actif pour réessayer la même capture.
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
        // Le défaut rapporté : préférences persistées encore sur Aurore
        // (Backend séparé non synchronisé), choix Flou accepté par le
        // moteur, puis nouvelle capture. L'ancienne relecture de
        // `preferences.camera_settings` réinstallait Aurore.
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

        // Nouvelle capture : l'autorité rend Flou, le moteur le porte déjà.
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
        // Relecture de la même révision : aucune reconfiguration gratuite.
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
        // Choix Flou accepté pendant que la capture tourne.
        applied(authority.apply(&control, 1, camera_settings(json!({"background": "blur"}))));
        // Capture suivante : Flou, jamais l'Aurore des préférences.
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
        // Une capture concurrente partie avant le choix relit l'autorité.
        assert_eq!(
            authority.ensure(&control).unwrap().settings.background,
            sion_camera_effects::BackgroundMode::Blur
        );
        // Réponse périmée du même choix, puis demande plus ancienne.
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
        // Une demande plus récente a déjà pris date pendant le travail.
        authority.declare_request(3);
        assert!(matches!(
            authority.apply(&control, 2, camera_settings(json!({"background": "sion"}))),
            ApplyOutcome::Superseded
        ));
        // Rien n'a été enregistré : la version reste celle du choix Flou, et
        // la capture suivante réinstalle la dernière vraie configuration.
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
        // Aucun repli : le moteur n'a pas reçu de réglages par défaut et
        // aucune version n'a été enregistrée.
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
        // L'ancienne configuration reste active, la version n'avance pas.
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
        // L'autorité enregistre l'instantané effectif du moteur, pas la
        // demande brute (flou demandé à 99, installé à 24).
        assert_eq!(
            serde_json::to_value(&effective.settings).expect("sérialisation"),
            serde_json::to_value(control.settings()).expect("sérialisation"),
        );
        assert_eq!(control.settings().blur, 24);
    }

    #[test]
    fn le_reglage_effectif_atteint_le_vrai_processeur_de_pixels() {
        // Preuve de bout en bout sans modèle ni réseau : le filtre Mono est
        // déterministe et ne déclenche ni segmentation ni analyse de visage.
        // Un pixel rouge doit ressortir gris après `Processor::process`,
        // c'est-à-dire que la configuration de l'autorité est bien celle
        // que le processeur applique à l'image.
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
