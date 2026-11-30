//! Reprise du profil du client Tauri (`com.sion.client`) dans GPUI.
//!
//! Décision produit : on reprend tout ce qui peut l'être, mais la session
//! Matrix est **déplacée**, jamais copiée — deux clients sur le même appareil
//! avec deux bases de chiffrement divergentes cassent l'E2EE.
//!
//! Ce module ne touche jamais le profil réel pendant les tests : tous les
//! chemins passent par [`TauriProfile`], et les appelants de test fournissent
//! des dossiers temporaires et un coffre en mémoire.
//!
//! Secrets : seuls `sion_auth_credentials*` et le fichier `session.json` situé
//! à la racine du profil Tauri en contiennent. Ils ne sont jamais lus, jamais
//! journalisés, jamais recopiés. La session du moteur Rust est reprise par son
//! propre fichier (sans jetons) et le secret du trousseau est déplacé
//! directement d'une entrée `keyring` vers l'autre, sans passer par un journal.

pub mod files;
pub mod local_storage;
pub mod process;
pub mod session;
pub mod settings;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::config::Preferences;

/// Nom du marqueur qui empêche de rejouer automatiquement la reprise.
pub const MARQUEUR: &str = "tauri-import.json";
/// Entrée du trousseau du moteur Rust de Tauri (`src-tauri/src/matrix_pont.rs`).
const SERVICE_TAURI: &str = "com.sion.client";
const COMPTE_TAURI: &str = "session-matrix-rust";

/// Emplacements du profil Tauri à reprendre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TauriProfile {
    /// `$XDG_DATA_HOME/com.sion.client` (Linux) ou `%APPDATA%\com.sion.client`.
    pub data_dir: PathBuf,
    /// Dossier qui contient le localStorage de la WebView :
    /// `<data>/localstorage` (WebKitGTK) ou
    /// `%LOCALAPPDATA%\com.sion.client\EBWebView\Default\Local Storage\leveldb`.
    pub webview_dir: PathBuf,
}

impl TauriProfile {
    /// Profil fictif des tests ; l'application passe par `locate`.
    #[cfg(test)]
    pub fn new(data_dir: PathBuf, webview_dir: PathBuf) -> Self {
        Self {
            data_dir,
            webview_dir,
        }
    }

    /// Profil réel de l'utilisateur, ou `None` s'il n'existe pas.
    ///
    /// `SION_TAURI_DATA_DIR` et `SION_TAURI_WEBVIEW_DIR` remplacent les deux
    /// chemins (tests et copies uniquement).
    pub fn locate() -> Option<Self> {
        let data_dir = match std::env::var_os("SION_TAURI_DATA_DIR") {
            Some(path) => PathBuf::from(path),
            None => directories::BaseDirs::new()?
                .data_dir()
                .join("com.sion.client"),
        };
        if !data_dir.is_dir() {
            return None;
        }
        let webview_dir = match std::env::var_os("SION_TAURI_WEBVIEW_DIR") {
            Some(path) => PathBuf::from(path),
            None => webview_par_defaut(&data_dir),
        };
        if !webview_dir.is_dir() {
            return None;
        }
        Some(Self {
            data_dir,
            webview_dir,
        })
    }

    /// Dossier de la session du moteur Rust (jamais le `session.json` racine
    /// du moteur JS, qui contient les jetons).
    pub fn matrix_dir(&self) -> PathBuf {
        self.data_dir.join("matrix-rust")
    }

    pub fn has_rust_session(&self) -> bool {
        session::session_present(&self.matrix_dir())
    }
}

fn webview_par_defaut(data_dir: &Path) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let _ = data_dir;
        directories::BaseDirs::new()
            .map(|base| {
                base.data_local_dir()
                    .join("com.sion.client")
                    .join("EBWebView")
                    .join("Default")
                    .join("Local Storage")
                    .join("leveldb")
            })
            .unwrap_or_else(|| data_dir.join("localstorage"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        data_dir.join("localstorage")
    }
}

/// Une entrée écartée, avec sa raison (jamais de valeur secrète).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Ignored {
    pub key: String,
    pub reason: String,
}

/// Compte rendu de reprise, écrit dans `tauri-import.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ImportReport {
    pub version: u32,
    pub date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Clé Tauri → champ GPUI correspondant.
    pub imported: BTreeMap<String, String>,
    pub ignored: Vec<Ignored>,
    pub notes: Vec<String>,
    pub session_moved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_renamed_to: Option<String>,
    /// Nombre de fichiers copiés par catégorie.
    pub files: BTreeMap<String, usize>,
    /// Bandeau récapitulatif à afficher une fois.
    pub banner: bool,
}

impl ImportReport {
    pub fn new(source: &Path) -> Self {
        Self {
            version: 1,
            date: chrono::Local::now().to_rfc3339(),
            source: Some(source.display().to_string()),
            banner: true,
            ..Default::default()
        }
    }

    pub fn ignore(&mut self, key: impl Into<String>, reason: impl Into<String>) {
        self.ignored.push(Ignored {
            key: key.into(),
            reason: reason.into(),
        });
    }

    /// Message court du bandeau, dans la langue courante.
    pub fn banner_message(&self) -> String {
        let reglages = self.imported.len();
        let fichiers: usize = self.files.values().sum();
        let mut parties = vec![crate::i18n::args(
            "gpui.tauriImport.settingsCount",
            &[("count", reglages.to_string())],
        )];
        if self.session_moved {
            parties.push(crate::i18n::t("gpui.tauriImport.sessionMoved").to_owned());
        }
        if fichiers > 0 {
            parties.push(crate::i18n::args(
                "gpui.tauriImport.filesCount",
                &[("count", fichiers.to_string())],
            ));
        }
        crate::i18n::args(
            "gpui.tauriImport.banner",
            &[("summary", parties.join(" · "))],
        )
    }
}

/// Résultat d'une reprise, prêt à être appliqué à l'interface.
pub struct ImportOutcome {
    pub preferences: Preferences,
    pub report: ImportReport,
}

/// Lit le secret de session du moteur Rust de Tauri.
///
/// Le secret n'est ni affiché ni journalisé. `Ok(None)` signifie « entrée
/// absente » ; `Err` signifie « trousseau indisponible » (verrouillé, service
/// arrêté), ce qui ne doit pas faire croire à une absence.
pub fn tauri_secret() -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(SERVICE_TAURI, COMPTE_TAURI)
        .map_err(|error| error.to_string())?;
    match entry.get_password() {
        Ok(secret) => Ok(Some(secret)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// Un profil GPUI vierge n'a ni préférences ni session.
pub fn profil_gpui_vierge(directory: &Path) -> bool {
    !directory.join("preferences.json").is_file()
        && !directory.join("matrix").join("session.json").is_file()
}

/// Reprise automatique au premier lancement.
///
/// Ne fait rien si le profil n'est pas vierge, si un marqueur existe déjà ou
/// si Sion (Tauri) tourne : le prochain lancement réessaiera.
pub fn premier_lancement(directory: &Path) -> Result<Option<ImportOutcome>> {
    if !profil_gpui_vierge(directory) || directory.join(MARQUEUR).is_file() {
        return Ok(None);
    }
    let Some(profile) = TauriProfile::locate() else {
        return Ok(None);
    };
    if process::tauri_est_ouvert() {
        log::warn!(
            "[Sion][reprise] Sion (Tauri) est ouvert : reprise reportée au prochain lancement"
        );
        return Ok(None);
    }
    let mut preferences = Preferences::default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("runtime de reprise Tauri")?;
    let report = runtime.block_on(import(&profile, directory, &mut preferences))?;
    preferences.normalize();
    preferences.save(directory)?;
    ecrire_marqueur(directory, &report)?;
    Ok(Some(ImportOutcome {
        preferences,
        report,
    }))
}

/// Reprise manuelle depuis Réglages › Avancé : réglages et fichiers, plus la
/// session seulement si GPUI n'en a pas encore.
pub async fn reprise_manuelle(
    directory: &Path,
    mut preferences: Preferences,
) -> Result<ImportOutcome> {
    let profile = TauriProfile::locate().context(crate::i18n::t(
        "gpui.tauriImport.profileNotFound",
    ))?;
    anyhow::ensure!(
        !process::tauri_est_ouvert(),
        crate::i18n::t("gpui.tauriImport.closeTauri")
    );
    let report = import(&profile, directory, &mut preferences).await?;
    preferences.normalize();
    preferences.save(directory)?;
    let mut report = report;
    // La reprise manuelle affiche son compte rendu dans les réglages : pas de
    // bandeau supplémentaire au prochain lancement.
    report.banner = false;
    ecrire_marqueur(directory, &report)?;
    Ok(ImportOutcome {
        preferences,
        report,
    })
}

/// Séquence commune : localStorage → réglages → fichiers → session.
async fn import(
    profile: &TauriProfile,
    directory: &Path,
    preferences: &mut Preferences,
) -> Result<ImportReport> {
    let mut report = ImportReport::new(&profile.data_dir);
    let storage = match local_storage::read_local_storage(profile) {
        Ok(storage) => storage,
        Err(error) => {
            report.notes.push(crate::i18n::args(
                "gpui.tauriImport.storageUnreadable",
                &[("error", format!("{error:#}"))],
            ));
            BTreeMap::new()
        }
    };
    settings::map_tauri(&storage, preferences, &mut report);

    // Fichiers : fonds de panneaux, fonds caméra, position PiP. Les chemins
    // repris sont réécrits vers les copies GPUI.
    files::copy_assets(profile, directory, preferences, &mut report)?;

    // Session : seulement si GPUI n'en a pas et si Tauri en a une.
    let gpui_session = directory.join("matrix").join("session.json");
    if !gpui_session.is_file()
        && profile.has_rust_session()
    {
        match session::read_tauri_secret(profile) {
            Ok(Some(secret)) => {
                let vault = crate::config::SystemVault::new(directory);
                let renamed = session::move_session(session::MoveRequest {
                    tauri: profile,
                    gpui_dir: directory,
                    secret: &secret,
                    vault: vault.as_ref(),
                    tauri_closed: !process::tauri_est_ouvert(),
                })
                .await?;
                report.session_moved = true;
                report.session_renamed_to =
                    Some(renamed.display().to_string());
            }
            Ok(None) => report
                .notes
                .push(crate::i18n::t("gpui.tauriImport.sessionSecretMissing").into()),
            Err(error) => report.notes.push(crate::i18n::args(
                "gpui.tauriImport.keyringUnavailable",
                &[("error", format!("{error:#}"))],
            )),
        }
    } else if gpui_session.is_file() {
        report
            .notes
            .push(crate::i18n::t("gpui.tauriImport.sessionKept").into());
    }

    Ok(report)
}

pub fn ecrire_marqueur(directory: &Path, report: &ImportReport) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(report)?;
    crate::config::private_write(&directory.join(MARQUEUR), &bytes)
}

fn lire_marqueur(directory: &Path) -> Option<ImportReport> {
    let bytes = std::fs::read(directory.join(MARQUEUR)).ok()?;
    serde_json::from_slice(&bytes).ok()
}
pub fn take_pending_banner(directory: &Path) -> Option<String> {
    let mut report = lire_marqueur(directory)?;
    if !report.banner {
        return None;
    }
    let message = report.banner_message();
    report.banner = false;
    let _ = ecrire_marqueur(directory, &report);
    Some(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_virgin_profile_is_settings_and_session_free() {
        let directory = tempfile::tempdir().unwrap();
        assert!(profil_gpui_vierge(directory.path()));
        std::fs::write(directory.path().join("preferences.json"), b"{}").unwrap();
        assert!(!profil_gpui_vierge(directory.path()));
    }

    #[test]
    fn the_banner_is_shown_once_and_the_marker_prevents_a_second_import() {
        let directory = tempfile::tempdir().unwrap();
        let mut report = ImportReport::new(directory.path());
        report.imported.insert("x".into(), "y".into());
        ecrire_marqueur(directory.path(), &report).unwrap();
        let message = take_pending_banner(directory.path()).expect("bandeau");
        assert!(message.contains('1'), "{message}");
        assert!(take_pending_banner(directory.path()).is_none());
        let marker = lire_marqueur(directory.path()).unwrap();
        assert!(!marker.banner);
        assert!(directory.path().join(MARQUEUR).is_file());
    }

    /// Sur la machine Windows de test : vérifie seulement la présence et la
    /// longueur du secret Tauri réel. Jamais sa valeur. Un trousseau
    /// inaccessible (Windows par SSH : ERROR_NO_SUCH_LOGON_SESSION) est
    /// signalé, pas considéré comme un échec : la reprise lit d'abord le
    /// fichier de session et n'a pas besoin du trousseau.
    #[test]
    fn keyring_probe_reads_presence_and_length_only() {
        if std::env::var_os("SION_TEST_REAL_KEYRING").is_none() {
            return;
        }
        match tauri_secret() {
            Ok(Some(secret)) => {
                println!(
                    "tauri_import keyring: présence=oui longueur={}",
                    secret.chars().count()
                );
                assert!(!secret.is_empty());
            }
            Ok(None) => {
                println!("tauri_import keyring: présence=non");
            }
            Err(error) => {
                println!("tauri_import keyring: trousseau inaccessible : {error}");
            }
        }
    }

    /// Chaîne C1+C2 sur une COPIE du profil réel : seuls les noms de clés et
    /// les compteurs sont affichés, jamais une valeur.
    #[test]
    fn real_profile_copy_maps_settings() {
        let (Ok(data), Ok(webview)) = (
            std::env::var("SION_TEST_TAURI_DATA"),
            std::env::var("SION_TEST_TAURI_WEBVIEW"),
        ) else {
            return;
        };
        let profile = TauriProfile::new(data.into(), webview.into());
        let storage = local_storage::read_local_storage(&profile).unwrap();
        let mut preferences = Preferences::default();
        let mut report = ImportReport::new(&profile.data_dir);
        settings::map_tauri(&storage, &mut preferences, &mut report);
        let mut imported: Vec<&str> = report.imported.keys().map(String::as_str).collect();
        imported.sort_unstable();
        println!(
            "tauri_import mapping: {} importé(s), {} ignoré(s) : {}",
            imported.len(),
            report.ignored.len(),
            imported.join(",")
        );
        assert!(report.imported.len() >= 15, "{imported:?}");
        assert!(preferences.server.starts_with("http"));
        assert!(!preferences.mute_shortcut.is_empty());
    }

    /// C3 : la session Tauri réelle porte son secret dans `session.json` tant
    /// que `keyring-core` n'a pas de backend. On ne lit que sa présence et sa
    /// longueur, jamais sa valeur.
    #[test]
    fn real_profile_copy_has_a_session_secret() {
        let (Ok(data), Ok(webview)) = (
            std::env::var("SION_TEST_TAURI_DATA"),
            std::env::var("SION_TEST_TAURI_WEBVIEW"),
        ) else {
            return;
        };
        let profile = TauriProfile::new(data.into(), webview.into());
        if !profile.has_rust_session() {
            println!("tauri_import session: absente de la copie");
            return;
        }
        match session::read_tauri_secret(&profile) {
            Ok(Some(secret)) => {
                println!(
                    "tauri_import session: secret présent, longueur={}",
                    secret.chars().count()
                );
            }
            Ok(None) => println!("tauri_import session: secret absent"),
            Err(error) => println!("tauri_import session: illisible ({error:#})"),
        }
    }

    /// C4 sur une COPIE du profil réel : fonds, fonds caméra et PiP.
    #[test]
    fn real_profile_copy_copies_assets() {
        let (Ok(data), Ok(webview)) = (
            std::env::var("SION_TEST_TAURI_DATA"),
            std::env::var("SION_TEST_TAURI_WEBVIEW"),
        ) else {
            return;
        };
        let profile = TauriProfile::new(data.into(), webview.into());
        let storage = local_storage::read_local_storage(&profile).unwrap();
        let mut preferences = Preferences::default();
        let mut report = ImportReport::new(&profile.data_dir);
        settings::map_tauri(&storage, &mut preferences, &mut report);
        let destination = tempfile::tempdir().unwrap();
        files::copy_assets(&profile, destination.path(), &mut preferences, &mut report).unwrap();
        let files: usize = report.files.values().sum();
        println!(
            "tauri_import fichiers: {} copié(s) {:?}, PiP={:?}",
            files, report.files, preferences.layout.pip_origin
        );
        assert!(
            preferences
                .layout
                .backgrounds
                .values()
                .all(|background| Path::new(&background.path).is_file())
        );
    }
}
