//! The phone of `build-scripts/check-gpui-qr-login.py`, against a DISPOSABLE
//! server: creates an account and its keys, receives in hexadecimal the QR code
//! read on the computer screen, then prints the code and the page to accept.
#![recursion_limit = "256"]
use std::sync::Arc;
use std::time::Duration;

use sion_matrix::{CoeurMatrix, CoffreMemoire, DemandeInscription, SuiviAutorisation};

#[tokio::main]
async fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [serveur, jeton, nom, mdp] = arguments.as_slice() else { panic!("serveur, jeton, nom, mot de passe") };
    assert!(serveur.starts_with("http://127.0.0.1:"), "serveur jetable local seulement");
    let dossier = std::env::temp_dir().join(format!("sion-telephone-{}", std::process::id()));
    let telephone = Arc::new(CoeurMatrix::nouveau(dossier.clone(), "Sion banc (téléphone)", Arc::new(CoffreMemoire::default())));
    telephone.inscrire(serveur, DemandeInscription::par_jeton(nom, mdp, jeton)).await.expect("inscription");
    telephone.amorcer(Some(mdp)).await.expect("clés du compte");
    println!("PRET");

    let ligne = tokio::task::spawn_blocking(|| std::io::stdin().lines().next().unwrap().unwrap()).await.unwrap();
    let octets: Vec<u8> = (0..ligne.len()).step_by(2).map(|i| u8::from_str_radix(&ligne[i..i + 2], 16).unwrap()).collect();
    let mut suivi = telephone.suivi_autorisation();
    tokio::spawn(async move {
        while suivi.changed().await.is_ok() {
            match suivi.borrow_and_update().clone() {
                SuiviAutorisation::Code { code } => println!("CODE {code}"),
                SuiviAutorisation::Page { url } => println!("PAGE {url}"),
                _ => {}
            }
        }
    });
    let resultat = tokio::time::timeout(Duration::from_secs(120), telephone.autoriser_par_qr(&octets)).await;
    println!("FIN {resultat:?}");
    let _ = telephone.deconnecter().await;
    let _ = std::fs::remove_dir_all(dossier);
}
