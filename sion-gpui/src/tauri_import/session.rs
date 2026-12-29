//! Moves the Matrix session of the Rust engine of Tauri to GPUI.
//!
//! Two clients on the same device with two diverging encryption databases break
//! the E2EE: the session is **moved**, not copied. The operation is reversible:
//! the Tauri folder is only renamed `matrix-rust.repris-par-gpui-<timestamp>`,
//! and the keyring secret stays in place (Tauri will ask for a sign-in, but
//! restoring the folder by hand finds its secret again).
//!
//! No network connection: the check opens the encryption store with its
//! passphrase, as `matrix-sdk` would at startup, then stops.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use matrix_sdk_crypto::store::CryptoStore as _;
use matrix_sdk_sqlite::SqliteCryptoStore;
use sion_matrix::Coffre;

use super::TauriProfile;

const FICHIER_SESSION: &str = "session.json";
const DOSSIER_MAGASIN: &str = "magasin";
const BASE_CHIFFREMENT: &str = "matrix-sdk-crypto.sqlite3";
/// Work folder of the import. GPUI only reads `<gpui>/matrix`: a leftover of
/// this folder is therefore harmless and will be deleted at the next attempt.
const DOSSIER_TRAVAIL: &str = "matrix.reprise-en-cours";
/// On Windows, SQLite may keep the database open for a few moments after a
/// failed opening: the deletion is tried again without ever hiding the original
/// error of the import.
const TENTATIVES_SUPPRESSION: u32 = 20;
const PAUSE_SUPPRESSION: Duration = Duration::from_millis(100);

pub struct MoveRequest<'a> {
    pub tauri: &'a TauriProfile,
    pub gpui_dir: &'a Path,
    pub secret: &'a str,
    pub vault: &'a dyn Coffre,
    pub tauri_closed: bool,
}

/// Public metadata of the Tauri session (never the tokens).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TauriSession {
    pub serveur: String,
    pub utilisateur: String,
    pub appareil: String,
}

#[derive(serde::Deserialize)]
struct FichierSession {
    serveur: String,
    utilisateur: String,
    appareil: String,
}

#[derive(serde::Deserialize)]
struct FichierSecrets {
    #[serde(default)]
    secrets: Option<SecretsSession>,
}

#[derive(serde::Deserialize, serde::Serialize)]
struct SecretsSession {
    jeton_acces: String,
    phrase_magasin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    jeton_rafraichissement: Option<String>,
}

pub fn session_present(matrix_dir: &Path) -> bool {
    matrix_dir.join(FICHIER_SESSION).is_file()
}

/// Only reads the public metadata of `matrix-rust/session.json`. The `secrets`
/// field, if it exists, is never materialised nor shown.
pub fn read_session_metadata(matrix_dir: &Path) -> Result<TauriSession> {
    let bytes = std::fs::read(matrix_dir.join(FICHIER_SESSION))
        .with_context(|| format!("session Tauri introuvable dans {}", matrix_dir.display()))?;
    let fichier: FichierSession =
        serde_json::from_slice(&bytes).context("session Tauri illisible")?;
    anyhow::ensure!(
        !fichier.serveur.trim().is_empty()
            && !fichier.utilisateur.trim().is_empty()
            && !fichier.appareil.trim().is_empty(),
        "session Tauri incomplète"
    );
    Ok(TauriSession {
        serveur: fichier.serveur,
        utilisateur: fichier.utilisateur,
        appareil: fichier.appareil,
    })
}

fn parse_secret(secret: &str) -> Result<SecretsSession> {
    let secrets: SecretsSession =
        serde_json::from_str(secret).context("secret de session Tauri illisible")?;
    anyhow::ensure!(
        !secrets.jeton_acces.trim().is_empty() && !secrets.phrase_magasin.trim().is_empty(),
        "secret de session Tauri incomplet"
    );
    Ok(secrets)
}

/// Secret of the Tauri session, without ever showing it.
///
/// The current Tauri engine registers no `keyring-core` backend: its
/// `Session::enregistrer` then leaves the secrets in `matrix-rust/session.json`
/// (0600). This file is therefore the normal source; the keyring entry
/// `com.sion.client` / `session-matrix-rust` stays a fallback for an earlier
/// version that really wrote to the vault.
pub fn read_tauri_secret(profile: &TauriProfile) -> Result<Option<String>> {
    if let Some(secrets) = secret_depuis_fichier(&profile.matrix_dir())? {
        return Ok(Some(
            serde_json::to_string(&secrets).context("sérialisation du secret de session")?,
        ));
    }
    match super::tauri_secret() {
        Ok(secret) => Ok(secret),
        Err(error) => Err(anyhow::anyhow!("trousseau indisponible : {error}")),
    }
}

fn secret_depuis_fichier(matrix_dir: &Path) -> Result<Option<SecretsSession>> {
    let path = matrix_dir.join(FICHIER_SESSION);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let fichier: FichierSecrets = serde_json::from_slice(&bytes)
        .with_context(|| format!("session Tauri illisible : {}", path.display()))?;
    let Some(secrets) = fichier.secrets else {
        return Ok(None);
    };
    anyhow::ensure!(
        !secrets.jeton_acces.trim().is_empty() && !secrets.phrase_magasin.trim().is_empty(),
        "secret de session Tauri incomplet"
    );
    Ok(Some(secrets))
}

/// Removes the `secrets` field from the GPUI copy: the secret now lives in the
/// GPUI keyring, never in a readable file.
fn retirer_secrets_fichier(session_file: &Path) -> Result<()> {
    ecrire_fichier_session(session_file, |object| {
        object.remove("secrets");
    })
}

/// GPUI vault refused: the secrets stay in the copy, as `Session::enregistrer` of
/// sion-matrix (`src-tauri/sion-matrix/src/session.rs`) does when the vault does
/// not answer. The file is rewritten as private, whatever the original mode of
/// the copy.
fn conserver_secrets_fichier(session_file: &Path, secret: &str) -> Result<()> {
    let secrets = parse_secret(secret)?;
    let valeur = serde_json::to_value(&secrets).context("sérialisation du secret de session")?;
    ecrire_fichier_session(session_file, move |object| {
        object.insert("secrets".to_owned(), valeur);
    })
}

fn ecrire_fichier_session(
    session_file: &Path,
    modifier: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
) -> Result<()> {
    let bytes = std::fs::read(session_file)
        .with_context(|| format!("lecture de {}", session_file.display()))?;
    let mut value: serde_json::Value =
        serde_json::from_slice(&bytes).context("session GPUI illisible")?;
    let Some(object) = value.as_object_mut() else {
        anyhow::bail!("session GPUI non objet");
    };
    modifier(object);
    let bytes = serde_json::to_vec_pretty(&value)?;
    crate::config::private_write(session_file, &bytes)
}

/// Checks that an imported `matrix-rust` folder loads offline: the
/// session/store files exist, the secret is complete and the passphrase really
/// opens the encryption store.
pub async fn verify_offline(matrix_dir: &Path, secret: &str) -> Result<()> {
    let metadata = read_session_metadata(matrix_dir)?;
    anyhow::ensure!(
        !metadata.utilisateur.trim().is_empty(),
        "session Tauri sans utilisateur"
    );
    let secrets = parse_secret(secret)?;
    anyhow::ensure!(
        matrix_dir.join(DOSSIER_MAGASIN).join(BASE_CHIFFREMENT).is_file(),
        "magasin de chiffrement Tauri absent"
    );
    let store = SqliteCryptoStore::open(
        matrix_dir.join(DOSSIER_MAGASIN),
        Some(&secrets.phrase_magasin),
    )
    .await
    .context("ouverture hors ligne du magasin de chiffrement Tauri")?;
    // The store is open and its private content can be decrypted: the session
    // is usable. The SQLite connections are closed explicitly before the caller
    // moves or deletes the folder: on Windows, files still open would make the
    // rename/deletion fail.
    store
        .close()
        .await
        .context("fermeture du magasin de chiffrement Tauri")?;
    // No network call was made.
    Ok(())
}

/// Copies the session folder to a work folder, checks it offline, stores the
/// secret in the GPUI vault (or leaves it in the private file when the vault
/// refuses), then, only when everything is validated:
///
/// 1. renames the work folder to `<gpui>/matrix`, the only path GPUI reads as a
///    session;
/// 2. renames the Tauri folder to `matrix-rust.repris-par-gpui-<timestamp>`.
///
/// On a failure at any step, the work folder is deleted (with retries),
/// `matrix` is never left partial and the Tauri folder stays intact. When
/// renaming the Tauri folder fails after `matrix` was put in place, the latter
/// is removed and the GPUI entry of the vault erased.
pub async fn move_session(request: MoveRequest<'_>) -> Result<PathBuf> {
    anyhow::ensure!(
        request.tauri_closed,
        "Sion (Tauri) est ouvert : ferme-le avant la reprise"
    );
    let source = request.tauri.matrix_dir();
    anyhow::ensure!(
        source.join(FICHIER_SESSION).is_file()
            && source.join(DOSSIER_MAGASIN).join(BASE_CHIFFREMENT).is_file(),
        "aucune session Tauri complète à reprendre"
    );
    let destination = request.gpui_dir.join("matrix");
    anyhow::ensure!(
        !destination.exists(),
        "une session GPUI existe déjà : la session Tauri n'est pas déplacée"
    );
    let travail = request.gpui_dir.join(DOSSIER_TRAVAIL);

    // Leftover of an interrupted import (file locked for a moment on Windows,
    // sudden stop): deleted before copying, so as never to mix two sessions nor
    // take this folder for a GPUI session.
    supprimer_dossier(&travail)
        .await
        .with_context(|| format!("suppression du dossier de reprise résiduel {}", travail.display()))?;

    if let Err(error) = copier_arbre(&source, &travail) {
        nettoyer_dossier(&travail).await;
        return Err(error);
    }

    if let Err(error) = verify_offline(&travail, request.secret).await {
        nettoyer_dossier(&travail).await;
        return Err(error);
    }

    // The GPUI vault is optional, as at the sign-in of the engine: when it
    // refuses, the secrets stay in the private session file and
    // `Session::charger` reads them from there. No secret is logged.
    let au_coffre = request.vault.ecrire(request.secret);
    if au_coffre {
        match request.vault.lire_verifie() {
            Ok(Some(value)) if value == request.secret => {}
            _ => {
                request.vault.effacer();
                nettoyer_dossier(&travail).await;
                return Err(anyhow::anyhow!(
                    "le trousseau GPUI n'a pas confirmé la relecture du secret"
                ));
            }
        }
        // The GPUI copy must no longer contain the secret in clear: the engine
        // will read it from the keyring. The renamed Tauri folder keeps its own
        // to stay reversible.
        if let Err(error) = retirer_secrets_fichier(&travail.join(FICHIER_SESSION)) {
            request.vault.effacer();
            nettoyer_dossier(&travail).await;
            return Err(error);
        }
    } else {
        log::warn!(
            "[Sion][reprise] coffre GPUI indisponible : les secrets de session restent dans le fichier privé (comme à la connexion du moteur)"
        );
        if let Err(error) =
            conserver_secrets_fichier(&travail.join(FICHIER_SESSION), request.secret)
        {
            request.vault.effacer();
            nettoyer_dossier(&travail).await;
            return Err(error);
        }
    }

    // All the checks passed: the work folder becomes `matrix`, the location
    // GPUI recognises as a session. Until here, a failure leaves no false
    // `matrix` behind.
    if let Err(error) = std::fs::rename(&travail, &destination) {
        request.vault.effacer();
        nettoyer_dossier(&travail).await;
        return Err(error).context("mise en place de la session GPUI");
    }

    let renomme = chemin_renomme(&source);
    if let Err(error) = std::fs::rename(&source, &renomme) {
        // Never leave `matrix` behind: GPUI would take it for a session. It
        // becomes the work folder again (atomic rename, same volume), then is
        // deleted; failing that, `matrix` is deleted.
        request.vault.effacer();
        if std::fs::rename(&destination, &travail).is_ok() {
            nettoyer_dossier(&travail).await;
        } else {
            nettoyer_dossier(&destination).await;
        }
        return Err(error).context("renommage du dossier de session Tauri");
    }
    Ok(renomme)
}

/// Deletes a folder, with bounded retries: on Windows, SQLite may keep files
/// open for a short moment after the store was closed.
async fn supprimer_dossier(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(error).with_context(|| format!("inspection de {}", path.display()));
        }
    }
    let mut derniere = None;
    for essai in 0..TENTATIVES_SUPPRESSION {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => {
                derniere = Some(error);
                if essai + 1 < TENTATIVES_SUPPRESSION {
                    tokio::time::sleep(PAUSE_SUPPRESSION).await;
                }
            }
        }
    }
    Err(anyhow::Error::new(derniere.expect("au moins un essai"))
        .context(format!("suppression de {}", path.display())))
}

/// Cleans a work folder after a failure: the original error of the import is
/// returned, not that of the cleanup. A leftover is harmless (GPUI only reads
/// `matrix`) and will be handled at the next attempt.
async fn nettoyer_dossier(path: &Path) {
    if let Err(error) = supprimer_dossier(path).await {
        log::warn!("[Sion][reprise] dossier de travail non supprimé ({error:#}) : il sera retiré au prochain essai");
    }
}

fn chemin_renomme(source: &Path) -> PathBuf {
    let horodatage = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let parent = source.parent().unwrap_or_else(|| Path::new("."));
    let mut candidate = parent.join(format!("matrix-rust.repris-par-gpui-{horodatage}"));
    let mut suffixe = 1;
    while candidate.exists() {
        candidate = parent.join(format!(
            "matrix-rust.repris-par-gpui-{horodatage}-{suffixe}"
        ));
        suffixe += 1;
    }
    candidate
}

fn copier_arbre(source: &Path, destination: &Path) -> Result<()> {
    std::fs::create_dir_all(destination)
        .with_context(|| format!("création de {}", destination.display()))?;
    for entry in std::fs::read_dir(source)
        .with_context(|| format!("lecture de {}", source.display()))?
    {
        let entry = entry?;
        let chemin = entry.path();
        // A file listed then gone is transient: SQLite erases its `-wal`/`-shm`
        // when it closes the last connection, which may cross the copy right
        // after the 2.0 client closed. The offline check that follows opens the
        // copied store again anyway.
        let metadata = match std::fs::symlink_metadata(&chemin) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("lecture de {}", chemin.display()));
            }
        };
        let cible = destination.join(entry.file_name());
        if metadata.is_dir() {
            copier_arbre(&chemin, &cible)?;
        } else if metadata.is_file() {
            match std::fs::copy(&chemin, &cible) {
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(error).with_context(|| format!("copie de {}", chemin.display()));
                }
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(
                    &cible,
                    std::fs::Permissions::from_mode(metadata.permissions().mode()),
                );
            }
        }
        // The symbolic links are ignored: a session must not take the copy out
        // of its folder.
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sion_matrix::CoffreMemoire;

    async fn session_fixture(root: &Path, phrase: &str) -> TauriProfile {
        let tauri = TauriProfile::new(root.join("tauri"), root.join("webview"));
        let matrix = tauri.matrix_dir();
        std::fs::create_dir_all(matrix.join(DOSSIER_MAGASIN)).unwrap();
        std::fs::write(
            matrix.join(FICHIER_SESSION),
            serde_json::to_vec_pretty(&serde_json::json!({
                "serveur": "https://sionchat.fr/",
                "utilisateur": "@test:sionchat.fr",
                "appareil": "APPAREIL",
                "secrets": {
                    "jeton_acces": "jeton-de-test",
                    "phrase_magasin": phrase
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let store = SqliteCryptoStore::open(matrix.join(DOSSIER_MAGASIN), Some(phrase))
            .await
            .unwrap();
        drop(store);
        tauri
    }

    fn secret(phrase: &str) -> String {
        serde_json::json!({
            "jeton_acces": "jeton-de-test",
            "phrase_magasin": phrase
        })
        .to_string()
    }

    #[tokio::test]
    async fn session_is_moved_only_after_offline_verification() {
        let root = tempfile::tempdir().unwrap();
        let tauri = session_fixture(root.path(), "phrase-correcte").await;
        let gpui = root.path().join("gpui");
        std::fs::create_dir_all(&gpui).unwrap();
        let vault = CoffreMemoire::default();

        let renamed = move_session(MoveRequest {
            tauri: &tauri,
            gpui_dir: &gpui,
            secret: &secret("phrase-correcte"),
            vault: &vault,
            tauri_closed: true,
        })
        .await
        .unwrap();

        assert!(gpui.join("matrix/session.json").is_file());
        let gpui_session =
            std::fs::read_to_string(gpui.join("matrix/session.json")).unwrap();
        assert!(!gpui_session.contains("\"secrets\""));
        let tauri_session = std::fs::read_to_string(renamed.join(FICHIER_SESSION)).unwrap();
        let tauri_value: serde_json::Value = serde_json::from_str(&tauri_session).unwrap();
        assert!(tauri_value.get("secrets").is_some());
        assert!(!tauri.matrix_dir().exists());
        assert!(renamed.is_dir());
        assert_eq!(vault.lire().as_deref(), Some(secret("phrase-correcte").as_str()));
        verify_offline(&gpui.join("matrix"), &secret("phrase-correcte"))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn secret_is_read_from_the_session_file_while_the_tauri_vault_is_dormant() {
        let root = tempfile::tempdir().unwrap();
        let tauri = session_fixture(root.path(), "phrase-fichier").await;
        let lu = read_tauri_secret(&tauri).unwrap().expect("secret de session");
        assert_eq!(lu, secret("phrase-fichier"));
    }

    #[tokio::test]
    async fn wrong_passphrase_rolls_everything_back_and_keeps_tauri_intact() {
        let root = tempfile::tempdir().unwrap();
        let tauri = session_fixture(root.path(), "phrase-correcte").await;
        let gpui = root.path().join("gpui");
        std::fs::create_dir_all(&gpui).unwrap();
        let vault = CoffreMemoire::default();

        let error = move_session(MoveRequest {
            tauri: &tauri,
            gpui_dir: &gpui,
            secret: &secret("mauvaise-phrase"),
            vault: &vault,
            tauri_closed: true,
        })
        .await
        .unwrap_err();
        assert!(error.to_string().contains("chiffrement"), "{error:#}");
        // The work folder is never `matrix`: even when Windows keeps a file
        // locked for a moment, GPUI sees no session.
        assert!(!gpui.join("matrix").exists());
        assert!(!session_present(&gpui.join("matrix")));
        assert!(tauri.matrix_dir().join(FICHIER_SESSION).is_file());
        assert!(vault.lire().is_none());
    }

    #[tokio::test]
    async fn a_residual_work_folder_neither_blocks_nor_counts_as_a_session() {
        let root = tempfile::tempdir().unwrap();
        let tauri = session_fixture(root.path(), "phrase-correcte").await;
        let gpui = root.path().join("gpui");
        let travail = gpui.join(DOSSIER_TRAVAIL);
        std::fs::create_dir_all(&travail).unwrap();
        std::fs::write(travail.join(FICHIER_SESSION), b"residu d'une reprise interrompue").unwrap();
        std::fs::create_dir_all(travail.join(DOSSIER_MAGASIN)).unwrap();
        std::fs::write(
            travail.join(DOSSIER_MAGASIN).join(BASE_CHIFFREMENT),
            b"pas une vraie base",
        )
        .unwrap();
        let vault = CoffreMemoire::default();

        // GPUI only reads `<gpui>/matrix`: the leftover is not a session.
        assert!(!session_present(&gpui.join("matrix")));

        let renamed = move_session(MoveRequest {
            tauri: &tauri,
            gpui_dir: &gpui,
            secret: &secret("phrase-correcte"),
            vault: &vault,
            tauri_closed: true,
        })
        .await
        .expect("un reliquat ne doit pas empêcher la reprise");

        assert!(session_present(&gpui.join("matrix")));
        assert!(!travail.exists(), "le reliquat a été remplacé par la copie vérifiée");
        assert!(!tauri.matrix_dir().exists());
        assert!(renamed.is_dir());
        verify_offline(&gpui.join("matrix"), &secret("phrase-correcte"))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_refusing_vault_keeps_the_secrets_in_the_private_session_file() {
        let root = tempfile::tempdir().unwrap();
        let tauri = session_fixture(root.path(), "phrase-correcte").await;
        let gpui = root.path().join("gpui");
        std::fs::create_dir_all(&gpui).unwrap();
        let vault = CoffreMemoire::refusant();

        let renamed = move_session(MoveRequest {
            tauri: &tauri,
            gpui_dir: &gpui,
            secret: &secret("phrase-correcte"),
            vault: &vault,
            tauri_closed: true,
        })
        .await
        .expect("un coffre refusé ne doit pas faire échouer la reprise");

        let fichier = gpui.join("matrix").join(FICHIER_SESSION);
        let session: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&fichier).unwrap()).unwrap();
        // Same form as `Session::enregistrer` of sion-matrix when the vault
        // refuses: the secrets stay in the session file.
        let secrets = session.get("secrets").expect("secrets conservés dans le fichier");
        assert_eq!(secrets["phrase_magasin"], "phrase-correcte");
        assert!(vault.lire().is_none());
        // The renamed Tauri folder keeps its secret, so the import stays
        // reversible; the GPUI copy is self-sufficient.
        assert!(renamed.join(FICHIER_SESSION).is_file());
        assert!(!tauri.matrix_dir().exists());
        // The kept secret does open the store, and `Session::charger` reads
        // this same form (`secrets` wins over the vault).
        verify_offline(&gpui.join("matrix"), &secret("phrase-correcte"))
            .await
            .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&fichier).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "le fichier de session doit rester privé");
        }
    }

    #[tokio::test]
    async fn an_open_tauri_is_never_touched() {
        let root = tempfile::tempdir().unwrap();
        let tauri = session_fixture(root.path(), "phrase").await;
        let gpui = root.path().join("gpui");
        std::fs::create_dir_all(&gpui).unwrap();
        let vault = CoffreMemoire::default();
        assert!(
            move_session(MoveRequest {
                tauri: &tauri,
                gpui_dir: &gpui,
                secret: &secret("phrase"),
                vault: &vault,
                tauri_closed: false,
            })
            .await
            .is_err()
        );
        assert!(tauri.matrix_dir().join(FICHIER_SESSION).is_file());
        assert!(!gpui.join("matrix").exists());
    }

    #[tokio::test]
    async fn existing_gpui_session_is_preserved() {
        let root = tempfile::tempdir().unwrap();
        let tauri = session_fixture(root.path(), "phrase").await;
        let gpui = root.path().join("gpui");
        std::fs::create_dir_all(gpui.join("matrix")).unwrap();
        std::fs::write(gpui.join("matrix/session.json"), b"{}").unwrap();
        let vault = CoffreMemoire::default();
        assert!(
            move_session(MoveRequest {
                tauri: &tauri,
                gpui_dir: &gpui,
                secret: &secret("phrase"),
                vault: &vault,
                tauri_closed: true,
            })
            .await
            .is_err()
        );
        assert_eq!(std::fs::read(gpui.join("matrix/session.json")).unwrap(), b"{}");
        assert!(tauri.matrix_dir().join(FICHIER_SESSION).is_file());
    }

    #[tokio::test]
    async fn metadata_never_exposes_the_secrets_field() {
        let root = tempfile::tempdir().unwrap();
        let tauri = TauriProfile::new(root.path().into(), root.path().into());
        let matrix = tauri.matrix_dir();
        std::fs::create_dir_all(&matrix).unwrap();
        std::fs::write(
            matrix.join(FICHIER_SESSION),
            br#"{"serveur":"https://s.sion","utilisateur":"@a:sion","appareil":"D","secrets":{"jeton_acces":"secret"}}"#,
        )
        .unwrap();
        let metadata = read_session_metadata(&matrix).unwrap();
        assert_eq!(metadata.utilisateur, "@a:sion");
        assert_eq!(metadata.appareil, "D");
    }
}
