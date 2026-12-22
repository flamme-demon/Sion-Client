// L'APK est la seule cible : sur l'hôte, seuls les tests compilent, sans le
// code JNI qui appelle une partie du moteur. Le code mort se juge sur la
// compilation Android.
#![cfg_attr(not(target_os = "android"), allow(dead_code, unused_imports))]

use tauri::Manager;

#[cfg(target_os = "android")]
mod android_natif;
// Native voice state, RMS speaking detector and data-channel protocol.
mod voice_native;
mod speaking;
mod audio_playback;
mod matrix_pont;
mod media_cache;
mod media_server;
mod mises_a_jour;
mod diagnostic;
#[cfg(all(test, feature = "native-voice"))]
mod native_audio_tests;
#[cfg(feature = "native-voice")]
mod camera_capture;
#[cfg(feature = "native-voice")]
mod camera_effects;
mod native_video_transport;
// Native LiveKit engine, enabled by the native-voice feature.
#[cfg(feature = "native-voice")]
mod voice_engine;
// Réglages purs du partage d'écran, inclus aussi par `sion-gpui` via #[path].
// L'APK ne partage pas son écran : il n'en prend que les réglages du micro et
// de la réception.
#[cfg(feature = "native-voice")]
#[allow(dead_code)]
mod screenshare_options;
mod link_preview_fetch;
use std::hash::{Hash, Hasher};

pub(crate) type TauriRuntime = tauri::Wry;

/// Aperçus de liens : le client les télécharge lui-même (voir le module
/// partagé `link_preview_fetch`, également inclus par `sion-gpui`).
#[tauri::command]
async fn fetch_link_preview(url: String) -> Result<link_preview_fetch::LinkPreview, String> {
    let mut preview = link_preview_fetch::fetch_link_preview(&url).await?;
    // La WebView applique COEP/CORS : l'image doit voyager en data URI.
    if let Some(image) = preview.image.take() {
        preview.image = link_preview_fetch::image_to_data_uri(link_preview_fetch::client(), &image).await;
    }
    Ok(preview)
}

async fn read_response_limited(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    if response
        .content_length()
        .is_some_and(|n| n > max_bytes as u64)
    {
        return Err("Réponse trop volumineuse".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("lecture réponse: {e}"))?
    {
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err("Réponse trop volumineuse".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

#[cfg(test)]
mod security_tests {
    use super::{sanitize_download_filename, write_private_file_atomic};

    #[test]
    fn download_filename_cannot_escape_target_directory() {
        assert!(sanitize_download_filename("../secret.txt").is_err());
        assert!(sanitize_download_filename("/tmp/secret.txt").is_err());
        assert!(sanitize_download_filename("ok.txt").is_ok());
    }

    #[test]
    fn session_write_replaces_the_complete_file_atomically() {
        let directory = std::env::temp_dir().join(format!(
            "sion-session-atomic-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("session.json");

        write_private_file_atomic(&path, br#"{"generation":1}"#).unwrap();
        write_private_file_atomic(&path, br#"{"generation":2,"complete":true}"#).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            r#"{"generation":2,"complete":true}"#
        );
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }

        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_dir(directory);
    }

}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    open::that(&url).map_err(|e| format!("Failed to open URL: {}", e))
}

/// Download a file to a temp directory and open it with the system default application.
#[tauri::command]
async fn open_file_default(url: String, filename: String) -> Result<String, String> {
    let temp_dir = std::env::temp_dir().join("sion-files");
    std::fs::create_dir_all(&temp_dir).map_err(|e| format!("mkdir: {e}"))?;
    let filename = sanitize_download_filename(&filename)?;
    let path = temp_dir.join(&filename);

    let bytes = octets_a_telecharger(url).await?;
    std::fs::write(&path, &bytes).map_err(|e| format!("write: {e}"))?;

    open::that(&path).map_err(|e| format!("open: {e}"))?;
    Ok(path.to_string_lossy().to_string())
}

/// Download a file and save it to the user's Downloads folder.
#[tauri::command]
async fn download_file(url: String, filename: String) -> Result<String, String> {
    let downloads = dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .ok_or_else(|| "Cannot find Downloads directory".to_string())?;
    std::fs::create_dir_all(&downloads).map_err(|e| format!("mkdir: {e}"))?;

    let filename = sanitize_download_filename(&filename)?;
    // Avoid overwriting: append (1), (2), etc. if file already exists
    let base = std::path::Path::new(&filename);
    let stem = base
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let ext = base
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let mut path = downloads.join(&filename);
    let mut counter = 1u32;
    while path.exists() {
        path = downloads.join(format!("{stem} ({counter}){ext}"));
        counter += 1;
    }

    let bytes = octets_a_telecharger(url).await?;
    std::fs::write(&path, &bytes).map_err(|e| format!("write: {e}"))?;

    Ok(path.to_string_lossy().to_string())
}

/// Read attachments from the Rust media store when the URL is sion-media or mxc.
/// These are decrypted local media references, not ordinary HTTP download URLs.
async fn octets_a_telecharger(url: String) -> Result<Vec<u8>, String> {
    let source = url.clone();
    let depot =
        tauri::async_runtime::spawn_blocking(move || matrix_pont::fichier_media_matrix(&source))
            .await
            .map_err(|e| format!("média : {e}"))?;
    if let Some(fichier) = depot {
        return std::fs::read(fichier?).map_err(|e| format!("lecture : {e}"));
    }
    let resp = reqwest::Client::new()
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("download: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    read_response_limited(resp, 512 * 1024 * 1024).await
}

fn sanitize_download_filename(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || name.contains('\\')
        || name.bytes().any(|b| b == 0 || b < 0x20)
    {
        return Err("Nom de fichier invalide".into());
    }
    if std::path::Path::new(name).is_absolute() {
        return Err("Chemin de fichier absolu interdit".into());
    }
    Ok(name.chars().take(240).collect())
}

#[tauri::command]
fn open_local_file(path: String) -> Result<(), String> {
    open::that(&path).map_err(|e| format!("open file: {e}"))?;
    Ok(())
}

#[tauri::command]
fn show_in_folder(path: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    let dir = if p.is_dir() {
        p
    } else {
        p.parent().unwrap_or(p)
    };
    open::that(dir).map_err(|e| format!("open folder: {e}"))?;
    Ok(())
}

#[tauri::command]
fn exit_app(app: tauri::AppHandle<TauriRuntime>) {
    app.exit(0);
}

/// Write sensitive data to a neighboring temporary file, flush it, then
/// replace atomically on the same filesystem; never expose a partial session.
fn write_private_file_atomic(path: &std::path::Path, contents: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

    let parent = path
        .parent()
        .ok_or_else(|| "chemin de session sans dossier parent".to_string())?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "nom de fichier de session invalide".to_string())?;
    let temp_id = NEXT_TEMP_ID.fetch_add(1, AtomicOrdering::Relaxed);
    let temp_path = parent.join(format!(".{file_name}.tmp-{}-{temp_id}", std::process::id()));

    let result = (|| -> Result<(), String> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp_path).map_err(|e| e.to_string())?;
        file.write_all(contents).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);

        std::fs::rename(&temp_path, path).map_err(|e| e.to_string())?;

        // On Unix, fsync the directory to make the rename durable. Set mode 0600
        // at creation so other users never gain a temporary read window.
        std::fs::File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(())
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(&temp_path);
    }
    result
}

#[tauri::command]
fn persist_session(app: tauri::AppHandle<TauriRuntime>, json: String) -> Result<(), String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // Android garde la session complète dans son fichier privé (0600).
    let path = dir.join("session.json");
    write_private_file_atomic(&path, json.as_bytes())
}

#[tauri::command]
fn load_session(app: tauri::AppHandle<TauriRuntime>) -> Result<String, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let raw = std::fs::read_to_string(dir.join("session.json")).unwrap_or_default();
    Ok(raw)
}

/// Read the actual OS locale; navigator.language can stay en-US in a
/// WebKit profile regardless of the system language.
#[tauri::command]
fn system_locale() -> String {
    sys_locale::get_locale().unwrap_or_else(|| "fr".to_string())
}

pub(crate) fn sion_media_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("sion-media");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Purge decrypted media by age, then oldest-first until under the size cap.
/// These files are readable by programs in the same session, including media
/// from encrypted rooms. Return removed file and byte counts.
pub(crate) fn purger_medias_temporaires(
    age_max: std::time::Duration,
    taille_max: u64,
) -> (usize, u64) {
    if taille_max == 0 {
        media_cache::global().clear()
    } else {
        media_cache::global().prune(age_max, taille_max)
    }
}

/// Generate an SVG QR locally from login text or binary Matrix verification data.
#[tauri::command]
fn qr_svg(texte: Option<String>, octets_base64: Option<String>) -> Result<String, String> {
    use base64::Engine as _;
    let octets = match (texte, octets_base64) {
        (Some(t), _) => t.into_bytes(),
        (None, Some(b)) => base64::engine::general_purpose::STANDARD
            .decode(b)
            .map_err(|e| e.to_string())?,
        (None, None) => return Err("rien à coder".into()),
    };
    let code = qrcode::QrCode::new(octets).map_err(|e| e.to_string())?;
    Ok(code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(240, 240)
        .quiet_zone(true)
        .dark_color(qrcode::render::svg::Color("#000000"))
        .light_color(qrcode::render::svg::Color("#ffffff"))
        .build())
}

/// Remove all decrypted disk media on logout.
#[tauri::command]
fn vider_medias_temporaires() -> usize {
    purger_medias_temporaires(std::time::Duration::ZERO, 0).0
}

#[tauri::command]
fn media_cache_retenir(url: String) -> Option<u64> {
    media_cache::acquire(&url)
}

#[tauri::command]
fn media_cache_liberer(id: Option<u64>) {
    if let Some(id) = id {
        media_cache::release(id);
    } else {
        media_cache::release_all();
    }
}

/// Purge only media caches; preserve the session and Matrix keys.
#[tauri::command]
async fn purger_caches_medias() -> Result<usize, String> {
    matrix_pont::vider_cache_medias().await?;
    tauri::async_runtime::spawn_blocking(|| media_cache::global().clear().0)
        .await
        .map_err(|e| e.to_string())
}

/// Octets d'une requête. Sous Android, Tauri ne transmet pas de corps
/// binaire : ils arrivent en base64 dans `base64`.
pub(crate) fn corps_binaire(corps: &tauri::ipc::InvokeBody) -> Result<std::borrow::Cow<'_, [u8]>, String> {
    use base64::Engine as _;
    match corps {
        tauri::ipc::InvokeBody::Raw(octets) => Ok(octets.into()),
        tauri::ipc::InvokeBody::Json(valeur) => {
            let texte = valeur.get("base64").and_then(|v| v.as_str()).ok_or("corps binaire attendu")?;
            base64::engine::general_purpose::STANDARD
                .decode(texte)
                .map(Into::into)
                .map_err(|e| e.to_string())
        }
    }
}

/// Dépôt que ce morceau continue, s'il n'est pas le premier.
fn suite_de_depot(corps: &tauri::ipc::InvokeBody) -> Option<&str> {
    match corps {
        tauri::ipc::InvokeBody::Json(valeur) => valeur.get("suite").and_then(|v| v.as_str()),
        tauri::ipc::InvokeBody::Raw(_) => None,
    }
}

/// N'accepte que le chemin d'un dépôt fait par `stage_media`.
fn depot_en_cours(chemin: &str) -> Result<std::path::PathBuf, String> {
    let nom = std::path::Path::new(chemin).file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let attendu = sion_media_dir().join(nom);
    if nom.starts_with("sion_in_") && attendu.as_path() == std::path::Path::new(chemin) {
        Ok(attendu)
    } else {
        Err("dépôt inconnu".to_owned())
    }
}

#[cfg(test)]
mod depot_tests {
    use super::{corps_binaire, depot_en_cours, sion_media_dir, suite_de_depot};
    use tauri::ipc::InvokeBody;

    #[test]
    fn lit_les_octets_bruts_ou_en_base64() {
        assert_eq!(corps_binaire(&InvokeBody::Raw(vec![1, 2])).unwrap().as_ref(), [1, 2]);
        let corps = InvokeBody::Json(serde_json::json!({ "base64": "AQI=", "suite": "/x" }));
        assert_eq!(corps_binaire(&corps).unwrap().as_ref(), [1, 2]);
        assert_eq!(suite_de_depot(&corps), Some("/x"));
        assert_eq!(suite_de_depot(&InvokeBody::Json(serde_json::json!({ "base64": "", "suite": null }))), None);
        assert!(corps_binaire(&InvokeBody::Json(serde_json::json!([1, 2]))).is_err());
    }

    #[test]
    fn ne_continue_qu_un_depot_de_sion() {
        let dossier = sion_media_dir();
        assert!(depot_en_cours(&dossier.join("sion_in_a.png").to_string_lossy()).is_ok());
        for refuse in [dossier.join("sion_mx_a"), dossier.join("../sion_in_a"), "/etc/sion_in_a".into(), "".into()] {
            assert!(depot_en_cours(&refuse.to_string_lossy()).is_err(), "{refuse:?}");
        }
    }
}

/// Stage raw binary request bytes in a temporary file and return its path.
/// Avoid the legacy base64 round trip and its large intermediate webview strings.
#[tauri::command]
fn stage_media(request: tauri::ipc::Request<'_>) -> Result<String, String> {
    let bytes = corps_binaire(request.body())?;
    if let Some(suite) = suite_de_depot(request.body()) {
        let path = depot_en_cours(suite)?;
        let _reader = media_cache::retain_path(&path);
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .and_then(|mut file| file.write_all(&bytes))
            .map_err(|e| e.to_string())?;
        return Ok(suite.to_owned());
    }
    let ext = request
        .headers()
        .get("x-sion-ext")
        .and_then(|v| v.to_str().ok())
        .map(|v| {
            v.chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
        })
        .filter(|v| !v.is_empty() && v.len() <= 8)
        .unwrap_or_else(|| "bin".to_string());
    // Purge des intermédiaires de plus de 24 h avant d'en déposer un nouveau.
    media_cache::global().prune(media_cache::MAX_AGE, media_cache::MAX_BYTES);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.len().hash(&mut hasher);
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
        .hash(&mut hasher);
    let path = sion_media_dir().join(format!("sion_in_{:x}.{}", hasher.finish(), ext));
    let _reader = media_cache::retain_path(&path);
    std::fs::write(&path, &bytes).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

/// Return the local media-server port; zero selects the blob URL fallback.
#[tauri::command]
fn media_server_port() -> u16 {
    media_server::port()
}

// ─────────────────────────────────────────────────────────────────────────
// yt-dlp: download external-media audio (YouTube, etc.) for the soundboard
// and voice-channel cues. Mirrors the ffmpeg model: a self-contained binary
// downloaded on demand into <app-data>/bin, resolved at call time.
// ─────────────────────────────────────────────────────────────────────────

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Install Ring explicitly: Matrix and LiveKit enable different TLS providers.
    // rustls 0.23.48 deprecates `ring::default_provider` (no post-quantum key
    // exchange). GPUI installs aws-lc-rs; switching this build to it too needs
    // the LiveKit and Matrix connections tested on Android first.
    #[cfg(feature = "moteur-matrix-rust")]
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();

    let builder = tauri::Builder::<TauriRuntime>::default();

    let builder = builder.invoke_handler(tauri::generate_handler![
        mises_a_jour::update_platform,
        mises_a_jour::update_download,
        matrix_pont::matrix_moteur,
        matrix_pont::commandes::matrix_etat,
        matrix_pont::commandes::matrix_connecter,
        matrix_pont::commandes::matrix_reprendre,
        matrix_pont::commandes::matrix_deconnecter,
        matrix_pont::commandes::matrix_salons,
        matrix_pont::commandes::matrix_ecart_horloge,
        matrix_pont::commandes::matrix_fils,
        matrix_pont::commandes::matrix_charger_historique,
        matrix_pont::commandes::matrix_marquer_lu,
        matrix_pont::commandes::matrix_epingles,
        matrix_pont::commandes::matrix_message,
        matrix_pont::commandes::matrix_envoyer_texte,
        matrix_pont::commandes::matrix_repondre,
        matrix_pont::commandes::matrix_editer,
        matrix_pont::commandes::matrix_supprimer,
        matrix_pont::commandes::matrix_reagir,
        matrix_pont::commandes::matrix_poker,
        matrix_pont::commandes::matrix_creer_sondage,
        matrix_pont::commandes::matrix_voter,
        matrix_pont::commandes::matrix_clore_sondage,
        matrix_pont::commandes::matrix_epingler,
        matrix_pont::commandes::matrix_envoyer_fichier,
        matrix_pont::commandes::matrix_envoyer_image_url,
        matrix_pont::commandes::matrix_taille_max_envoi,
        matrix_pont::commandes::matrix_details_salon,
        matrix_pont::commandes::matrix_rechercher_utilisateurs,
        matrix_pont::commandes::matrix_admins_serveur,
        matrix_pont::commandes::matrix_nom_utilisateur,
        matrix_pont::commandes::matrix_avatar_utilisateur,
        matrix_pont::commandes::matrix_appareils,
        matrix_pont::commandes::matrix_inviter,
        matrix_pont::commandes::matrix_expulser,
        matrix_pont::commandes::matrix_bannir,
        matrix_pont::commandes::matrix_debannir,
        matrix_pont::commandes::matrix_changer_niveau,
        matrix_pont::commandes::matrix_rejoindre,
        matrix_pont::commandes::matrix_quitter,
        matrix_pont::commandes::matrix_renommer_salon,
        matrix_pont::commandes::matrix_changer_sujet,
        matrix_pont::commandes::matrix_changer_avatar_salon,
        matrix_pont::commandes::matrix_changer_regle_acces,
        matrix_pont::commandes::matrix_creer_salon,
        matrix_pont::commandes::matrix_creer_espace,
        matrix_pont::commandes::matrix_rejoindre_espace,
        matrix_pont::commandes::matrix_rejoindre_avec_via,
        matrix_pont::commandes::matrix_hierarchie_espace,
        matrix_pont::commandes::matrix_mp_avec,
        matrix_pont::commandes::matrix_changer_nom,
        matrix_pont::commandes::matrix_changer_avatar,
        matrix_pont::commandes::matrix_changer_mot_de_passe,
        matrix_pont::commandes::matrix_supprimer_appareil,
        matrix_pont::commandes::matrix_est_suspendu,
        matrix_pont::commandes::matrix_forcer_entree,
        matrix_pont::commandes::matrix_annoncer_validation,
        matrix_pont::commandes::matrix_annuaire_public,
        matrix_pont::commandes::matrix_apercu_acces,
        matrix_pont::commandes::matrix_demander_acces,
        matrix_pont::commandes::matrix_ecrire,
        matrix_pont::commandes::matrix_connecter_jeton,
        matrix_pont::commandes::matrix_jeton_connexion,
        matrix_pont::commandes::matrix_verification_emojis,
        matrix_pont::commandes::matrix_verification_scanner,
        matrix_pont::commandes::matrix_verification_confirmer_qr,
        qr_svg,
        vider_medias_temporaires,
        media_cache_retenir,
        media_cache_liberer,
        purger_caches_medias,
        matrix_pont::commandes::matrix_enregistrer_pusher,
        matrix_pont::commandes::matrix_retirer_pusher,
        matrix_pont::commandes::matrix_lectures,
        matrix_pont::commandes::matrix_signaler,
        matrix_pont::commandes::matrix_ignorer,
        matrix_pont::commandes::matrix_ne_plus_ignorer,
        matrix_pont::commandes::matrix_ignores,
        matrix_pont::commandes::matrix_banniere,
        matrix_pont::commandes::matrix_salons_en_commun,
        matrix_pont::commandes::matrix_changer_banniere,
        matrix_pont::commandes::matrix_supprimer_compte,
        matrix_pont::commandes::matrix_sonder_entrees,
        matrix_pont::commandes::matrix_verifier_nom,
        matrix_pont::commandes::matrix_politique_mot_de_passe,
        matrix_pont::commandes::matrix_entrer_par_navigateur,
        matrix_pont::commandes::matrix_retour_navigateur,
        matrix_pont::commandes::matrix_annuler_entree,
        matrix_pont::commandes::matrix_autoriser_par_qr,
        matrix_pont::commandes::matrix_annuler_autorisation,
        matrix_pont::commandes::matrix_renvoyer_courriel,
        matrix_pont::commandes::matrix_page_compte,
        matrix_pont::commandes::matrix_jeton_inscription_valide,
        matrix_pont::commandes::matrix_lire_invitation,
        matrix_pont::commandes::matrix_lien_invitation,
        matrix_pont::commandes::matrix_demandes_invitation,
        matrix_pont::commandes::matrix_demander_invitation,
        matrix_pont::commandes::matrix_repondre_demande,
        matrix_pont::commandes::matrix_inscrire,
        matrix_pont::commandes::matrix_requete_admin,
        matrix_pont::commandes::matrix_salon_admin,
        matrix_pont::commandes::matrix_commande_admin,
        matrix_pont::commandes::matrix_verification,
        matrix_pont::commandes::matrix_demarrer_verification,
        matrix_pont::commandes::matrix_confirmer_emojis,
        matrix_pont::commandes::matrix_refuser_emojis,
        matrix_pont::commandes::matrix_annuler_verification,
        matrix_pont::commandes::matrix_appareil_verifie,
        matrix_pont::commandes::matrix_messages_indechiffrables,
        matrix_pont::commandes::matrix_restaurer_par_cle,
        matrix_pont::commandes::matrix_restaurer_automatiquement,
        matrix_pont::commandes::matrix_a_besoin_amorcage,
        matrix_pont::commandes::matrix_amorcer,
        matrix_pont::commandes::matrix_nouvelle_cle_recuperation,
        matrix_pont::commandes::matrix_salon_soundboard,
        matrix_pont::commandes::matrix_creer_ou_synchroniser_soundboard,
        matrix_pont::commandes::matrix_sons,
        matrix_pont::commandes::matrix_memes,
        matrix_pont::commandes::matrix_ajouter_son,
        matrix_pont::commandes::matrix_modifier_son,
        matrix_pont::commandes::matrix_modifier_meme,
        matrix_pont::commandes::matrix_supprimer_du_soundboard,
        matrix_pont::commandes::matrix_envoyer_evenement,
        matrix_pont::commandes::matrix_envoyer_etat,
        matrix_pont::commandes::matrix_etats,
        matrix_pont::commandes::matrix_versions_salon,
        matrix_pont::commandes::matrix_publier_version,
        matrix_pont::commandes::matrix_ouvrir_droit_version,
        matrix_pont::commandes::matrix_rafraichir_nom_appareil,
        matrix_pont::commandes::matrix_historique_filtre,
        matrix_pont::commandes::matrix_url_media,
        matrix_pont::commandes::matrix_definir_pousseur,
        matrix_pont::commandes::matrix_supprimer_regle_push,
        matrix_pont::commandes::matrix_definir_regle_push,
        matrix_pont::commandes::matrix_rejoindre_voix,
        matrix_pont::commandes::matrix_quitter_voix,
        matrix_pont::commandes::matrix_etat_voix,
        matrix_pont::commandes::matrix_republier_voix,
        matrix_pont::commandes::matrix_rejouer_cles_voix,
        open_url,
        open_file_default,
        download_file,
        open_local_file,
        show_in_folder,
        fetch_link_preview,
        stage_media,
        media_server_port,
        exit_app,
        persist_session,
        load_session,
        system_locale,
        voice_native::voice_native_status,
        voice_native::voice_native_available,
        voice_native::voice_native_audio_devices,
        voice_native::voice_native_switch_audio_device,
        voice_native::voice_native_set_audio_processing,
        voice_native::voice_native_start_microphone_test,
        voice_native::voice_native_stop_audio_test,
        voice_native::voice_native_audio_level,
        voice_native::voice_native_test_speaker,
        voice_native::voice_native_set_audio_quality,
        voice_native::voice_native_debug,
        voice_native::voice_native_connect,
        voice_native::voice_native_disconnect,
        voice_native::voice_native_play_soundboard,
        audio_playback::audio_native_open,
        audio_playback::audio_native_push,
        audio_playback::audio_native_pause,
        audio_playback::audio_native_volume,
        audio_playback::audio_native_status,
        audio_playback::audio_native_stop,
        voice_native::voice_native_set_muted,
        voice_native::voice_native_set_deafened,
        voice_native::voice_native_set_e2ee_key,
        voice_native::voice_native_publish_data,
        voice_native::voice_native_extend_soundboard_badge,
        voice_native::voice_media_caps,
        voice_native::voice_native_set_screenshare_audio_muted,
        voice_native::voice_native_set_screenshare_audio_volume,
        voice_native::voice_native_set_participant_volume,
        voice_native::voice_native_latence,
        voice_native::voice_native_get_screenshare_audio_state,
        voice_native::voice_native_video_port,
        voice_native::voice_native_set_screensharing,
        voice_native::voice_native_camera_available,
        voice_native::voice_native_camera_devices,
        voice_native::voice_native_camera_preview,
        voice_native::voice_native_camera_set_enabled,
        voice_native::voice_native_camera_state,
        #[cfg(feature = "native-voice")]
        camera_effects::voice_native_camera_effects_available,
        #[cfg(feature = "native-voice")]
        camera_effects::voice_native_camera_effects_status,
        #[cfg(feature = "native-voice")]
        camera_effects::voice_native_camera_effects_set,
        #[cfg(feature = "native-voice")]
        camera_effects::voice_native_camera_background_import,
        voice_native::voice_native_capture_maintenue,
        voice_native::voice_native_set_screenshare_video_visible,
    ]);

    let builder = builder.manage(mises_a_jour::UpdateState::default());

    let builder = matrix_pont::enregistrer_protocole(builder);
    // Android polls received share frames because its WebView cannot connect
    // to the local WebSocket; see native_video_transport::images_depuis.
    let builder = builder.register_uri_scheme_protocol("sion-video", |_ctx, requete| {
        let vu = requete
            .uri()
            .query()
            .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("vu=")))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        tauri::http::Response::builder()
            .header("Content-Type", "application/octet-stream")
            .header("Access-Control-Allow-Origin", "*")
            .header("Cache-Control", "no-store")
            .body(native_video_transport::images_depuis(vu))
            .unwrap_or_default()
    });

    let builder = builder
        .plugin(tauri_plugin_notification::init())
        .setup(move |app| {
            // Enable logging in debug and release. Windows GUI builds have no terminal.
            // Write logs under app-data rather than the installation directory so they
            // remain writable and are not mixed with files replaced by the installer.
            app.handle().plugin(
                tauri_plugin_log::Builder::default()
                    .level(log::LevelFilter::Debug)
                    .filter(diagnostic::filtrer)
                    // Use a larger log file than the 40 KB default; WebRTC can otherwise
                    // rotate away relevant diagnostics within seconds during a share.
                    .max_file_size(20 * 1024 * 1024)
                    .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepSome(3))
                    // Les erreurs du runtime restent dans le fichier : les
                    // renvoyer vers une webview défaillante relance la même erreur.
                    .target(
                        tauri_plugin_log::Target::new(tauri_plugin_log::TargetKind::Webview)
                            .filter(diagnostic::vers_console),
                    )
                    .build(),
            )?;
            log::set_max_level(if diagnostic::actif() { log::LevelFilter::Debug } else { log::LevelFilter::Info });
            // Report Android TLS/WebRTC initialization details captured before logging started.
            #[cfg(target_os = "android")]
            android_natif::journaliser_initialisation();
            // Use Android's private app cache for temporary media; /data/local/tmp
            // is inaccessible to ordinary applications.
            if let Ok(cache) = app.path().app_cache_dir() {
                let _ = std::fs::create_dir_all(&cache);
                std::env::set_var("TMPDIR", &cache);
            }
            // Clean old decrypted media and legacy CEF caches on a worker thread;
            // they can contain several gigabytes.
            {
                let cache = app.path().app_cache_dir().ok();
                std::thread::spawn(move || {
                    let (n, octets) = purger_medias_temporaires(
                        media_cache::MAX_AGE,
                        media_cache::MAX_BYTES,
                    );
                    if n > 0 {
                        log::info!("[Sion] médias temporaires : {n} fichier(s) effacé(s), {} Mo libérés", octets / (1024 * 1024));
                    }
                    let _ = cache;
                    loop {
                        std::thread::sleep(std::time::Duration::from_secs(60));
                        media_cache::global().prune(media_cache::MAX_AGE, media_cache::MAX_BYTES);
                        if let Err(e) = tauri::async_runtime::block_on(matrix_pont::entretenir_cache_medias()) {
                            log::warn!("[Sion] nettoyage du cache média Matrix : {e}");
                        }
                    }
                });
            }
            // Initialize the Rust Matrix engine after logging so startup diagnostics are captured.
            matrix_pont::initialiser(app.handle());

            // Install a WebRTC log sink to expose capture and portal failures.
            #[cfg(feature = "native-voice")]
            crate::voice_engine::install_webrtc_log_sink();

            Ok(())
        });

    builder
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
