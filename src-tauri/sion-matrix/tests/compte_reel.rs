//! Integration test on a REAL account, ignored by default and never in CI.
//!
//! Checks on the server: sign-in of a new device, resuming without a password after
//! closing, signing out, then resuming impossible. The created device is deleted at
//! the end.
//!
//! ```sh
//! SION_TEST_SERVEUR=sionchat.fr SION_TEST_IDENTIFIANT=… \
//!   SION_TEST_MOT_DE_PASSE=… \
//!   cargo test -p sion-matrix --test compte_reel -- --ignored --nocapture
//! ```
//!
//! Same reason as in lib.rs for the limit: this test awaits futures of the core
//! directly, whose size exceeds the default depth of computation.
#![recursion_limit = "256"]
use std::sync::Arc;

use sion_matrix::{CoeurMatrix, CoffreMemoire, EtatConnexion};

#[tokio::test(flavor = "multi_thread")]
#[ignore = "compte réel : variables SION_TEST_* requises"]
async fn connexion_reprise_deconnexion() {
    let (Ok(serveur), Ok(identifiant), Ok(mot_de_passe)) = (
        std::env::var("SION_TEST_SERVEUR"),
        std::env::var("SION_TEST_IDENTIFIANT"),
        std::env::var("SION_TEST_MOT_DE_PASSE"),
    ) else {
        panic!("SION_TEST_SERVEUR, SION_TEST_IDENTIFIANT et SION_TEST_MOT_DE_PASSE sont requis");
    };
    let dossier = tempfile::tempdir().unwrap();
    // The same keyring from one start to the next, like that of the system.
    let coffre = Arc::new(CoffreMemoire::default());

    // 1. Sign-in of a new device.
    let premier = CoeurMatrix::nouveau(dossier.path().to_path_buf(), "Sion — test T0", coffre.clone());
    premier.connecter(&serveur, &identifiant, &mot_de_passe).await.expect("connexion");
    let EtatConnexion::Connecte { utilisateur, appareil, .. } = premier.etat_actuel() else {
        panic!("état après connexion : {:?}", premier.etat_actuel());
    };
    println!("1. connecté : {utilisateur}, appareil {appareil}");
    let texte = std::fs::read_to_string(dossier.path().join("session.json")).unwrap();
    assert!(!texte.contains(&mot_de_passe), "le mot de passe ne doit jamais être écrit");

    // The room list arrives through the sync loop.
    let mut salons = premier.salons();
    let liste = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            if !salons.borrow_and_update().is_empty() {
                return salons.borrow().clone();
            }
            salons.changed().await.expect("publication des salons");
        }
    })
    .await
    .expect("aucun salon publié en 30 s");
    println!("   {} salons :", liste.len());
    for s in &liste {
        println!(
            "   - {:<28} vocal={:<5} mp={:<5} soundboard={:<5} en vocal={} activité={}",
            s.name, s.has_voice, s.is_dm, s.is_soundboard, s.voice_users.len(), s.last_activity
        );
    }
    if let Ok(sortie) = std::env::var("SION_TEST_SORTIE_SALONS") {
        std::fs::write(&sortie, serde_json::to_vec_pretty(&liste).unwrap()).unwrap();
        println!("   liste écrite dans {sortie}");
    }

    // One published thread per room.
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while premier.fils_actuels().len() < liste.len() {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("fils non publiés en 30 s");
    // History loaded as the interface would when opening each room (~30
    // displayable messages).
    for salon in &liste {
        premier.charger_historique(&salon.id).await.expect("historique");
    }
    let fils = premier.fils_actuels();
    let total: usize = fils.iter().map(|f| f.messages.len()).sum();
    println!("   {} fils, {total} messages", fils.len());
    // Media: the first of each kind is really served by the core.
    let mut sortes = std::collections::BTreeSet::new();
    for piece in fils.iter().flat_map(|f| &f.messages).flat_map(|m| m.attachments.iter().flatten()) {
        let sorte = piece.mime_type.split('/').next().unwrap_or("").to_owned();
        if !sortes.insert(sorte.clone()) {
            continue;
        }
        for (url, vignette) in [(Some(&piece.url), false), (piece.thumbnail_url.as_ref(), true)] {
            let Some(url) = url else { continue };
            let cle = url.strip_prefix(sion_matrix::PREFIXE_PAR_DEFAUT).expect("URL sion-media").split('?').next().unwrap();
            let octets = premier.media(cle, vignette).await.expect("média servi");
            println!("   {sorte}{} : {} octets, {}", if vignette { " (vignette)" } else { "" }, octets.len(), sion_matrix::type_mime(&octets));
            assert!(!octets.is_empty());
        }
    }
    // Pinned messages: one summary per readable one, never more.
    for fil in fils.iter().filter(|f| !f.epingles.is_empty()) {
        let resumes = premier.epingles(&fil.salon).await.expect("épinglés");
        assert!(resumes.len() <= fil.epingles.len());
        let charges = resumes.iter().filter(|r| r.loaded).count();
        println!("   {} : {} épinglé(s), {} résumé(s) dont {charges} chargé(s)", fil.salon, fil.epingles.len(), resumes.len());
    }
    if let Ok(sortie) = std::env::var("SION_TEST_SORTIE_MESSAGES") {
        std::fs::write(&sortie, serde_json::to_vec_pretty(&fils).unwrap()).unwrap();
        println!("   messages écrits dans {sortie}");
    }
    // With the recovery key of the account (optional), the device becomes
    // verified and the backup decrypts the history again. `recover` imports the
    // existing secrets: nothing is created or replaced.
    if let Ok(cle) = std::env::var("SION_TEST_CLE_RECUPERATION") {
        let avant = premier.fils_actuels().iter().flat_map(|f| &f.messages).filter(|m| m.msgtype.as_deref() == Some("m.encrypted")).count();
        let salons_restaures = premier.restaurer_par_cle(&cle).await.expect("récupération par clé");
        assert!(premier.appareil_verifie().await.unwrap(), "appareil vérifié par la clé");
        let mut apres = avant;
        for _ in 0..60 {
            apres = premier.fils_actuels().iter().flat_map(|f| &f.messages).filter(|m| m.msgtype.as_deref() == Some("m.encrypted")).count();
            if apres < avant {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        println!("   T5 : clé de récupération → vérifié, {salons_restaures} salon(s) restauré(s), indéchiffrables {avant} → {apres}");
    }
    // Soundboard and memes.
    if let Ok(sortie) = std::env::var("SION_TEST_SORTIE_SONS") {
        let resultat = serde_json::json!({ "sons": premier.sons_dans(None).await.expect("sons"), "memes": premier.memes_dans(None).await.expect("memes") });
        std::fs::write(&sortie, serde_json::to_vec_pretty(&resultat).unwrap()).unwrap();
        println!("   soundboard : {} son(s), {} meme(s)", resultat["sons"].as_array().unwrap().len(), resultat["memes"].as_array().unwrap().len());
    }
    // Members and power levels of each room.
    if let Ok(sortie) = std::env::var("SION_TEST_SORTIE_DETAILS") {
        let mut details = Vec::new();
        for salon in &liste {
            let d = premier.details_salon(&salon.id).await.expect("détails du salon");
            details.push(serde_json::json!({ "salon": salon.id, "details": d }));
        }
        std::fs::write(&sortie, serde_json::to_vec_pretty(&details).unwrap()).unwrap();
        println!("   détails écrits dans {sortie}");
    }
    premier.fermer().await; // the application closes
    drop(premier);

    // 2. Resuming at the next start, without a password.
    let second = CoeurMatrix::nouveau(dossier.path().to_path_buf(), "Sion — test T0", coffre.clone());
    assert!(second.reprendre().await.expect("reprise"), "la session aurait dû être reprise");
    // At the next start, the rooms come back from the local store.
    let mut salons = second.salons();
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while salons.borrow_and_update().is_empty() {
            salons.changed().await.unwrap();
        }
    })
    .await
    .expect("salons non republiés après reprise");
    println!("2b. salons republiés après reprise : {}", second.salons_actuels().len());
    match second.etat_actuel() {
        EtatConnexion::Connecte { appareil: repris, .. } => {
            assert_eq!(repris, appareil, "la reprise doit garder le même appareil");
            println!("2. repris sans mot de passe : même appareil {repris}");
        }
        autre => panic!("état après reprise : {autre:?}"),
    }

    // 3. Signing out: device deleted, session erased.
    second.deconnecter().await.expect("déconnexion");
    assert_eq!(second.etat_actuel(), EtatConnexion::Deconnecte);
    assert!(!dossier.path().join("session.json").exists());
    drop(second);
    println!("3. déconnecté, session effacée");

    // 4. Nothing left to resume.
    let troisieme = CoeurMatrix::nouveau(dossier.path().to_path_buf(), "Sion — test T0", coffre);
    assert!(!troisieme.reprendre().await.expect("reprise vide"));
    println!("4. reprise impossible après déconnexion : correct");
}
