//! Connexion et inscription face à de vrais serveurs JETABLES : Continuwuity
//! (token, OAuth) et Synapse (e-mail, conditions, règles de mot de passe, SSO,
//! captcha). Ignoré par défaut ; `build-scripts/check-entrees.py` démarre les
//! serveurs, lance ce banc et les efface.
#![recursion_limit = "256"]
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use sion_matrix::{
    ActionCompte, CoeurMatrix, CoffreMemoire, DemandeInscription, Disponibilite, EntreeNavigateur, Erreur, EtatConnexion, GenrePorte,
    MotifPage, Refus, Retour, SuiviEntree,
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

/// La personne dans son navigateur : ouvre l'adresse, remplit, valide.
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

/// Attend que Sion demande quelque chose à la personne.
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

    // 1. Nom contrôlé pendant la saisie, puis inscription par token.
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

    // 2. Même compte par la page du serveur : session OAuth.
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

    // 3. Jeton renouvelé : le nouveau est enregistré, une reprise l'emploie.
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
    // Requête hors SDK (sonde de suspension) avec le jeton de la session.
    assert!(!neo.est_suspendu().await.unwrap());
    neo.deconnecter().await.unwrap();
    assert_eq!(neo.etat_actuel(), EtatConnexion::Deconnecte);
    assert!(!dossier.path().join("session.json").exists());

    // 4. Création de compte sur la page, puis abandon d'un essai.
    let (qui, ou) = (neo.clone(), serveur.clone());
    let tache = tokio::spawn(async move { qui.entrer_par_navigateur(&ou, EntreeNavigateur::Serveur { creer: true }, retour()).await });
    let url = page(&neo, MotifPage::Inscription).await;
    let saisies = [("username", "trinity"), ("password", "matrice-verte"), ("confirm_password", "matrice-verte"), ("registration_token", jeton.as_str())];
    naviguer(&url, &saisies).await;
    tache.await.unwrap().expect("création par le navigateur");
    assert_eq!(connecte(&neo), ("@trinity:cw.test".into(), true));
    // L'assistant d'accueil crée la clé de récupération sans mot de passe.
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
    // Rien ne reste bloqué : la connexion suivante part aussitôt.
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
    // Le premier lien vaut encore après un renvoi.
    assert!(matrix_sdk::reqwest::get(&liens[0]).await.unwrap().status().is_success());
    tache.await.unwrap().expect("inscription par e-mail");
    assert_eq!(connecte(&neo), ("@neo:mail.test".into(), false));
    let court = neo.changer_mot_de_passe("matrice-verte-42", "1234567").await;
    assert!(matches!(&court, Err(Erreur::Autre(t)) if t.starts_with("M_PASSWORD_TOO_SHORT")), "{court:?}");
    assert_eq!(neo.politique_mot_de_passe().await.longueur, 12);
    neo.changer_mot_de_passe("matrice-verte-42", "matrice-bleue-42").await.expect("changement de mot de passe");
    neo.deconnecter().await.unwrap();

    // Compte existant chez le fournisseur.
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
