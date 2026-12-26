//! Sign-in and registration against real DISPOSABLE servers: Continuwuity
//! (token, OAuth) and Synapse (e-mail, terms, password rules, SSO, captcha).
//! Ignored by default; `build-scripts/check-entrees.py` starts the servers,
//! runs this test and deletes them.
#![recursion_limit = "256"]
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use sion_matrix::{
    ActionCompte, CoeurMatrix, CoffreMemoire, DemandeInscription, Disponibilite, EntreeNavigateur, Erreur, EtatConnexion, GenrePorte,
    MotifPage, Refus, Retour, SuiviAutorisation, SuiviEntree,
};

fn variable(nom: &str) -> String {
    std::env::var(nom).unwrap_or_else(|_| panic!("{nom} requis (build-scripts/check-entrees.py)"))
}

fn coeur(dossier: &Path, coffre: &Arc<CoffreMemoire>) -> Arc<CoeurMatrix> {
    Arc::new(CoeurMatrix::nouveau(dossier.to_path_buf(), "Sion banc", coffre.clone()))
}

fn retour() -> Retour {
    Retour::Local { titre: "C'est bon".into(), texte: "Reviens dans Sion".into() }
}

/// The person in their browser: opens the address, fills in, submits.
async fn naviguer(url: &str, saisies: &[(&str, &str)]) {
    let (url, saisies) = (url.to_owned(), saisies.iter().map(|(c, v)| format!("{c}={v}")).collect::<Vec<_>>());
    let sortie = tokio::task::spawn_blocking(move || {
        std::process::Command::new(variable("SION_BANC_PYTHON"))
            .args(["-I", &variable("SION_BANC_OUTIL"), "navigateur", &url])
            .args(saisies)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    println!("  navigateur : {}{}", String::from_utf8_lossy(&sortie.stdout).trim(), String::from_utf8_lossy(&sortie.stderr).trim());
    assert!(sortie.status.success(), "la page n'est pas allée au bout");
}

/// Waits until Sion asks something of the person.
async fn demande(coeur: &CoeurMatrix) -> SuiviEntree {
    let mut suivi = coeur.suivi_entree();
    let attente = suivi.wait_for(|s| *s != SuiviEntree::Repos);
    let recue = tokio::time::timeout(Duration::from_secs(20), attente).await.expect("Sion n'a rien demandé").unwrap().clone();
    recue
}

async fn page(coeur: &CoeurMatrix, attendu: MotifPage) -> String {
    match demande(coeur).await {
        SuiviEntree::Page { url, motif } if motif == attendu => url,
        autre => panic!("page attendue, reçu {autre:?}"),
    }
}

fn connecte(coeur: &CoeurMatrix) -> (String, bool) {
    match coeur.etat_actuel() {
        EtatConnexion::Connecte { utilisateur, navigateur, .. } => (utilisateur, navigateur),
        autre => panic!("session attendue, état {autre:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "serveurs jetables : build-scripts/check-entrees.py"]
async fn continuwuity_token_puis_navigateur() {
    let (serveur, jeton) = (variable("SION_BANC_CW"), variable("SION_BANC_JETON"));
    let entrees = CoeurMatrix::sonder_entrees(&serveur).await;
    println!("continuwuity : {entrees:?}");
    assert!(entrees.connexion.mot_de_passe && !entrees.connexion.navigateur, "hybride : le mot de passe reste dans Sion");
    assert_eq!(entrees.portes.iter().map(|p| p.genre).collect::<Vec<_>>(), [GenrePorte::Invitation]);
    assert!(CoeurMatrix::jeton_inscription_valide(&serveur, &jeton).await.unwrap());

    // 1. Name checked while typing, then registration with a token.
    assert_eq!(CoeurMatrix::verifier_nom(&serveur, "neo").await, Disponibilite::Libre);
    let dossier = tempfile::tempdir().unwrap();
    let coffre = Arc::new(CoffreMemoire::default());
    let neo = coeur(dossier.path(), &coffre);
    let faux = neo.inscrire(&serveur, DemandeInscription::par_jeton("neo", "matrice-verte", "faux-token")).await;
    assert!(matches!(&faux, Err(Erreur::Autre(t)) if t.starts_with("M_INVALID_TOKEN")), "{faux:?}");
    neo.inscrire(&serveur, DemandeInscription::par_jeton("@Neo:cw.test", "matrice-verte", &jeton)).await.expect("inscription par token");
    assert_eq!(connecte(&neo), ("@neo:cw.test".into(), false));
    assert_eq!(neo.page_compte(ActionCompte::Profil).await.unwrap(), None, "un compte à mot de passe se gère dans Sion");
    assert_eq!(CoeurMatrix::verifier_nom(&serveur, "neo").await, Disponibilite::Pris);
    assert!(matches!(CoeurMatrix::verifier_nom(&serveur, "néo").await, Disponibilite::Refuse { .. }));
    neo.deconnecter().await.unwrap();

    // 2. Same account through the page of the server: OAuth session.
    let entree = EntreeNavigateur::Serveur { creer: false };
    let (qui, ou) = (neo.clone(), serveur.clone());
    let tache = tokio::spawn(async move { qui.entrer_par_navigateur(&ou, entree, retour()).await });
    let url = page(&neo, MotifPage::Connexion).await;
    naviguer(&url, &[("identifier", "neo"), ("username", "neo"), ("password", "matrice-verte")]).await;
    tache.await.unwrap().expect("connexion par le navigateur");
    assert_eq!(connecte(&neo), ("@neo:cw.test".into(), true));
    let compte = neo.page_compte(ActionCompte::Profil).await.unwrap().expect("page du compte");
    assert!(compte.contains("action="), "{compte}");
    println!("  page du compte : {compte}");

    // 3. Token renewed: the new one is saved, and resuming uses it.
    let avant = neo.client().await.unwrap().session_tokens().unwrap();
    neo.client().await.unwrap().refresh_access_token().await.expect("renouvellement");
    let apres = neo.client().await.unwrap().session_tokens().unwrap();
    assert_ne!(avant.access_token, apres.access_token);
    neo.fermer().await;
    drop(neo);
    let neo = coeur(dossier.path(), &coffre);
    assert!(neo.reprendre().await.expect("reprise"));
    assert_eq!(connecte(&neo), ("@neo:cw.test".into(), true));
    assert_eq!(neo.client().await.unwrap().session_tokens().unwrap().refresh_token, apres.refresh_token);
    // Request outside the SDK (suspension probe) with the token of the session.
    assert!(!neo.est_suspendu().await.unwrap());
    neo.deconnecter().await.unwrap();
    assert_eq!(neo.etat_actuel(), EtatConnexion::Deconnecte);
    assert!(!dossier.path().join("session.json").exists());

    // 4. Account creation on the page, then an attempt given up.
    let (qui, ou) = (neo.clone(), serveur.clone());
    let tache = tokio::spawn(async move { qui.entrer_par_navigateur(&ou, EntreeNavigateur::Serveur { creer: true }, retour()).await });
    let url = page(&neo, MotifPage::Inscription).await;
    let saisies = [("username", "trinity"), ("password", "matrice-verte"), ("confirm_password", "matrice-verte"), ("registration_token", jeton.as_str())];
    naviguer(&url, &saisies).await;
    tache.await.unwrap().expect("création par le navigateur");
    assert_eq!(connecte(&neo), ("@trinity:cw.test".into(), true));
    // The welcome assistant creates the recovery key without a password.
    assert!(neo.a_besoin_amorcage().await.unwrap());
    assert!(!neo.amorcer(None).await.expect("clé de récupération d'un compte OAuth").is_empty());
    assert!(!neo.a_besoin_amorcage().await.unwrap());
    neo.deconnecter().await.unwrap();
    let (qui, ou) = (neo.clone(), serveur.clone());
    let tache = tokio::spawn(async move { qui.entrer_par_navigateur(&ou, EntreeNavigateur::Serveur { creer: false }, retour()).await });
    page(&neo, MotifPage::Connexion).await;
    neo.annuler_entree();
    assert!(matches!(tache.await.unwrap(), Err(Erreur::Annulee)));
    assert_eq!(neo.etat_actuel(), EtatConnexion::Deconnecte);
    // Nothing stays blocked: the next sign-in starts at once.
    neo.connecter(&serveur, "neo", "matrice-verte").await.expect("connexion après abandon");
}

async fn liens_recus(adresse: &str) -> Vec<String> {
    let url = format!("{}/courrier?adresse={}", variable("SION_BANC_OUTILS"), adresse.replace('+', "%2B"));
    let corps: serde_json::Value = serde_json::from_str(&matrix_sdk::reqwest::get(url).await.unwrap().text().await.unwrap()).unwrap();
    corps["liens"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_owned()).collect()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "serveurs jetables : build-scripts/check-entrees.py"]
async fn synapse_courriel_conditions_et_fournisseur() {
    let serveur = variable("SION_BANC_MAIL");
    let entrees = CoeurMatrix::sonder_entrees(&serveur).await;
    println!("synapse mail : {entrees:?}");
    assert_eq!(entrees.portes.iter().map(|p| p.genre).collect::<Vec<_>>(), [GenrePorte::Courriel, GenrePorte::Fournisseur]);
    assert!(entrees.portes[0].exigences.conditions && !entrees.portes[0].exigences.captcha);
    assert_eq!((entrees.politique.longueur, entrees.politique.chiffre), (12, true));
    assert_eq!(entrees.connexion.fournisseurs[0].nom.as_deref(), Some("Keycloak"));
    assert!(entrees.conditions[0].pour("fr").unwrap().url.contains("/_matrix/consent"));

    let dossier = tempfile::tempdir().unwrap();
    let neo = coeur(dossier.path(), &Arc::new(CoffreMemoire::default()));
    let demande_mail = |mdp: &str| DemandeInscription {
        identifiant: "neo".into(),
        mot_de_passe: mdp.into(),
        courriel: Some("neo+sion@exemple.org".into()),
        conditions_acceptees: true,
        ..Default::default()
    };
    let faible = neo.inscrire(&serveur, demande_mail("matriceverte")).await;
    assert!(matches!(&faible, Err(Erreur::Autre(t)) if t.starts_with("M_PASSWORD_NO_DIGIT")), "{faible:?}");
    let (qui, ou, bonne) = (neo.clone(), serveur.clone(), demande_mail("matrice-verte-42"));
    let tache = tokio::spawn(async move { qui.inscrire(&ou, bonne).await });
    let SuiviEntree::Courriel { adresse, envois: 1 } = demande(&neo).await else { panic!("e-mail attendu") };
    assert_eq!(adresse, "neo+sion@exemple.org");
    neo.renvoyer_courriel();
    let mut suivi = neo.suivi_entree();
    let renvoye = suivi.wait_for(|s| matches!(s, SuiviEntree::Courriel { envois: 2, .. }));
    tokio::time::timeout(Duration::from_secs(20), renvoye).await.expect("e-mail non renvoyé").unwrap();
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(!tache.is_finished(), "le compte ne se crée pas avant l'ouverture du lien");
    let liens = liens_recus("neo+sion@exemple.org").await;
    assert_eq!(liens.len(), 2, "{liens:?}");
    // The first link is still valid after a resend.
    assert!(matrix_sdk::reqwest::get(&liens[0]).await.unwrap().status().is_success());
    tache.await.unwrap().expect("inscription par e-mail");
    assert_eq!(connecte(&neo), ("@neo:mail.test".into(), false));
    let court = neo.changer_mot_de_passe("matrice-verte-42", "1234567").await;
    assert!(matches!(&court, Err(Erreur::Autre(t)) if t.starts_with("M_PASSWORD_TOO_SHORT")), "{court:?}");
    assert_eq!(neo.politique_mot_de_passe().await.longueur, 12);
    neo.changer_mot_de_passe("matrice-verte-42", "matrice-bleue-42").await.expect("changement de mot de passe");
    neo.deconnecter().await.unwrap();

    // Account that already exists at the provider.
    let entree = EntreeNavigateur::Fournisseur { id: entrees.connexion.fournisseurs[0].id.clone(), creer: true };
    let (qui, ou) = (neo.clone(), serveur.clone());
    let tache = tokio::spawn(async move { qui.entrer_par_navigateur(&ou, entree, retour()).await });
    let url = page(&neo, MotifPage::Inscription).await;
    naviguer(&url, &[("accepted_version", "1.0")]).await;
    tache.await.unwrap().expect("connexion par le fournisseur");
    assert_eq!(connecte(&neo), ("@trinity:mail.test".into(), false));
    assert!(!neo.amorcer(None).await.expect("clé de récupération d'un compte sans mot de passe").is_empty());
    neo.deconnecter().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "serveurs jetables : build-scripts/check-entrees.py"]
async fn synapse_captcha_dans_le_navigateur() {
    let serveur = variable("SION_BANC_CAPTCHA");
    let entrees = CoeurMatrix::sonder_entrees(&serveur).await;
    println!("synapse captcha : {entrees:?}");
    assert_eq!(entrees.portes.iter().map(|p| p.genre).collect::<Vec<_>>(), [GenrePorte::Captcha]);
    let dossier = tempfile::tempdir().unwrap();
    let neo = coeur(dossier.path(), &Arc::new(CoffreMemoire::default()));
    let (qui, ou) = (neo.clone(), serveur.clone());
    let compte = DemandeInscription { identifiant: "neo".into(), mot_de_passe: "matrice-verte".into(), ..Default::default() };
    let tache = tokio::spawn(async move { qui.inscrire(&ou, compte).await });
    let url = page(&neo, MotifPage::Captcha).await;
    naviguer(&url, &[]).await;
    tache.await.unwrap().expect("inscription avec captcha");
    assert_eq!(connecte(&neo), ("@neo:captcha.test".into(), false));
    neo.deconnecter().await.unwrap();
    assert_eq!(CoeurMatrix::sonder_entrees("http://127.0.0.1:1").await.refus, None::<Refus>);
}

async fn suivi_qr<T: Clone + std::fmt::Debug>(mut suivi: tokio::sync::watch::Receiver<T>, quoi: &str, bon: impl FnMut(&T) -> bool) -> T {
    match tokio::time::timeout(Duration::from_secs(30), suivi.wait_for(bon)).await {
        Ok(recu) => recu.unwrap().clone(),
        Err(_) => panic!("{quoi} : jamais arrivé"),
    }
}

/// A computer displays its QR code; returns its bytes and the sign-in in
/// progress.
async fn ordinateur_affiche(pc: &Arc<CoeurMatrix>, serveur: &str) -> (Vec<u8>, tokio::task::JoinHandle<Result<(), Erreur>>) {
    // A first rendezvous server out of order must prevent nothing.
    let (qui, rencontres) = (pc.clone(), vec!["http://127.0.0.1:1".to_owned(), serveur.to_owned()]);
    let tache = tokio::spawn(async move { qui.entrer_par_qr(&rencontres).await });
    let SuiviEntree::Qr { octets } = suivi_qr(pc.suivi_entree(), "QR code", |s| matches!(s, SuiviEntree::Qr { .. })).await else { unreachable!() };
    (octets, tache)
}

async fn code_du_telephone(tel: &CoeurMatrix) -> String {
    let SuiviAutorisation::Code { code } = suivi_qr(tel.suivi_autorisation(), "code", |s| matches!(s, SuiviAutorisation::Code { .. })).await else { unreachable!() };
    code
}

fn refuse(resultat: Result<(), Erreur>, code: &str) {
    let erreur = resultat.expect_err("refus attendu").to_string();
    assert!(erreur.starts_with(code), "{code} attendu, reçu : {erreur}");
}

/// Waits until the room is known and, when asked, until this message can be read there
/// in clear.
async fn message_lisible(coeur: &CoeurMatrix, salon: &str, texte: Option<&str>) {
    let limite = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut charge = false;
    loop {
        if coeur.salons_actuels().iter().any(|s| s.id == salon) {
            let Some(texte) = texte else { return };
            if !charge {
                charge = coeur.charger_historique(salon).await.is_ok();
            }
            if coeur.fils_actuels().iter().flat_map(|f| &f.messages).any(|m| m.text == texte) {
                return;
            }
        }
        assert!(tokio::time::Instant::now() < limite, "salon ou message chiffré non lu");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Computer signed in by scanning its QR code with a phone: verified at once,
/// without a recovery key, and its session survives a restart.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "serveurs jetables : build-scripts/check-entrees.py"]
async fn ordinateur_par_qr() {
    let (serveur, jeton) = (variable("SION_BANC_CW"), variable("SION_BANC_JETON"));
    let nom = format!("morpheus{}", std::process::id());
    let (d_tel, d_pc) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let coffre = Arc::new(CoffreMemoire::default());
    let (tel, pc) = (coeur(d_tel.path(), &Arc::new(CoffreMemoire::default())), coeur(d_pc.path(), &coffre));
    tel.inscrire(&serveur, DemandeInscription::par_jeton(&nom, "matrice-verte", &jeton)).await.expect("inscription");

    // 1. Phone without keys: refused with a clear reason, the computer still waits.
    let (qr, attente) = ordinateur_affiche(&pc, &serveur).await;
    refuse(tel.autoriser_par_qr(&qr).await, "M_SION_QR_NON_VERIFIE");
    refuse(tel.autoriser_par_qr(b"https://exemple.test").await, "M_SION_QR_ILLISIBLE");
    pc.annuler_entree();
    assert!(matches!(attente.await.unwrap(), Err(Erreur::Annulee)));
    tel.amorcer(Some("matrice-verte")).await.expect("clés du compte");

    // An encrypted message from BEFORE the arrival of the computer.
    let salon = tel.creer_salon("Zion", false, false, true).await.expect("salon chiffré");
    message_lisible(&tel, &salon, None).await;
    tel.envoyer_texte(&salon, "suis le lapin blanc").await.expect("message chiffré");
    tel.client().await.unwrap().encryption().backups().wait_for_steady_state().await.expect("clés sauvegardées");

    // 2. Wrong code: the computer stops everything, nothing is opened.
    let (qr, attente) = ordinateur_affiche(&pc, &serveur).await;
    let (qui, scan) = (tel.clone(), qr.clone());
    let accord = tokio::spawn(async move { qui.autoriser_par_qr(&scan).await });
    let code = code_du_telephone(&tel).await;
    suivi_qr(pc.suivi_entree(), "saisie du code", |s| *s == SuiviEntree::QrCode).await;
    assert!(!pc.envoyer_code_qr("1").await, "un seul chiffre : rien n'est envoyé");
    assert!(pc.envoyer_code_qr(if code == "11" { "22" } else { "11" }).await);
    refuse(attente.await.unwrap(), "M_SION_QR_CODE");
    tel.annuler_autorisation();
    assert!(matches!(accord.await.unwrap(), Err(Erreur::Annulee)));
    assert_eq!(*tel.suivi_autorisation().borrow(), SuiviAutorisation::Repos);
    assert!(matches!(pc.etat_actuel(), EtatConnexion::Erreur { .. }), "l'écran de connexion garde la raison");

    // 3. Right code, agreement on the page of the server. SION_BANC_ATTENTE:
    //    seconds spent in front of the QR code (the rate limit of the server
    //    falls around 45 s).
    let (qr, attente) = ordinateur_affiche(&pc, &serveur).await;
    tokio::time::sleep(Duration::from_secs(std::env::var("SION_BANC_ATTENTE").map_or(0, |s| s.parse().unwrap()))).await;
    let qui = tel.clone();
    let accord = tokio::spawn(async move { qui.autoriser_par_qr(&qr).await });
    let code = code_du_telephone(&tel).await;
    suivi_qr(pc.suivi_entree(), "saisie du code", |s| *s == SuiviEntree::QrCode).await;
    assert!(pc.envoyer_code_qr(&code).await);
    let SuiviAutorisation::Page { url } = suivi_qr(tel.suivi_autorisation(), "page", |s| matches!(s, SuiviAutorisation::Page { .. })).await else { unreachable!() };
    let SuiviEntree::QrAutorisation { code } = suivi_qr(pc.suivi_entree(), "attente", |s| matches!(s, SuiviEntree::QrAutorisation { .. })).await else { unreachable!() };
    println!("  code de l'ordinateur : {} caractères, repris dans l'adresse : {}", code.len(), url.contains(&code));
    naviguer(&url, &[("identifier", nom.as_str()), ("username", nom.as_str()), ("password", "matrice-verte")]).await;
    accord.await.unwrap().expect("autorisation donnée par le téléphone");
    attente.await.unwrap().expect("ordinateur connecté");
    assert_eq!(connecte(&pc), (format!("@{nom}:cw.test"), true));
    assert!(pc.appareil_verifie().await.unwrap(), "ordinateur vérifié dès la connexion");
    assert!(!pc.a_besoin_amorcage().await.unwrap());
    message_lisible(&pc, &salon, Some("suis le lapin blanc")).await;

    // 4. Tokens renewed, then restart: same session.
    pc.client().await.unwrap().refresh_access_token().await.expect("renouvellement");
    pc.fermer().await;
    drop(pc);
    let pc = coeur(d_pc.path(), &coffre);
    assert!(pc.reprendre().await.expect("reprise"));
    assert!(pc.appareil_verifie().await.unwrap());
    pc.client().await.unwrap().refresh_access_token().await.expect("renouvellement après reprise");
    pc.deconnecter().await.unwrap();
    tel.deconnecter().await.unwrap();
}

/// Files of this folder the program still holds open.
#[cfg(target_os = "linux")]
fn encore_ouverts(dossier: &Path) -> Vec<String> {
    let mut noms: Vec<String> = std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|e| std::fs::read_link(e.ok()?.path()).ok())
        .filter(|cible| cible.starts_with(dossier))
        .map(|cible| cible.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    noms.sort();
    noms
}

/// Windows refuses to delete an open file: a database still held after signing
/// out left Sion on the old session. A client kept until the end plays the part
/// of a read still running in the interface. Linux deletes anyway: the files
/// still open are counted there.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "serveurs jetables : build-scripts/check-entrees.py"]
async fn deconnexion_libere_les_magasins() {
    let (serveur, jeton) = (variable("SION_BANC_CW"), variable("SION_BANC_JETON"));
    let nom = format!("trinity{}", std::process::id());
    let dossier = tempfile::tempdir().unwrap();
    let magasin = dossier.path().join("magasin");
    let coffre = Arc::new(CoffreMemoire::default());
    let premier = coeur(dossier.path(), &coffre);
    premier.inscrire(&serveur, DemandeInscription::par_jeton(&nom, "matrice-verte", &jeton)).await.expect("inscription");
    premier.amorcer(Some("matrice-verte")).await.expect("clés du compte");
    let salon = premier.creer_salon("Zion", false, false, true).await.expect("salon");
    message_lisible(&premier, &salon, None).await;
    premier.envoyer_texte(&salon, "suis le lapin blanc").await.expect("message");
    premier.fermer().await;
    drop(premier);

    // Session resumed at startup, as in the application.
    let coeur = coeur(dossier.path(), &coffre);
    assert!(coeur.reprendre().await.expect("reprise"));
    let _navigation = coeur.observer_administration().await.expect("navigation");
    message_lisible(&coeur, &salon, Some("suis le lapin blanc")).await;
    #[cfg(target_os = "linux")]
    assert!(!encore_ouverts(dossier.path()).is_empty(), "la mesure ne voit pas les bases");

    let garde = coeur.client().await.unwrap();
    coeur.deconnecter().await.expect("déconnexion");
    assert_eq!(coeur.etat_actuel(), EtatConnexion::Deconnecte);
    assert!(!magasin.exists(), "magasins encore sur le disque");
    #[cfg(target_os = "linux")]
    {
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(encore_ouverts(dossier.path()), Vec::<String>::new(), "bases encore ouvertes");
    }

    // Signing in again right away, without restarting Sion.
    coeur.connecter(&serveur, &nom, "mauvais").await.expect_err("mot de passe faux");
    assert!(matches!(coeur.etat_actuel(), EtatConnexion::Erreur { .. }), "l'écran de connexion garde la raison");
    coeur.connecter(&serveur, &nom, "matrice-verte").await.expect("reconnexion");
    drop(garde);
    assert!(magasin.exists());
    coeur.deconnecter().await.expect("seconde déconnexion");
    assert!(!magasin.exists());
}
