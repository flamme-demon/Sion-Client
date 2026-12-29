//! Tauri bridge of the Matrix core (`sion-matrix`).
//!
//! See `docs/plan-matrix-rust-sdk.md`.

mod actif {
    use std::sync::{Arc, OnceLock};

    use sion_matrix::{CoeurMatrix, Coffre};
    use tauri::http::{header, Request, Response};
    use tauri::{AppHandle, Emitter, Manager, Runtime, UriSchemeResponder};
    use tokio::sync::broadcast::error::RecvError;

    static COEUR: OnceLock<Arc<CoeurMatrix>> = OnceLock::new();

    /// Android: no system keyring, the secrets stay in the session file.
    struct CoffreSysteme;

    impl Coffre for CoffreSysteme {
        fn lire(&self) -> Option<String> {
            None
        }
        fn ecrire(&self, _secret: &str) -> bool {
            false
        }
        fn effacer(&self) {}
    }

    pub fn initialiser<R: Runtime>(app: &AppHandle<R>) {
        // `SION_MATRIX_DOSSIER`: an isolated core for tests (another account,
        // migration) that leaves the user's session alone. Its secrets stay in
        // the session file (keyring that refuses), not in the shared keyring.
        let (dossier, coffre): (std::path::PathBuf, Arc<dyn Coffre>) = match std::env::var_os("SION_MATRIX_DOSSIER") {
            Some(d) => (d.into(), Arc::new(sion_matrix::CoffreMemoire::refusant())),
            None => match app.path().app_data_dir() {
                Ok(d) => (d.join("matrix-rust"), Arc::new(CoffreSysteme)),
                Err(e) => {
                    log::error!("[Sion][matrix] dossier de données introuvable : {e}");
                    return;
                }
            },
        };
        // Include the platform from the first login, before the webview refresh.
        let os = match std::env::consts::OS {
            "android" => "Android", "ios" => "iOS", "windows" => "Windows",
            "macos" => "macOS", "linux" => "Linux", _ => "Unknown",
        };
        let kind = if matches!(os, "Android" | "iOS") { "Mobile" } else { "Desktop" };
        let nom = format!("Sion Client {} — {kind} ({os})", env!("CARGO_PKG_VERSION"));
        let coeur = Arc::new(CoeurMatrix::nouveau(dossier, &nom, coffre).avec_prefixe_medias(PREFIXE_MEDIAS));
        // The phone has a camera: it can scan the verification QR code.
        coeur.definir_camera(cfg!(target_os = "android"));
        let mut etat = coeur.etat();
        let mut entree = coeur.suivi_entree();
        let mut autorisation = coeur.suivi_autorisation();
        let mut salons = coeur.salons();
        let mut messages = coeur.messages();
        let mut verification = coeur.verification();
        let mut evenements_sion = coeur.evenements_sion();
        let mut cles_voix = coeur.cles_voix();
        let mut frappes = coeur.frappes();
        let mut lectures = coeur.lectures();
        let _ = COEUR.set(coeur);
        log::info!("[Sion][matrix] moteur Rust actif");

        // Relays the connection state and the room list to the webview. The
        // core only publishes the list again when it changed.
        let app_etat = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                let courant = etat.borrow_and_update().clone();
                let _ = app_etat.emit("matrix-etat", &courant);
                if etat.changed().await.is_err() {
                    break;
                }
            }
        });
        // Page to open or e-mail to confirm while signing in.
        let app_entree = app.clone();
        tauri::async_runtime::spawn(async move {
            while entree.changed().await.is_ok() {
                let suivi = entree.borrow_and_update().clone();
                let _ = app_entree.emit("matrix-entree", &suivi);
            }
        });
        // Computer being signed in by scanning its QR code.
        let app_autorisation = app.clone();
        tauri::async_runtime::spawn(async move {
            while autorisation.changed().await.is_ok() {
                let suivi = autorisation.borrow_and_update().clone();
                let _ = app_autorisation.emit("matrix-autorisation", &suivi);
            }
        });
        let app_salons = app.clone();
        tauri::async_runtime::spawn(async move {
            while salons.changed().await.is_ok() {
                let liste = salons.borrow_and_update().clone();
                let _ = app_salons.emit("matrix-salons", &liste);
            }
        });
        // `com.sion.*` events (transcripts, voice kick).
        let app_sion = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                match evenements_sion.recv().await {
                    Ok(ev) => {
                        let _ = app_sion.emit("matrix-evenement-sion", &ev);
                    }
                    Err(RecvError::Lagged(n)) => log::warn!("[Sion][matrix] {n} événement(s) Sion perdu(s) en route"),
                    Err(RecvError::Closed) => break,
                }
            }
        });
        // Media keys of the call: from the core to the native voice engine
        // directly, not through the webview.
        tauri::async_runtime::spawn(async move {
            loop {
                match cles_voix.recv().await {
                    Ok(c) => {
                        remettre_cles(vec![c]).await;
                    }
                    Err(RecvError::Lagged(_)) => {
                        if let Ok(coeur) = self::coeur() {
                            remettre_cles(coeur.cles_voix_connues().await).await;
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        });
        // Typing notices and "seen by": losing a typing notice on the way is
        // harmless (the next one comes within 3 s); behind on the receipts, all
        // are sent again.
        let app_frappes = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                match frappes.recv().await {
                    Ok(f) => {
                        let _ = app_frappes.emit("matrix-frappe", &f);
                    }
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => break,
                }
            }
        });
        let app_lectures = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                match lectures.recv().await {
                    Ok(l) => {
                        let _ = app_lectures.emit("matrix-lectures", &l);
                    }
                    Err(RecvError::Lagged(_)) => {
                        if let Ok(coeur) = self::coeur() {
                            for l in coeur.lectures_actuelles() {
                                let _ = app_lectures.emit("matrix-lectures", &l);
                            }
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        });
        // Steps of the emoji verification.
        let app_verification = app.clone();
        tauri::async_runtime::spawn(async move {
            while verification.changed().await.is_ok() {
                let etat = verification.borrow_and_update().clone();
                let _ = app_verification.emit("matrix-verification", &etat);
            }
        });
        // Thread of a room, at each change. Behind on the core: all the threads
        // are sent again rather than losing one.
        let app_messages = app.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                match messages.recv().await {
                    Ok(fil) => {
                        let _ = app_messages.emit("matrix-messages", &fil);
                    }
                    Err(RecvError::Lagged(_)) => {
                        if let Ok(coeur) = self::coeur() {
                            for fil in coeur.fils_actuels() {
                                let _ = app_messages.emit("matrix-messages", &fil);
                            }
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        });
    }

    /// Prefix under which the webview sees the `sion-media` protocol: Tauri
    /// serves it as `http://<protocole>.localhost/` on Android.
    const PREFIXE_MEDIAS: &str = "http://sion-media.localhost/";

    /// `sion-media://localhost/<clé>[?vignette=1]`: a message media, downloaded
    /// and decrypted by the core. The key names a fixed source: the answer
    /// never changes, the browser can keep it.
    pub fn servir_media(requete: Request<Vec<u8>>, repondeur: UriSchemeResponder) {
        let cle = requete.uri().path().trim_start_matches('/').to_owned();
        // Original, thumbnail of the thread (`?vignette=1`) or avatar
        // (`?avatar=1`).
        let format = sion_matrix::FormatMedia::depuis_requete(requete.uri().query());
        let original = format == sion_matrix::FormatMedia::Original;
        // Range request (video player: seeking, preview, index at the end of an
        // MP4). Served from the file decrypted once: otherwise each request
        // returned the whole video and the player could not seek.
        let plage = requete
            .headers()
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        // Android: the WebView ITSELF applies the range to the intercepted
        // answer. It skips to the requested start in the stream, then reads to
        // the end, and keeps our status. It is therefore given the WHOLE file
        // with a 206 "from the requested start to the end" (a piece already cut
        // was cut twice; a 200 broke seeking).
        let plage = plage.filter(|_| original);
        tauri::async_runtime::spawn(async move {
            let contenu = match coeur() {
                Ok(coeur) => coeur.media_format(&cle, format).await.map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            let reponse = Response::builder().header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
            // The original accepts ranges (see above).
            let reponse = if original { reponse.header(header::ACCEPT_RANGES, "bytes") } else { reponse };
            let reponse = match contenu {
                Ok(octets) if plage.is_some() => {
                    let total = octets.len() as u64;
                    let plage = plage.as_deref().unwrap_or_default();
                    match sion_matrix::plage_http(plage, total, u64::MAX) {
                        Some((debut, _)) => reponse
                            .status(206)
                            .header(header::CONTENT_TYPE, sion_matrix::type_mime(&octets))
                            .header(header::CONTENT_RANGE, format!("bytes {debut}-{}/{total}", total - 1))
                            .header(header::CACHE_CONTROL, "max-age=31536000, immutable")
                            .body(octets),
                        None => reponse
                            .status(416)
                            .header(header::CONTENT_RANGE, format!("bytes */{total}"))
                            .body(Vec::new()),
                    }
                }
                Ok(octets) => reponse
                    .header(header::CONTENT_TYPE, sion_matrix::type_mime(&octets))
                    .header(header::CACHE_CONTROL, "max-age=31536000, immutable")
                    .body(octets),
                Err(e) => {
                    // The core logs the first failure and keeps it for 30 s;
                    // the other pictures of the same avatar add no call.
                    log::debug!("[Sion][matrix] média {cle} indisponible : {e}");
                    reponse.status(404).header(header::CACHE_CONTROL, "max-age=30").body(Vec::new())
                }
            };
            match reponse {
                Ok(r) => repondeur.respond(r),
                Err(e) => log::error!("[Sion][matrix] réponse média invalide : {e}"),
            }
        });
    }

    /// Puts a media of the core into the folder of the local media server
    /// (`/matrix/<clé>`), once: file name and MIME type. Called from a thread
    /// of the server, outside any async runtime.
    pub fn deposer_media(cle: &str) -> Option<(String, &'static str)> {
        // Key produced by the core: 16 hexadecimal digits (encrypted media) or
        // `m` + base64url (unencrypted media). Neither `/` nor `.`: it becomes
        // a file name and must not leave the folder.
        let hexa = cle.len() == 16 && cle.bytes().all(|b| b.is_ascii_hexdigit());
        let en_clair = cle.len() <= 512
            && cle.starts_with('m')
            && cle.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !hexa && !en_clair {
            return None;
        }
        let nom = format!("sion_mx_{cle}");
        let chemin = crate::sion_media_dir().join(&nom);
        let _reader = crate::media_cache::retain_path(&chemin);
        if let Ok(mut fichier) = std::fs::File::open(&chemin) {
            use std::io::Read;
            let mut debut = [0u8; 16];
            let lus = fichier.read(&mut debut).ok()?;
            return Some((nom, sion_matrix::type_mime(&debut[..lus])));
        }
        let octets = tauri::async_runtime::block_on(coeur().ok()?.media(cle, false))
            .map_err(|e| log::debug!("[Sion][matrix] média {cle} indisponible : {e}"))
            .ok()?;
        // Decrypted: readable by this user only. Written next to it, then
        // renamed, so that a concurrent request never reads a half-written
        // file.
        let provisoire = crate::sion_media_dir().join(format!(".{nom}.{}", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let ecrit = options.open(&provisoire).and_then(|mut f| std::io::Write::write_all(&mut f, &octets));
        if let Err(e) = ecrit.and_then(|_| std::fs::rename(&provisoire, &chemin)) {
            log::warn!("[Sion][matrix] média {cle} non déposé : {e}");
            let _ = std::fs::remove_file(&provisoire);
            return None;
        }
        Some((nom, sion_matrix::type_mime(&octets)))
    }

    /// Local file of a media of the core, named by a `sion-media` URL or an
    /// `mxc://`: what the native video player and the meme board give to ffmpeg
    /// (never a URL). `None` when the source is neither. The file is written on
    /// a separate thread: the caller may be anywhere, including in an async
    /// runtime (where `block_on` would panic).
    pub fn fichier_media_matrix(source: &str) -> Option<Result<String, String>> {
        let cle_de = |url: &str| url.rsplit('/').next().unwrap_or("").split('?').next().unwrap_or("").to_owned();
        let cle = if source.starts_with(sion_matrix::PREFIXE_PAR_DEFAUT) || source.starts_with("http://sion-media.localhost/") {
            cle_de(source)
        } else if source.starts_with("mxc://") {
            cle_de(&coeur().ok()?.url_media(source)?)
        } else {
            return None;
        };
        let depose = std::thread::spawn(move || deposer_media(&cle)).join().ok().flatten();
        Some(
            depose
                .map(|(nom, _)| crate::sion_media_dir().join(nom).to_string_lossy().into_owned())
                .ok_or_else(|| format!("média Matrix indisponible : {source}")),
        )
    }

    /// Application killed (Android): departure from the call published BEFORE
    /// returning, since the process may vanish right after. Bounded to `delai`.
    pub fn quitter_voix_bloquant(delai: std::time::Duration) {
        if let Ok(coeur) = coeur() {
            let coeur = coeur.clone();
            let _ = tauri::async_runtime::block_on(async move {
                tokio::time::timeout(delai, coeur.quitter_voix()).await
            });
        }
    }

    /// Gives keys to the native voice engine; returns how many it accepted
    /// (none outside a call). The import waits for an engine lent elsewhere:
    /// outside the async runtime.
    pub async fn remettre_cles(cles: Vec<sion_matrix::CleMedia>) -> usize {
        tauri::async_runtime::spawn_blocking(move || {
            cles.into_iter().filter(|c| crate::voice_native::importer_cle_e2ee(&c.identite, i32::from(c.index), c.cle.clone())).count()
        })
        .await
        .unwrap_or(0)
    }

    pub fn coeur() -> Result<&'static Arc<CoeurMatrix>, String> {
        COEUR.get().ok_or_else(|| "moteur Matrix Rust inactif".to_string())
    }
}

pub use actif::{deposer_media, fichier_media_matrix, initialiser};

pub async fn vider_cache_medias() -> Result<(), String> {
    actif::coeur()?.vider_cache_medias().await.map_err(|e| e.to_string())
}

pub async fn entretenir_cache_medias() -> Result<(), String> {
    actif::coeur()?.entretenir_cache_medias().await.map_err(|e| e.to_string())
}
pub use actif::quitter_voix_bloquant;

/// `sion-media` protocol: the media of the messages.
pub fn enregistrer_protocole<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {

    builder.register_asynchronous_uri_scheme_protocol("sion-media", |_ctx, requete, repondeur| {
        actif::servir_media(requete, repondeur)
    })
}

pub mod commandes {
    use super::actif::coeur;

    #[tauri::command]
    pub fn matrix_etat() -> Result<serde_json::Value, String> {
        serde_json::to_value(coeur()?.etat_actuel()).map_err(|e| e.to_string())
    }

    #[tauri::command]
    pub async fn matrix_connecter(serveur: String, identifiant: String, mot_de_passe: String) -> Result<(), String> {
        coeur()?.connecter(&serveur, &identifiant, &mot_de_passe).await.map_err(|e| e.to_string())
    }

    /// Sign-in with the token read from the QR code of another device.
    #[tauri::command]
    pub async fn matrix_connecter_jeton(serveur: String, jeton: String) -> Result<(), String> {
        coeur()?.connecter_par_jeton(&serveur, &jeton).await.map_err(|e| e.to_string())
    }

    #[tauri::command]
    pub async fn matrix_reprendre() -> Result<bool, String> {
        coeur()?.reprendre().await.map_err(|e| e.to_string())
    }

    #[tauri::command]
    pub async fn matrix_deconnecter() -> Result<(), String> {
        coeur()?.deconnecter().await.map_err(|e| e.to_string())
    }

    #[tauri::command]
    pub fn matrix_salons() -> Result<serde_json::Value, String> {
        serde_json::to_value(coeur()?.salons_actuels()).map_err(|e| e.to_string())
    }

    /// Difference between the local clock and the server, in minutes (0 under 5
    /// min).
    #[tauri::command]
    pub fn matrix_ecart_horloge() -> Result<i64, String> {
        Ok(coeur()?.ecart_horloge_minutes())
    }

    /// Last version of all the threads (initial loading of the screen).
    #[tauri::command]
    pub fn matrix_fils() -> Result<serde_json::Value, String> {
        serde_json::to_value(coeur()?.fils_actuels()).map_err(|e| e.to_string())
    }

    /// Loads older messages of a room; returns whether some remain.
    #[tauri::command]
    pub async fn matrix_charger_historique(salon: String) -> Result<bool, String> {
        coeur()?.charger_historique(&salon).await.map_err(|e| e.to_string())
    }

    /// One message, even outside the loaded thread (preview of a pinned one).
    #[tauri::command]
    pub async fn matrix_message(salon: String, evenement: String) -> Result<serde_json::Value, String> {
        let m = coeur()?.message(&salon, &evenement).await.map_err(|e| e.to_string())?;
        serde_json::to_value(m).map_err(|e| e.to_string())
    }

    #[tauri::command]
    pub async fn matrix_epingles(salon: String) -> Result<serde_json::Value, String> {
        let resumes = coeur()?.epingles(&salon).await.map_err(|e| e.to_string())?;
        serde_json::to_value(resumes).map_err(|e| e.to_string())
    }

    // --- Sending: each command returns the server identifier of the event ---

    fn erreur(e: sion_matrix::Erreur) -> String {
        e.to_string()
    }

    #[tauri::command]
    pub async fn matrix_envoyer_texte(salon: String, corps: String, transaction: Option<String>) -> Result<String, String> {
        coeur()?.envoyer_texte_transaction(&salon, &corps, transaction.as_deref()).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_repondre(salon: String, cible: String, corps: String, transaction: Option<String>) -> Result<String, String> {
        coeur()?.repondre_transaction(&salon, &cible, &corps, transaction.as_deref()).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_editer(salon: String, cible: String, texte: String) -> Result<String, String> {
        coeur()?.editer(&salon, &cible, &texte).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_supprimer(salon: String, cible: String) -> Result<(), String> {
        coeur()?.supprimer(&salon, &cible).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_reagir(salon: String, cible: String, cle: String) -> Result<String, String> {
        coeur()?.reagir(&salon, &cible, &cle).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_poker(salon: String) -> Result<String, String> {
        coeur()?.poker(&salon).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_creer_sondage(
        salon: String,
        question: String,
        options: Vec<String>,
        secret: bool,
        max: u32,
        fin: Option<i64>,
    ) -> Result<String, String> {
        coeur()?.creer_sondage(&salon, &question, &options, secret, max, fin).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_voter(salon: String, sondage: String, reponses: Vec<String>) -> Result<String, String> {
        coeur()?.voter(&salon, &sondage, &reponses).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_clore_sondage(salon: String, sondage: String) -> Result<String, String> {
        coeur()?.clore_sondage(&salon, &sondage).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_epingler(salon: String, cible: String) -> Result<(), String> {
        coeur()?.epingler(&salon, &cible).await.map_err(erreur)
    }

    /// File left by `stage_media` (see `lire_depot`).
    #[tauri::command]
    #[allow(clippy::too_many_arguments)]
    pub async fn matrix_envoyer_fichier(
        salon: String,
        chemin: String,
        nom: String,
        mime: String,
        largeur: Option<u32>,
        hauteur: Option<u32>,
        duree_ms: Option<u64>,
        legende: Option<String>,
        miniature_chemin: Option<String>,
    ) -> Result<String, String> {
        let octets = lire_depot(&chemin)?;
        let miniature = { let _ = miniature_chemin; None };
        let infos = sion_matrix::InfosMedia { largeur, hauteur, duree_ms, legende, miniature };
        coeur()?.envoyer_fichier(&salon, octets, &nom, &mime, infos).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_envoyer_image_url(salon: String, url: String) -> Result<String, String> {
        coeur()?.envoyer_image_url(&salon, &url).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_taille_max_envoi() -> Result<u64, String> {
        coeur()?.taille_max_envoi().await.map_err(erreur)
    }
    // ── Membres, salons, compte, administration (T4) ─────────────────────────

    fn json<T: serde::Serialize>(r: Result<T, sion_matrix::Erreur>) -> Result<serde_json::Value, String> {
        serde_json::to_value(r.map_err(erreur)?).map_err(|e| e.to_string())
    }

    /// Bytes of a file left by `stage_media`, deleted once read. It must be
    /// INSIDE the media folder: otherwise the command would read any file of
    /// the disk.
    fn lire_depot(chemin: &str) -> Result<Vec<u8>, String> {
        let dossier = crate::sion_media_dir().canonicalize().map_err(|e| format!("dossier média : {e}"))?;
        let fichier = std::path::PathBuf::from(chemin).canonicalize().map_err(|e| format!("fichier introuvable : {e}"))?;
        if !fichier.starts_with(&dossier) {
            return Err("chemin hors du dossier média".into());
        }
        let octets = std::fs::read(&fichier).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&fichier);
        Ok(octets)
    }

    #[tauri::command]
    pub async fn matrix_details_salon(salon: String, membres_complets: Option<bool>) -> Result<serde_json::Value, String> {
        if membres_complets.unwrap_or(false) { json(coeur()?.details_salon_complet(&salon).await) }
        else { json(coeur()?.details_salon(&salon).await) }
    }

    #[tauri::command]
    pub async fn matrix_rechercher_utilisateurs(terme: String) -> Result<serde_json::Value, String> {
        json(coeur()?.rechercher_utilisateurs(&terme).await)
    }

    #[tauri::command]
    pub async fn matrix_admins_serveur() -> Result<Vec<String>, String> {
        coeur()?.admins_serveur().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_nom_utilisateur(utilisateur: String) -> Result<Option<String>, String> {
        coeur()?.nom_utilisateur(&utilisateur).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_avatar_utilisateur(utilisateur: String) -> Result<Option<String>, String> {
        coeur()?.avatar_utilisateur(&utilisateur).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_appareils() -> Result<serde_json::Value, String> {
        json(coeur()?.appareils().await)
    }

    #[tauri::command]
    pub async fn matrix_inviter(salon: String, utilisateur: String) -> Result<(), String> {
        coeur()?.inviter(&salon, &utilisateur).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_expulser(salon: String, utilisateur: String, raison: Option<String>) -> Result<(), String> {
        coeur()?.expulser(&salon, &utilisateur, raison.as_deref()).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_bannir(salon: String, utilisateur: String, raison: Option<String>) -> Result<(), String> {
        coeur()?.bannir(&salon, &utilisateur, raison.as_deref()).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_debannir(salon: String, utilisateur: String) -> Result<(), String> {
        coeur()?.debannir(&salon, &utilisateur).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_changer_niveau(salon: String, utilisateur: String, niveau: i64) -> Result<(), String> {
        coeur()?.changer_niveau(&salon, &utilisateur, niveau).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_rejoindre(salon: String) -> Result<(), String> {
        coeur()?.rejoindre(&salon).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_quitter(salon: String) -> Result<(), String> {
        coeur()?.quitter(&salon).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_renommer_salon(salon: String, nom: String) -> Result<(), String> {
        coeur()?.renommer_salon(&salon, &nom).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_changer_sujet(salon: String, sujet: String) -> Result<(), String> {
        coeur()?.changer_sujet(&salon, &sujet).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_changer_avatar_salon(salon: String, chemin: String, mime: String) -> Result<(), String> {
        coeur()?.changer_avatar_salon(&salon, lire_depot(&chemin)?, &mime).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_changer_regle_acces(salon: String, publique: bool) -> Result<(), String> {
        coeur()?.changer_regle_acces(&salon, publique).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_creer_espace(nom: String, sujet: String, publique: bool) -> Result<String, String> {
        coeur()?.creer_espace(&nom, &sujet, publique).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_rejoindre_espace(adresse: String, via: Vec<String>) -> Result<String, String> {
        coeur()?.rejoindre_espace(&adresse, via).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_rejoindre_avec_via(adresse: String, via: Vec<String>) -> Result<String, String> {
        coeur()?.rejoindre_avec_via(&adresse, via).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_hierarchie_espace(espace: String, suivant: Option<String>) -> Result<serde_json::Value, String> {
        coeur()?.hierarchie_espace(&espace, suivant.as_deref()).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_creer_salon(nom: String, vocal: bool, publique: bool, chiffre: bool, espace: Option<String>, bibliotheque: Option<bool>) -> Result<String, String> {
        coeur()?.creer_salon_dans(&nom, vocal, publique, chiffre, espace.as_deref(), bibliotheque.unwrap_or(false)).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_mp_avec(utilisateur: String) -> Result<String, String> {
        coeur()?.mp_avec(&utilisateur).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_changer_nom(nom: String) -> Result<(), String> {
        coeur()?.changer_nom(&nom).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_changer_avatar(chemin: String, mime: String) -> Result<Option<String>, String> {
        coeur()?.changer_avatar(lire_depot(&chemin)?, &mime).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_changer_mot_de_passe(ancien: String, nouveau: String) -> Result<(), String> {
        coeur()?.changer_mot_de_passe(&ancien, &nouveau).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_supprimer_appareil(appareil: String, mot_de_passe: String) -> Result<(), String> {
        coeur()?.supprimer_appareil(&appareil, &mot_de_passe).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_est_suspendu() -> Result<bool, String> {
        coeur()?.est_suspendu().await.map_err(erreur)
    }

    /// Adds an account to a room through the bot: invitation first when the room
    /// is not public, membership checked (`CoeurMatrix::forcer_entree`).
    #[tauri::command]
    pub async fn matrix_forcer_entree(cible: String, salon: String) -> Result<(), String> {
        coeur()?.forcer_entree(&cible, &salon).await.map_err(erreur)
    }

    /// Tells an approved account in its private conversation.
    #[tauri::command]
    pub async fn matrix_annoncer_validation(cible: String, texte: String) -> Result<(), String> {
        coeur()?.annoncer_validation(&cible, &texte).await.map_err(erreur)
    }

    /// Public directory of a server (this one without `serveur`).
    #[tauri::command]
    pub async fn matrix_annuaire_public(serveur: Option<String>, terme: Option<String>) -> Result<serde_json::Value, String> {
        coeur()?.annuaire_public(serveur.as_deref(), terme.as_deref()).await.map_err(erreur)
    }

    /// Join rule of a room or space, without joining it.
    #[tauri::command]
    pub async fn matrix_apercu_acces(adresse: String, via: Vec<String>) -> Result<serde_json::Value, String> {
        let apercu = coeur()?.apercu_acces(&adresse, via).await.map_err(erreur)?;
        serde_json::to_value(apercu).map_err(|e| e.to_string())
    }

    /// Asks to join (`knock`).
    #[tauri::command]
    pub async fn matrix_demander_acces(adresse: String, via: Vec<String>) -> Result<String, String> {
        coeur()?.demander_acces(&adresse, via, None).await.map_err(erreur)
    }

    // --- Between members: typing, "seen by", reports, ignored accounts, banner
    // ---

    #[tauri::command]
    pub async fn matrix_ecrire(salon: String, actif: bool) -> Result<(), String> {
        coeur()?.ecrire(&salon, actif).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_enregistrer_pusher(passerelle: String, cle: String, app_id: String, appareil: String) -> Result<(), String> {
        coeur()?.enregistrer_pusher(&passerelle, &cle, &app_id, &appareil).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_retirer_pusher(cle: String, app_id: String) -> Result<(), String> {
        coeur()?.retirer_pusher(&cle, &app_id).await.map_err(erreur)
    }

    #[tauri::command]
    pub fn matrix_lectures() -> Result<serde_json::Value, String> {
        serde_json::to_value(coeur()?.lectures_actuelles()).map_err(|e| e.to_string())
    }

    #[tauri::command]
    pub async fn matrix_signaler(salon: String, evenement: String, raison: Option<String>) -> Result<(), String> {
        coeur()?.signaler(&salon, &evenement, raison).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_ignorer(utilisateur: String) -> Result<(), String> {
        coeur()?.ignorer(&utilisateur).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_ne_plus_ignorer(utilisateur: String) -> Result<(), String> {
        coeur()?.ne_plus_ignorer(&utilisateur).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_ignores() -> Result<Vec<String>, String> {
        coeur()?.ignores().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_banniere(utilisateur: String) -> Result<Option<String>, String> {
        coeur()?.banniere(&utilisateur).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_salons_en_commun(utilisateur: String) -> Result<Vec<String>, String> {
        coeur()?.salons_en_commun(&utilisateur).await.map_err(erreur)
    }

    /// Without `chemin`: the banner is removed.
    #[tauri::command]
    pub async fn matrix_changer_banniere(chemin: Option<String>, mime: Option<String>) -> Result<Option<String>, String> {
        let image = match chemin {
            Some(c) => Some((lire_depot(&c)?, mime.unwrap_or_else(|| "image/png".into()))),
            None => None,
        };
        coeur()?.changer_banniere(image).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_supprimer_compte(mot_de_passe: String, effacer: bool) -> Result<(), String> {
        coeur()?.supprimer_compte(&mot_de_passe, effacer).await.map_err(erreur)
    }

    /// Sign-in screen: what the server offers to sign in and to create an
    /// account (same reading as on the computer, `entree.rs`).
    #[tauri::command]
    pub async fn matrix_sonder_entrees(serveur: String) -> Result<serde_json::Value, String> {
        serde_json::to_value(sion_matrix::CoeurMatrix::sonder_entrees(&serveur).await).map_err(|e| e.to_string())
    }

    /// Is the identifier still free? Asked while typing.
    #[tauri::command]
    pub async fn matrix_verifier_nom(serveur: String, nom: String) -> Result<serde_json::Value, String> {
        serde_json::to_value(sion_matrix::CoeurMatrix::verifier_nom(&serveur, &nom).await).map_err(|e| e.to_string())
    }

    /// Password rules of the server of the session.
    #[tauri::command]
    pub async fn matrix_politique_mot_de_passe() -> Result<serde_json::Value, String> {
        serde_json::to_value(coeur()?.politique_mot_de_passe().await).map_err(|e| e.to_string())
    }

    /// Comes in through the page of the server (no `fournisseur`, and `oauth`)
    /// or of a provider. The address to open arrives through `matrix-entree`.
    #[tauri::command]
    pub async fn matrix_entrer_par_navigateur(serveur: String, oauth: bool, fournisseur: Option<String>, creer: bool) -> Result<(), String> {
        let entree = if oauth {
            sion_matrix::EntreeNavigateur::Serveur { creer }
        } else {
            sion_matrix::EntreeNavigateur::Fournisseur { id: fournisseur, creer }
        };
        coeur()?.entrer_par_navigateur(&serveur, entree, sion_matrix::Retour::Application).await.map_err(erreur)
    }

    /// Link `fr.sionchat.join.sion:/retour?…` returned by the browser.
    #[tauri::command]
    pub fn matrix_retour_navigateur(lien: String) -> Result<bool, String> {
        Ok(coeur()?.recevoir_retour(&lien))
    }

    #[tauri::command]
    pub fn matrix_annuler_entree() -> Result<(), String> {
        coeur()?.annuler_entree();
        Ok(())
    }

    /// Signs in the computer whose QR code has just been scanned. The steps
    /// (code to copy, page to accept) arrive through `matrix-autorisation`.
    #[tauri::command]
    pub async fn matrix_autoriser_par_qr(octets: Vec<u8>) -> Result<(), String> {
        coeur()?.autoriser_par_qr(&octets).await.map_err(erreur)
    }

    #[tauri::command]
    pub fn matrix_annuler_autorisation() -> Result<(), String> {
        coeur()?.annuler_autorisation();
        Ok(())
    }

    #[tauri::command]
    pub fn matrix_renvoyer_courriel() -> Result<(), String> {
        coeur()?.renvoyer_courriel();
        Ok(())
    }

    /// Page of the server where this account is managed; `None` when it has a
    /// password in Sion.
    #[tauri::command]
    pub async fn matrix_page_compte(action: String, appareil: Option<String>) -> Result<Option<String>, String> {
        let action = match (action.as_str(), appareil) {
            ("supprimerAppareil", Some(id)) => sion_matrix::ActionCompte::SupprimerAppareil(id),
            ("supprimerCompte", _) => sion_matrix::ActionCompte::SupprimerCompte,
            _ => sion_matrix::ActionCompte::Profil,
        };
        coeur()?.page_compte(action).await.map_err(erreur)
    }

    /// Is the token still valid? `None`: cannot be checked here, the
    /// registration will decide.
    #[tauri::command]
    pub async fn matrix_jeton_inscription_valide(serveur: String, jeton: String) -> Result<Option<bool>, String> {
        Ok(sion_matrix::CoeurMatrix::jeton_inscription_valide(&serveur, &jeton).await.ok())
    }

    /// Invitation to create an account, read from a link (Sion page, `sion:`,
    /// QR code).
    #[tauri::command]
    pub fn matrix_lire_invitation(texte: String) -> Option<sion_matrix::Invitation> {
        sion_matrix::lire_invitation(&texte)
    }

    /// Link of the Sion page for an invitation created by an administrator.
    #[tauri::command]
    pub fn matrix_lien_invitation(invitation: sion_matrix::Invitation) -> Result<String, String> {
        if !sion_matrix::jeton_valide(&invitation.jeton) {
            return Err("token d'inscription invalide".into());
        }
        Ok(invitation.lien())
    }

    /// Invitation requests of the joined request rooms, and administrator
    /// contacts published by the server (empty when unreadable).
    #[tauri::command]
    pub async fn matrix_demandes_invitation() -> Result<serde_json::Value, String> {
        let coeur = coeur()?;
        let (demandes, contacts) = tokio::join!(coeur.demandes_invitation(), coeur.contacts_admin_serveur());
        let contacts = contacts.unwrap_or_else(|e| {
            log::warn!("[Sion][invitation] contacts du serveur illisibles : {e}");
            Vec::new()
        });
        Ok(serde_json::json!({ "requests": demandes.map_err(erreur)?, "contacts": contacts }))
    }

    /// Invitation request from a member to the administrators of their server.
    #[tauri::command]
    pub async fn matrix_demander_invitation(
        corps: String,
        nom_salon: String,
        espace: Option<String>,
        espace_nom: Option<String>,
        note: Option<String>,
    ) -> Result<serde_json::Value, String> {
        let (salon, evenement) = coeur()?
            .demander_invitation(&corps, &nom_salon, espace.as_deref(), espace_nom.as_deref(), note.as_deref())
            .await
            .map_err(erreur)?;
        log::info!("[Sion][invitation] demande envoyée aux admins du serveur");
        Ok(serde_json::json!({ "room": salon, "event": evenement }))
    }

    /// Answer of an administrator: the created link, or a refusal (no `lien`).
    #[tauri::command]
    pub async fn matrix_repondre_demande(
        salon: String,
        demande: String,
        corps: String,
        lien: Option<String>,
        expire: Option<i64>,
        note: Option<String>,
    ) -> Result<String, String> {
        let refus = lien.is_none();
        let evenement = coeur()?
            .repondre_demande(&salon, &demande, &corps, lien.as_deref(), expire, note.as_deref())
            .await
            .map_err(erreur)?;
        log::info!("[Sion][invitation] demande {} : {salon}", if refus { "refusée" } else { "lien envoyé" });
        Ok(evenement)
    }

    #[tauri::command]
    pub async fn matrix_inscrire(
        serveur: String,
        identifiant: String,
        mot_de_passe: String,
        jeton: Option<String>,
        courriel: Option<String>,
        conditions: bool,
    ) -> Result<(), String> {
        let demande = sion_matrix::DemandeInscription { identifiant, mot_de_passe, jeton, courriel, conditions_acceptees: conditions };
        coeur()?.inscrire(&serveur, demande).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_requete_admin(methode: String, chemin: String, corps: Option<serde_json::Value>, authentifiee: bool) -> Result<serde_json::Value, String> {
        json(coeur()?.requete_admin(&methode, &chemin, corps, authentifiee).await)
    }

    #[tauri::command]
    pub async fn matrix_salon_admin() -> Result<Option<String>, String> {
        coeur()?.salon_admin().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_commande_admin(commande: String) -> Result<String, String> {
        coeur()?.commande_admin(&commande).await.map_err(erreur)
    }
    // --- Encryption and trust ---

    #[tauri::command]
    pub fn matrix_verification() -> Result<serde_json::Value, String> {
        serde_json::to_value(coeur()?.verification_actuelle()).map_err(|e| e.to_string())
    }

    #[tauri::command]
    pub async fn matrix_demarrer_verification() -> Result<(), String> {
        coeur()?.demarrer_verification().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_confirmer_emojis() -> Result<(), String> {
        coeur()?.confirmer_emojis().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_verification_emojis() -> Result<(), String> {
        coeur()?.verification_emojis().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_verification_scanner(octets: Vec<u8>) -> Result<(), String> {
        coeur()?.verification_scanner(&octets).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_verification_confirmer_qr() -> Result<(), String> {
        coeur()?.verification_confirmer_qr().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_refuser_emojis() -> Result<(), String> {
        coeur()?.refuser_emojis().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_annuler_verification() -> Result<(), String> {
        coeur()?.annuler_verification().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_appareil_verifie() -> Result<bool, String> {
        coeur()?.appareil_verifie().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_restaurer_par_cle(cle: String) -> Result<usize, String> {
        coeur()?.restaurer_par_cle(&cle).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_restaurer_automatiquement() -> Result<usize, String> {
        coeur()?.restaurer_automatiquement().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_a_besoin_amorcage() -> Result<bool, String> {
        coeur()?.a_besoin_amorcage().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_amorcer(mot_de_passe: Option<String>) -> Result<String, String> {
        coeur()?.amorcer(mot_de_passe.as_deref()).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_nouvelle_cle_recuperation() -> Result<String, String> {
        coeur()?.nouvelle_cle_recuperation().await.map_err(erreur)
    }
    // --- Functions specific to Sion ---

    /// Metadata of a reference voice when adding a sound.
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct VoixJs {
        ref_text: Option<String>,
        avatar: Option<String>,
    }

    /// Voice fields in an edit: absent = unchanged, `null` = cleared.
    #[derive(serde::Deserialize, Default)]
    #[serde(rename_all = "camelCase")]
    pub struct ChangementsVoix {
        #[serde(default, deserialize_with = "present")]
        ref_text: Option<Option<String>>,
        #[serde(default, deserialize_with = "present")]
        avatar: Option<Option<String>>,
    }

    impl ChangementsVoix {
        fn ref_text(&self) -> sion_matrix::ChampVoix {
            self.ref_text.clone()
        }
        fn avatar(&self) -> sion_matrix::ChampVoix {
            self.avatar.clone()
        }
    }

    /// A key that is present (even `null`) gives `Some(..)`.
    fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
        Ok(Some(serde::Deserialize::deserialize(d)?))
    }

    #[tauri::command]
    pub async fn matrix_salon_soundboard() -> Result<Option<String>, String> {
        coeur()?.salon_soundboard().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_sons(salon: Option<String>) -> Result<serde_json::Value, String> {
        json(coeur()?.sons_dans(salon.as_deref()).await)
    }

    #[tauri::command]
    pub async fn matrix_memes(salon: Option<String>) -> Result<serde_json::Value, String> {
        json(coeur()?.memes_dans(salon.as_deref()).await)
    }

    #[tauri::command]
    #[allow(clippy::too_many_arguments)]
    pub async fn matrix_ajouter_son(salon: Option<String>, chemin: String, nom_fichier: String, mime: String, duree: Option<i64>, label: String, categorie: String, emoji: Option<String>, gain: f64, voix: Option<VoixJs>, modele: Option<String>) -> Result<serde_json::Value, String> {
        let voix = voix.map(|v| sion_matrix::Voix { ref_text: v.ref_text, avatar: v.avatar });
        json(coeur()?.ajouter_son_dans(salon.as_deref(), lire_depot(&chemin)?, &nom_fichier, &mime, duree, &label, &categorie, emoji.as_deref(), gain, voix, modele.as_deref()).await)
    }

    #[tauri::command]
    pub async fn matrix_modifier_son(salon: Option<String>, event_id: String, label: String, categorie: String, emoji: Option<String>, gain: f64, changements: ChangementsVoix) -> Result<(), String> {
        coeur()?.modifier_son_dans(salon.as_deref(), &event_id, &label, &categorie, emoji.as_deref(), gain, changements.ref_text(), changements.avatar()).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_modifier_meme(salon: Option<String>, event_id: String, label: String, emoji: Option<String>, categorie: Option<String>) -> Result<(), String> {
        coeur()?.modifier_meme_dans(salon.as_deref(), &event_id, &label, emoji.as_deref(), categorie.as_deref()).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_supprimer_du_soundboard(salon: Option<String>, event_id: String) -> Result<(), String> {
        coeur()?.supprimer_du_soundboard_dans(salon.as_deref(), &event_id).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_envoyer_evenement(salon: String, type_evenement: String, contenu: serde_json::Value) -> Result<String, String> {
        coeur()?.envoyer_evenement(&salon, &type_evenement, contenu).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_envoyer_etat(salon: String, type_evenement: String, cle: String, contenu: serde_json::Value) -> Result<(), String> {
        coeur()?.envoyer_etat(&salon, &type_evenement, &cle, contenu).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_etats(salon: String, type_evenement: String) -> Result<serde_json::Value, String> {
        json(coeur()?.etats(&salon, &type_evenement).await)
    }

    #[tauri::command]
    pub async fn matrix_versions_salon(salon: String) -> Result<serde_json::Value, String> {
        json(coeur()?.versions_salon(&salon).await)
    }

    #[tauri::command]
    pub async fn matrix_publier_version(version: String, os: String, ts: i64) -> Result<usize, String> {
        coeur()?.publier_version(&version, &os, ts).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_ouvrir_droit_version() -> Result<usize, String> {
        coeur()?.ouvrir_droit_version().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_rafraichir_nom_appareil(nom: String) -> Result<bool, String> {
        coeur()?.rafraichir_nom_appareil(&nom).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_historique_filtre(salon: String, types: Vec<String>) -> Result<serde_json::Value, String> {
        json(coeur()?.historique_filtre(&salon, &types).await)
    }

    #[tauri::command]
    pub fn matrix_url_media(mxc: String) -> Result<Option<String>, String> {
        Ok(coeur()?.url_media(&mxc))
    }

    #[tauri::command]
    pub async fn matrix_definir_regle_push(portee: String, genre: String, regle: String, corps: serde_json::Value) -> Result<(), String> {
        coeur()?.definir_regle_push(&portee, &genre, &regle, corps).await.map_err(erreur)
    }

    // --- Voice ---

    /// Joins the call of a room: address and token of the media server,
    /// encrypted room or not, our identity. The keys follow through the relay.
    #[tauri::command]
    pub async fn matrix_rejoindre_voix(salon: String) -> Result<serde_json::Value, String> {
        json(coeur()?.rejoindre_voix(&salon).await)
    }

    #[tauri::command]
    pub async fn matrix_quitter_voix() -> Result<(), String> {
        coeur()?.quitter_voix().await;
        Ok(())
    }

    #[tauri::command]
    pub async fn matrix_etat_voix(muet: bool, sourd: bool) -> Result<bool, String> {
        Ok(coeur()?.etat_voix(muet, sourd).await)
    }

    #[tauri::command]
    pub async fn matrix_republier_voix() -> Result<bool, String> {
        Ok(coeur()?.republier_voix().await)
    }

    /// All the known keys of the call, for the voice engine that has just
    /// connected (those that arrived before it were refused).
    #[tauri::command]
    pub async fn matrix_rejouer_cles_voix() -> Result<usize, String> {
        let cles = coeur()?.cles_voix_connues().await;
        Ok(super::actif::remettre_cles(cles).await)
    }
}
