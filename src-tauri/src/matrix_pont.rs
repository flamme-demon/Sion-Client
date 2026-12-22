//! Pont Tauri du cœur Matrix en Rust (`sion-matrix`).
//!
//! Compilé avec la feature `moteur-matrix-rust` (par défaut sur ordinateur) :
//! le cœur Rust est le moteur Matrix depuis la 2.0.0-beta.2, l'ancien moteur
//! JS ne revient qu'avec `SION_MATRIX_MOTEUR=js` (voir
//! `docs/plan-matrix-rust-sdk.md`). Sans la feature (Android), les commandes
//! existent mais répondent « moteur JS », pour que l'interface n'ait qu'un
//! seul code.

/// Moteur Matrix de ce lancement : « rust » ou « js ».
#[tauri::command]
pub fn matrix_moteur() -> &'static str {
    actif::moteur()
}

#[cfg(feature = "moteur-matrix-rust")]
mod actif {
    use std::sync::{Arc, OnceLock};

    use sion_matrix::{CoeurMatrix, Coffre};
    use tauri::http::{header, Request, Response};
    use tauri::{AppHandle, Emitter, Manager, Runtime, UriSchemeResponder};
    use tokio::sync::broadcast::error::RecvError;

    static COEUR: OnceLock<Arc<CoeurMatrix>> = OnceLock::new();

    /// Le cœur Rust par défaut (2.0.0-beta.2) ; `SION_MATRIX_MOTEUR=js`
    /// relance l'ancien moteur, en secours ; `=rust-apercu` l'écran de
    /// diagnostic du cœur.
    pub fn moteur() -> &'static str {
        match std::env::var("SION_MATRIX_MOTEUR").as_deref() {
            Ok("js") => "js",
            Ok("rust-apercu") => "rust-apercu",
            _ => "rust",
        }
    }

    /// Coffre du système, sur une entrée DISTINCTE de la session JS : les deux
    /// moteurs sont deux appareils différents et ne partagent rien.
    struct CoffreSysteme;



    /// Android : pas de coffre système, les secrets restent dans le fichier
    /// de session — comme la session JS.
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
        if moteur() == "js" {
            return;
        }
        // `SION_MATRIX_DOSSIER` : un cœur isolé pour les essais (autre compte,
        // migration) sans toucher à la session de l'utilisateur — secrets
        // gardés dans le fichier de session (coffre qui refuse), pas dans le
        // trousseau partagé.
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
        // Le téléphone a une caméra : il sait scanner le QR de vérification.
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

        // Relais de l'état de connexion et de la liste des salons vers la
        // webview. Le cœur ne republie la liste que si elle a changé.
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
        // Page à ouvrir ou e-mail à confirmer pendant une entrée.
        let app_entree = app.clone();
        tauri::async_runtime::spawn(async move {
            while entree.changed().await.is_ok() {
                let suivi = entree.borrow_and_update().clone();
                let _ = app_entree.emit("matrix-entree", &suivi);
            }
        });
        // Ordinateur qu'on connecte en scannant son QR code.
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
        // Événements `com.sion.*` (transcriptions, éjection vocale) (T6).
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
        // Clés des médias de l'appel (étape 3) : du cœur au moteur vocal
        // natif, directement — elles ne passent plus par la webview.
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
        // « En train d'écrire » et « vu par » : perdre une frappe en route
        // est sans gravité (la suivante arrive dans les 3 s) ; en retard sur
        // les lectures, on les renvoie toutes.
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
        // Étapes de la vérification par emojis (T5).
        let app_verification = app.clone();
        tauri::async_runtime::spawn(async move {
            while verification.changed().await.is_ok() {
                let etat = verification.borrow_and_update().clone();
                let _ = app_verification.emit("matrix-verification", &etat);
            }
        });
        // Fil d'un salon, à chaque changement. En retard sur le cœur : on
        // renvoie tous les fils plutôt que d'en perdre un.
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

    /// Préfixe sous lequel la webview voit le protocole `sion-media` : Tauri
    /// le sert en `http://<protocole>.localhost/` sous Android.
    const PREFIXE_MEDIAS: &str = "http://sion-media.localhost/";

    /// `sion-media://localhost/<clé>[?vignette=1]` : un média de message,
    /// téléchargé — et déchiffré — par le cœur. La clé désigne une source
    /// fixe : la réponse ne change jamais, le navigateur peut la garder.
    pub fn servir_media(requete: Request<Vec<u8>>, repondeur: UriSchemeResponder) {
        let cle = requete.uri().path().trim_start_matches('/').to_owned();
        // Original, vignette du fil (`?vignette=1`) ou avatar (`?avatar=1`).
        let format = sion_matrix::FormatMedia::depuis_requete(requete.uri().query());
        let original = format == sion_matrix::FormatMedia::Original;
        // Requête par plage (lecteur vidéo : avancer, reculer, aperçu, index
        // en fin de MP4). Servie depuis le fichier déchiffré une fois : sans
        // elle, chaque demande renvoyait la vidéo entière et le lecteur ne
        // savait pas se déplacer (29/09, téléphone).
        let plage = requete
            .headers()
            .get(header::RANGE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        // Android : le WebView applique LUI-MÊME la plage à la réponse
        // interceptée — il saute dans le flux jusqu'au début demandé, puis
        // lit jusqu'à la fin, en gardant notre statut. On lui donne donc le
        // fichier ENTIER avec un 206 « du début demandé à la fin » (un morceau
        // déjà découpé l'était deux fois ; un 200 faisait planter les sauts).
        let plage = plage.filter(|_| original);
        tauri::async_runtime::spawn(async move {
            let contenu = match coeur() {
                Ok(coeur) => coeur.media_format(&cle, format).await.map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            let reponse = Response::builder().header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
            // L'original accepte les plages (voir plus haut).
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
                    // Le cœur journalise le premier échec et le garde 30 s ;
                    // les autres images du même avatar n'ajoutent aucun appel.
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

    /// Dépose un média du cœur dans le dossier du serveur média local
    /// (`/matrix/<clé>`), une fois : nom du fichier et type MIME. Appelé depuis
    /// un fil du serveur, hors de tout runtime async.
    pub fn deposer_media(cle: &str) -> Option<(String, &'static str)> {
        // Clé produite par le cœur : 16 chiffres hexadécimaux (média chiffré)
        // ou `m` + base64url (média en clair). Ni `/` ni `.` : elle devient un
        // nom de fichier et ne doit pas sortir du dossier.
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
        // Déchiffré : lisible par ce seul utilisateur. Écrit à côté puis
        // renommé, pour qu'une requête concurrente ne lise jamais un fichier
        // à moitié écrit.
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

    /// Fichier local d'un média du cœur, désigné par une URL `sion-media` ou
    /// un `mxc://` : ce que le lecteur vidéo natif et la memeboard donnent à
    /// ffmpeg (jamais une URL). `None` si la source n'est ni l'un ni l'autre.
    /// Le dépôt se fait sur un fil à part : l'appelant peut être n'importe où,
    /// y compris dans un runtime async (où `block_on` paniquerait).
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

    /// Appli tuée (Android) : départ de l'appel publié AVANT de rendre la
    /// main — le processus peut disparaître juste après. Borné à `delai`.
    pub fn quitter_voix_bloquant(delai: std::time::Duration) {
        if let Ok(coeur) = coeur() {
            let coeur = coeur.clone();
            let _ = tauri::async_runtime::block_on(async move {
                tokio::time::timeout(delai, coeur.quitter_voix()).await
            });
        }
    }

    /// Remet des clés au moteur vocal natif ; renvoie combien il en a
    /// acceptées (aucune hors appel). L'import attend un moteur prêté
    /// ailleurs : hors du runtime async.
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

#[cfg(not(feature = "moteur-matrix-rust"))]
mod actif {
    pub fn moteur() -> &'static str {
        "js"
    }

    pub fn deposer_media(_cle: &str) -> Option<(String, &'static str)> {
        None
    }

    pub fn fichier_media_matrix(_source: &str) -> Option<Result<String, String>> {
        None
    }

    pub fn initialiser<R: tauri::Runtime>(_app: &tauri::AppHandle<R>) {
        if std::env::var("SION_MATRIX_MOTEUR").is_ok_and(|m| m.starts_with("rust")) {
            log::warn!("[Sion][matrix] SION_MATRIX_MOTEUR=rust ignoré : Sion compilé sans la feature moteur-matrix-rust");
        }
    }

    pub fn quitter_voix_bloquant(_delai: std::time::Duration) {}
}

pub use actif::{deposer_media, fichier_media_matrix, initialiser};

pub async fn vider_cache_medias() -> Result<(), String> {
    #[cfg(feature = "moteur-matrix-rust")]
    if actif::moteur() == "rust" {
        actif::coeur()?.vider_cache_medias().await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub async fn entretenir_cache_medias() -> Result<(), String> {
    #[cfg(feature = "moteur-matrix-rust")]
    if actif::moteur() == "rust" {
        actif::coeur()?.entretenir_cache_medias().await.map_err(|e| e.to_string())?;
    }
    Ok(())
}
pub use actif::quitter_voix_bloquant;

/// Protocole `sion-media` (médias des messages du moteur Rust). Sans la
/// feature, il n'existe pas : le moteur JS n'en produit aucune URL.
pub fn enregistrer_protocole<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    #[cfg(feature = "moteur-matrix-rust")]
    let builder = builder.register_asynchronous_uri_scheme_protocol("sion-media", |_ctx, requete, repondeur| {
        actif::servir_media(requete, repondeur)
    });
    builder
}

#[cfg(feature = "moteur-matrix-rust")]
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

    /// Connexion par le jeton lu dans le QR code d'un autre appareil.
    #[tauri::command]
    pub async fn matrix_connecter_jeton(serveur: String, jeton: String) -> Result<(), String> {
        coeur()?.connecter_par_jeton(&serveur, &jeton).await.map_err(|e| e.to_string())
    }

    /// Jeton de connexion pour un autre appareil (QR code), après
    /// confirmation du mot de passe.
    #[tauri::command]
    pub async fn matrix_jeton_connexion(mot_de_passe: String) -> Result<serde_json::Value, String> {
        let (jeton, expire_ms) = coeur()?.jeton_connexion(&mot_de_passe).await.map_err(erreur)?;
        Ok(serde_json::json!({ "jeton": jeton, "expireMs": expire_ms }))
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

    /// Écart de l'horloge locale avec le serveur, en minutes (0 sous 5 min).
    #[tauri::command]
    pub fn matrix_ecart_horloge() -> Result<i64, String> {
        Ok(coeur()?.ecart_horloge_minutes())
    }

    /// Dernière version de tous les fils (chargement initial de l'écran).
    #[tauri::command]
    pub fn matrix_fils() -> Result<serde_json::Value, String> {
        serde_json::to_value(coeur()?.fils_actuels()).map_err(|e| e.to_string())
    }

    /// Remonte l'historique d'un salon ; renvoie « il en reste ».
    #[tauri::command]
    pub async fn matrix_charger_historique(salon: String) -> Result<bool, String> {
        coeur()?.charger_historique(&salon).await.map_err(|e| e.to_string())
    }

    #[tauri::command]
    pub async fn matrix_marquer_lu(salon: String) -> Result<(), String> {
        coeur()?.marquer_lu(&salon).await.map_err(|e| e.to_string())
    }

    /// Résumés des épinglés d'un salon (`getPinnedSummaries`).
    /// Un message précis, même hors du fil chargé (aperçu d'un épinglé).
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

    // ── Envoi (T3) : chaque commande rend l'identifiant serveur de l'événement.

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

    /// Fichier déposé par `stage_media` (voir `lire_depot`).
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

    /// Octets d'un fichier déposé par `stage_media`, effacé une fois lu. Il
    /// doit être DANS le dossier média : sinon la commande lirait n'importe
    /// quel fichier du disque.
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

    /// Ajout d'un compte dans un salon par le robot, invitation d'abord si le
    /// salon n'est pas public, adhésion vérifiée (`CoeurMatrix::forcer_entree`).
    #[tauri::command]
    pub async fn matrix_forcer_entree(cible: String, salon: String) -> Result<(), String> {
        coeur()?.forcer_entree(&cible, &salon).await.map_err(erreur)
    }

    /// Prévient un compte validé dans sa conversation privée.
    #[tauri::command]
    pub async fn matrix_annoncer_validation(cible: String, texte: String) -> Result<(), String> {
        coeur()?.annoncer_validation(&cible, &texte).await.map_err(erreur)
    }

    /// Annuaire public d'un serveur (le sien sans `serveur`).
    #[tauri::command]
    pub async fn matrix_annuaire_public(serveur: Option<String>, terme: Option<String>) -> Result<serde_json::Value, String> {
        coeur()?.annuaire_public(serveur.as_deref(), terme.as_deref()).await.map_err(erreur)
    }

    /// Règle d'accès d'un salon ou d'un Espace, sans le rejoindre.
    #[tauri::command]
    pub async fn matrix_apercu_acces(adresse: String, via: Vec<String>) -> Result<serde_json::Value, String> {
        let apercu = coeur()?.apercu_acces(&adresse, via).await.map_err(erreur)?;
        serde_json::to_value(apercu).map_err(|e| e.to_string())
    }

    /// Demande à entrer (`knock`).
    #[tauri::command]
    pub async fn matrix_demander_acces(adresse: String, via: Vec<String>) -> Result<String, String> {
        coeur()?.demander_acces(&adresse, via, None).await.map_err(erreur)
    }

    // ── Entre membres : frappe, « vu par », signalement, ignorés, bannière ──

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

    /// Sans `chemin` : la bannière est retirée.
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

    /// Écran d'entrée : ce que le serveur propose pour se connecter et pour
    /// créer un compte (même lecture que l'ordinateur, `entree.rs`).
    #[tauri::command]
    pub async fn matrix_sonder_entrees(serveur: String) -> Result<serde_json::Value, String> {
        serde_json::to_value(sion_matrix::CoeurMatrix::sonder_entrees(&serveur).await).map_err(|e| e.to_string())
    }

    /// Identifiant encore libre ? Demandé pendant la saisie.
    #[tauri::command]
    pub async fn matrix_verifier_nom(serveur: String, nom: String) -> Result<serde_json::Value, String> {
        serde_json::to_value(sion_matrix::CoeurMatrix::verifier_nom(&serveur, &nom).await).map_err(|e| e.to_string())
    }

    /// Règles de mot de passe du serveur de la session.
    #[tauri::command]
    pub async fn matrix_politique_mot_de_passe() -> Result<serde_json::Value, String> {
        serde_json::to_value(coeur()?.politique_mot_de_passe().await).map_err(|e| e.to_string())
    }

    /// Entre par la page du serveur (`fournisseur` absent et `oauth`) ou d'un
    /// fournisseur. L'adresse à ouvrir arrive par `matrix-entree`.
    #[tauri::command]
    pub async fn matrix_entrer_par_navigateur(serveur: String, oauth: bool, fournisseur: Option<String>, creer: bool) -> Result<(), String> {
        let entree = if oauth {
            sion_matrix::EntreeNavigateur::Serveur { creer }
        } else {
            sion_matrix::EntreeNavigateur::Fournisseur { id: fournisseur, creer }
        };
        coeur()?.entrer_par_navigateur(&serveur, entree, sion_matrix::Retour::Application).await.map_err(erreur)
    }

    /// Lien `fr.sionchat.join.sion:/retour?…` rendu par le navigateur.
    #[tauri::command]
    pub fn matrix_retour_navigateur(lien: String) -> Result<bool, String> {
        Ok(coeur()?.recevoir_retour(&lien))
    }

    #[tauri::command]
    pub fn matrix_annuler_entree() -> Result<(), String> {
        coeur()?.annuler_entree();
        Ok(())
    }

    /// Connecte l'ordinateur dont le QR code vient d'être scanné. Les étapes
    /// (code à recopier, page à accepter) arrivent par `matrix-autorisation`.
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

    /// Page du serveur où gérer ce compte ; `None` s'il a un mot de passe
    /// dans Sion.
    #[tauri::command]
    pub async fn matrix_page_compte(action: String, appareil: Option<String>) -> Result<Option<String>, String> {
        let action = match (action.as_str(), appareil) {
            ("supprimerAppareil", Some(id)) => sion_matrix::ActionCompte::SupprimerAppareil(id),
            ("supprimerCompte", _) => sion_matrix::ActionCompte::SupprimerCompte,
            _ => sion_matrix::ActionCompte::Profil,
        };
        coeur()?.page_compte(action).await.map_err(erreur)
    }

    /// Le token vaut-il encore ? `None` : pas vérifiable ici, l'inscription
    /// tranchera.
    #[tauri::command]
    pub async fn matrix_jeton_inscription_valide(serveur: String, jeton: String) -> Result<Option<bool>, String> {
        Ok(sion_matrix::CoeurMatrix::jeton_inscription_valide(&serveur, &jeton).await.ok())
    }

    /// Invitation à créer un compte lue dans un lien (page Sion, `sion:`, QR).
    #[tauri::command]
    pub fn matrix_lire_invitation(texte: String) -> Option<sion_matrix::Invitation> {
        sion_matrix::lire_invitation(&texte)
    }

    /// Lien de la page Sion pour une invitation créée par un admin.
    #[tauri::command]
    pub fn matrix_lien_invitation(invitation: sion_matrix::Invitation) -> Result<String, String> {
        if !sion_matrix::jeton_valide(&invitation.jeton) {
            return Err("token d'inscription invalide".into());
        }
        Ok(invitation.lien())
    }

    /// Demandes d'invitation des salons de demandes rejoints, et contacts
    /// admin publiés par le serveur (vides s'ils sont illisibles).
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

    /// Demande d'invitation d'un membre aux admins de son serveur.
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

    /// Réponse d'un admin : le lien créé, ou un refus (`lien` absent).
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
    // ── Chiffrement et confiance (T5) ─────────────────────────────────────────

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
    pub fn matrix_messages_indechiffrables() -> Result<bool, String> {
        Ok(coeur()?.messages_indechiffrables())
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
    // ── Fonctions propres à Sion (T6) ─────────────────────────────────────────

    /// Métadonnées d'une voix de référence à l'ajout d'un son.
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct VoixJs {
        ref_text: Option<String>,
        avatar: Option<String>,
    }

    /// Champs de voix à l'édition : absents = inchangés, `null` = effacés.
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

    /// Une clé présente (même à `null`) donne `Some(..)`.
    fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
        Ok(Some(serde::Deserialize::deserialize(d)?))
    }

    #[tauri::command]
    pub async fn matrix_salon_soundboard() -> Result<Option<String>, String> {
        coeur()?.salon_soundboard().await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_creer_ou_synchroniser_soundboard() -> Result<serde_json::Value, String> {
        json(coeur()?.creer_ou_synchroniser_soundboard().await)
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
    pub async fn matrix_definir_pousseur(pousseur: serde_json::Value) -> Result<(), String> {
        coeur()?.definir_pousseur(pousseur).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_supprimer_regle_push(portee: String, genre: String, regle: String) -> Result<(), String> {
        coeur()?.supprimer_regle_push(&portee, &genre, &regle).await.map_err(erreur)
    }

    #[tauri::command]
    pub async fn matrix_definir_regle_push(portee: String, genre: String, regle: String, corps: serde_json::Value) -> Result<(), String> {
        coeur()?.definir_regle_push(&portee, &genre, &regle, corps).await.map_err(erreur)
    }

    // ── Voix (étape 3) ───────────────────────────────────────────────────

    /// Rejoint l'appel d'un salon : adresse et jeton du serveur média, salon
    /// chiffré ou non, notre identité. Les clés suivent par le relais.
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

    /// Toutes les clés connues de l'appel, au moteur vocal qui vient de se
    /// connecter (celles arrivées avant lui ont été refusées).
    #[tauri::command]
    pub async fn matrix_rejouer_cles_voix() -> Result<usize, String> {
        let cles = coeur()?.cles_voix_connues().await;
        Ok(super::actif::remettre_cles(cles).await)
    }
}

#[cfg(not(feature = "moteur-matrix-rust"))]
pub mod commandes {
    const INACTIF: &str = "moteur Matrix Rust non compilé (feature moteur-matrix-rust)";

    #[tauri::command]
    pub fn matrix_etat() -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_connecter(_serveur: String, _identifiant: String, _mot_de_passe: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_connecter_jeton(_serveur: String, _jeton: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_jeton_connexion(_mot_de_passe: String) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_reprendre() -> Result<bool, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_deconnecter() -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub fn matrix_salons() -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub fn matrix_ecart_horloge() -> Result<i64, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub fn matrix_fils() -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_charger_historique(_salon: String) -> Result<bool, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_marquer_lu(_salon: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_message(_salon: String, _evenement: String) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_epingles(_salon: String) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_envoyer_texte(_salon: String, _corps: String, _transaction: Option<String>) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_repondre(_salon: String, _cible: String, _corps: String, _transaction: Option<String>) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_editer(_salon: String, _cible: String, _texte: String) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_supprimer(_salon: String, _cible: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_reagir(_salon: String, _cible: String, _cle: String) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_poker(_salon: String) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_creer_sondage(
        _salon: String,
        _question: String,
        _options: Vec<String>,
        _secret: bool,
        _max: u32,
        _fin: Option<i64>,
    ) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_voter(_salon: String, _sondage: String, _reponses: Vec<String>) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_clore_sondage(_salon: String, _sondage: String) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_epingler(_salon: String, _cible: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    #[allow(clippy::too_many_arguments)]
    pub async fn matrix_envoyer_fichier(
        _salon: String,
        _chemin: String,
        _nom: String,
        _mime: String,
        _largeur: Option<u32>,
        _hauteur: Option<u32>,
        _duree_ms: Option<u64>,
        _legende: Option<String>,
        _miniature_chemin: Option<String>,
    ) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_envoyer_image_url(_salon: String, _url: String) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_taille_max_envoi() -> Result<u64, String> {
        Err(INACTIF.into())
    }
    #[tauri::command]
    pub async fn matrix_details_salon(_salon: String, _membres_complets: Option<bool>) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_rechercher_utilisateurs(_terme: String) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_admins_serveur() -> Result<Vec<String>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_nom_utilisateur(_utilisateur: String) -> Result<Option<String>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_avatar_utilisateur(_utilisateur: String) -> Result<Option<String>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_appareils() -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_inviter(_salon: String, _utilisateur: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_expulser(_salon: String, _utilisateur: String, _raison: Option<String>) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_bannir(_salon: String, _utilisateur: String, _raison: Option<String>) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_debannir(_salon: String, _utilisateur: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_changer_niveau(_salon: String, _utilisateur: String, _niveau: i64) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_rejoindre(_salon: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_quitter(_salon: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_renommer_salon(_salon: String, _nom: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_changer_sujet(_salon: String, _sujet: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_changer_avatar_salon(_salon: String, _chemin: String, _mime: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_changer_regle_acces(_salon: String, _publique: bool) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_creer_espace(_nom: String, _sujet: String, _publique: bool) -> Result<String, String> { Err(INACTIF.into()) }
    #[tauri::command]
    pub async fn matrix_rejoindre_espace(_adresse: String, _via: Vec<String>) -> Result<String, String> { Err(INACTIF.into()) }
    #[tauri::command]
    pub async fn matrix_rejoindre_avec_via(_adresse: String, _via: Vec<String>) -> Result<String, String> { Err(INACTIF.into()) }
    #[tauri::command]
    pub async fn matrix_hierarchie_espace(_espace: String, _suivant: Option<String>) -> Result<serde_json::Value, String> { Err(INACTIF.into()) }

    #[tauri::command]
    pub async fn matrix_creer_salon(_nom: String, _vocal: bool, _publique: bool, _chiffre: bool, _espace: Option<String>, _bibliotheque: Option<bool>) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_mp_avec(_utilisateur: String) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_changer_nom(_nom: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_changer_avatar(_chemin: String, _mime: String) -> Result<Option<String>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_ecrire(_salon: String, _actif: bool) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_enregistrer_pusher(_passerelle: String, _cle: String, _app_id: String, _appareil: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_retirer_pusher(_cle: String, _app_id: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub fn matrix_lectures() -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_signaler(_salon: String, _evenement: String, _raison: Option<String>) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_ignorer(_utilisateur: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_ne_plus_ignorer(_utilisateur: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_ignores() -> Result<Vec<String>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_banniere(_utilisateur: String) -> Result<Option<String>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_salons_en_commun(_utilisateur: String) -> Result<Vec<String>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_changer_banniere(_chemin: Option<String>, _mime: Option<String>) -> Result<Option<String>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_supprimer_compte(_mot_de_passe: String, _effacer: bool) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_changer_mot_de_passe(_ancien: String, _nouveau: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_supprimer_appareil(_appareil: String, _mot_de_passe: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_est_suspendu() -> Result<bool, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_forcer_entree(_cible: String, _salon: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_annoncer_validation(_cible: String, _texte: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_annuaire_public(_serveur: Option<String>, _terme: Option<String>) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_apercu_acces(_adresse: String, _via: Vec<String>) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_demander_acces(_adresse: String, _via: Vec<String>) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_sonder_entrees(_serveur: String) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_verifier_nom(_serveur: String, _nom: String) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_politique_mot_de_passe() -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_entrer_par_navigateur(_serveur: String, _oauth: bool, _fournisseur: Option<String>, _creer: bool) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub fn matrix_retour_navigateur(_lien: String) -> Result<bool, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub fn matrix_annuler_entree() -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_autoriser_par_qr(_octets: Vec<u8>) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub fn matrix_annuler_autorisation() -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub fn matrix_renvoyer_courriel() -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_page_compte(_action: String, _appareil: Option<String>) -> Result<Option<String>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_jeton_inscription_valide(_serveur: String, _jeton: String) -> Result<Option<bool>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub fn matrix_lire_invitation(_texte: String) -> Option<serde_json::Value> {
        None
    }

    #[tauri::command]
    pub fn matrix_lien_invitation(_invitation: serde_json::Value) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_demandes_invitation() -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_demander_invitation(
        _corps: String,
        _nom_salon: String,
        _espace: Option<String>,
        _espace_nom: Option<String>,
        _note: Option<String>,
    ) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_repondre_demande(
        _salon: String,
        _demande: String,
        _corps: String,
        _lien: Option<String>,
        _expire: Option<i64>,
        _note: Option<String>,
    ) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_inscrire(
        _serveur: String,
        _identifiant: String,
        _mot_de_passe: String,
        _jeton: Option<String>,
        _courriel: Option<String>,
        _conditions: bool,
    ) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_requete_admin(_methode: String, _chemin: String, _corps: Option<serde_json::Value>, _authentifiee: bool) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_salon_admin() -> Result<Option<String>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_commande_admin(_commande: String) -> Result<String, String> {
        Err(INACTIF.into())
    }
    #[tauri::command]
    pub fn matrix_verification() -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_demarrer_verification() -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_confirmer_emojis() -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_verification_emojis() -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_verification_scanner(_octets: Vec<u8>) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_verification_confirmer_qr() -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_refuser_emojis() -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_annuler_verification() -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_appareil_verifie() -> Result<bool, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub fn matrix_messages_indechiffrables() -> Result<bool, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_restaurer_par_cle(_cle: String) -> Result<usize, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_restaurer_automatiquement() -> Result<usize, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_a_besoin_amorcage() -> Result<bool, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_amorcer(_mot_de_passe: Option<String>) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_nouvelle_cle_recuperation() -> Result<String, String> {
        Err(INACTIF.into())
    }
    #[derive(serde::Deserialize)]
    pub struct VoixJs {}

    #[derive(serde::Deserialize)]
    pub struct ChangementsVoix {}

    #[tauri::command]
    pub async fn matrix_salon_soundboard() -> Result<Option<String>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_creer_ou_synchroniser_soundboard() -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_sons(_salon: Option<String>) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_memes(_salon: Option<String>) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    #[allow(clippy::too_many_arguments)]
    pub async fn matrix_ajouter_son(_salon: Option<String>, _chemin: String, _nom_fichier: String, _mime: String, _duree: Option<i64>, _label: String, _categorie: String, _emoji: Option<String>, _gain: f64, _voix: Option<VoixJs>, _modele: Option<String>) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_modifier_son(_salon: Option<String>, _event_id: String, _label: String, _categorie: String, _emoji: Option<String>, _gain: f64, _changements: ChangementsVoix) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_modifier_meme(_salon: Option<String>, _event_id: String, _label: String, _emoji: Option<String>, _categorie: Option<String>) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_supprimer_du_soundboard(_salon: Option<String>, _event_id: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_envoyer_evenement(_salon: String, _type_evenement: String, _contenu: serde_json::Value) -> Result<String, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_envoyer_etat(_salon: String, _type_evenement: String, _cle: String, _contenu: serde_json::Value) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_etats(_salon: String, _type_evenement: String) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_versions_salon(_salon: String) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_publier_version(_version: String, _os: String, _ts: i64) -> Result<usize, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_ouvrir_droit_version() -> Result<usize, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_rafraichir_nom_appareil(_nom: String) -> Result<bool, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_historique_filtre(_salon: String, _types: Vec<String>) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub fn matrix_url_media(_mxc: String) -> Result<Option<String>, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_definir_pousseur(_pousseur: serde_json::Value) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_supprimer_regle_push(_portee: String, _genre: String, _regle: String) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_definir_regle_push(_portee: String, _genre: String, _regle: String, _corps: serde_json::Value) -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_rejoindre_voix(_salon: String) -> Result<serde_json::Value, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_quitter_voix() -> Result<(), String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_etat_voix(_muet: bool, _sourd: bool) -> Result<bool, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_republier_voix() -> Result<bool, String> {
        Err(INACTIF.into())
    }

    #[tauri::command]
    pub async fn matrix_rejouer_cles_voix() -> Result<usize, String> {
        Err(INACTIF.into())
    }
}
