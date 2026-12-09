//! Adresses et plan de migration d'un Espace, sans réseau ni compte.
//!
//! Porté de `src/utils/espaces.ts::adresseEspace` et des règles de reprise de
//! `GestionEspaces.tsx` (`creer`) : la saisie d'un lien reste locale, aucun GET
//! n'est fait sur l'adresse reçue.

use serde_json::Value;
use std::collections::HashSet;

/// Borne de la saisie : un lien de partage réel tient largement dedans.
pub const MAX_ADRESSE_OCTETS: usize = 4096;
/// Page d'invitation de Sion (`web/join`, GitHub Pages) : même fragment que
/// matrix.to (`#/!salon:serveur?via=…`), Sion Client proposé d'abord.
pub const LIEN_SION: &str = "https://join.sionchat.fr/";
/// Un lien légitime porte quelques serveurs de routage, pas une liste infinie.
pub const MAX_VIA: usize = 32;
/// Le recadrage produit un carré 256 px : cette borne reste volontairement
/// petite tout en couvrant un JPEG de qualité maximale.
pub const MAX_LOGO_OCTETS: usize = 512 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdresseEspace {
    pub adresse: String,
    pub via: Vec<String>,
}

const INVALIDE: &str = "spaces.invalidAddress";

/// Décode une adresse saisie, sans jamais contacter le lien : liens
/// `matrix.to` ou de la page Sion, URI `matrix:` ou `sion:`, alias `#…` ou
/// ID opaque `!…` (v12). Un lien vers un message ouvre son salon : la partie
/// événement (`/$evt`, `/e/evt`) est ignorée.
pub fn adresse_espace(entree: &str) -> Result<AdresseEspace, &'static str> {
    if entree.len() > MAX_ADRESSE_OCTETS {
        return Err(INVALIDE);
    }
    let texte = entree.trim();
    let page = texte
        .strip_prefix("https://matrix.to/")
        .or_else(|| texte.strip_prefix(LIEN_SION));
    let uri = texte
        .strip_prefix("matrix:")
        .or_else(|| texte.strip_prefix("sion:"));
    let (adresse, via) = if let Some(reste) = page {
        let (_, fragment) = reste.split_once('#').ok_or(INVALIDE)?;
        let fragment = fragment.strip_prefix('/').unwrap_or(fragment);
        let (chemin, requete) = fragment
            .split_once('?')
            .map_or((fragment, ""), |(chemin, requete)| (chemin, requete));
        let chemin = chemin.split('/').next().unwrap_or_default();
        (decoder(chemin).ok_or(INVALIDE)?, via_requete(requete)?)
    } else if let Some(reste) = uri {
        let (chemin, requete) = reste
            .split_once('?')
            .map_or((reste, ""), |(chemin, requete)| (chemin, requete));
        let mut morceaux = chemin.split('/');
        let genre = morceaux.next().unwrap_or_default();
        let cible = decoder(morceaux.next().ok_or(INVALIDE)?).ok_or(INVALIDE)?;
        // `matrix:roomid/x/e/evt` : seul le salon compte, et rien d'autre
        // qu'un événement ne peut suivre.
        match (morceaux.next(), morceaux.next(), morceaux.next()) {
            (None, _, _) | (Some("e"), Some(_), None) => {}
            _ => return Err(INVALIDE),
        }
        let adresse = match genre {
            "r" => format!("#{cible}"),
            "roomid" => format!("!{cible}"),
            _ => return Err(INVALIDE),
        };
        (adresse, via_requete(requete)?)
    } else {
        (texte.to_owned(), Vec::new())
    };
    valider(adresse, via)
}

/// `URLSearchParams` : `+` vaut une espace, et `%…` est strict (comme
/// `decodeURIComponent`, qui lève sur un échappement invalide).
fn via_requete(texte: &str) -> Result<Vec<String>, &'static str> {
    let mut via = Vec::new();
    for morceau in texte.split('&').filter(|morceau| !morceau.is_empty()) {
        let (cle, valeur) = morceau.split_once('=').unwrap_or((morceau, ""));
        if decoder(cle).ok_or(INVALIDE)? != "via" {
            continue;
        }
        let valeur = valeur.replace('+', " ");
        via.push(decoder(&valeur).ok_or(INVALIDE)?);
        if via.len() > MAX_VIA {
            return Err(INVALIDE);
        }
    }
    Ok(via)
}

fn decoder(texte: &str) -> Option<String> {
    let octets = texte.as_bytes();
    let mut sortie = Vec::with_capacity(octets.len());
    let mut index = 0;
    while index < octets.len() {
        if octets[index] == b'%' {
            let haut = hexadécimal(*octets.get(index + 1)?)?;
            let bas = hexadécimal(*octets.get(index + 2)?)?;
            sortie.push(haut * 16 + bas);
            index += 3;
        } else {
            sortie.push(octets[index]);
            index += 1;
        }
    }
    String::from_utf8(sortie).ok()
}

fn hexadécimal(octet: u8) -> Option<u8> {
    match octet {
        b'0'..=b'9' => Some(octet - b'0'),
        b'a'..=b'f' => Some(octet - b'a' + 10),
        b'A'..=b'F' => Some(octet - b'A' + 10),
        _ => None,
    }
}

fn valider(adresse: String, via: Vec<String>) -> Result<AdresseEspace, &'static str> {
    let mut caracteres = adresse.chars();
    let marque = caracteres.next();
    let reste = caracteres.as_str();
    if !matches!(marque, Some('!') | Some('#')) || reste.is_empty() {
        return Err(INVALIDE);
    }
    if reste
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '/' | '?'))
    {
        return Err(INVALIDE);
    }
    // Un alias exige un nom local et son serveur, tous deux non vides ;
    // un ID opaque v12 n'a pas de domaine, mais un domaine présent doit
    // lui aussi être non vide.
    match marque {
        Some('#') => match reste.split_once(':') {
            Some((nom, serveur)) if !nom.is_empty() && !serveur.is_empty() => {}
            _ => return Err(INVALIDE),
        },
        Some('!') => {
            if let Some((opaque, serveur)) = reste.split_once(':') {
                if opaque.is_empty() || serveur.is_empty() {
                    return Err(INVALIDE);
                }
            }
        }
        _ => {}
    }
    let mut vus = HashSet::new();
    let mut propres = Vec::with_capacity(via.len());
    for serveur in via {
        if serveur.is_empty()
            || serveur.len() > 255
            || serveur
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '@'))
        {
            return Err(INVALIDE);
        }
        if vus.insert(serveur.clone()) {
            propres.push(serveur);
        }
    }
    Ok(AdresseEspace {
        adresse,
        via: propres,
    })
}

/// Un salon retenu pour la migration, avec sa règle d'accès et ses membres.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SalonMigration {
    pub salon: String,
    pub public: bool,
    pub membres: Vec<String>,
}

/// Ordre des rattachements et invitations à envoyer à l'Espace créé.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanMigration {
    pub liens: Vec<String>,
    pub invitations: Vec<String>,
}

pub fn plan_migration(
    salons: &[SalonMigration],
    bibliotheque: Option<&SalonMigration>,
    moi: &str,
) -> PlanMigration {
    let mut plan = PlanMigration::default();
    let mut liens = HashSet::new();
    let mut invites = HashSet::new();
    for salon in salons {
        if !salon.salon.is_empty() && liens.insert(salon.salon.clone()) {
            plan.liens.push(salon.salon.clone());
        }
    }
    // Comme `GestionEspaces.tsx` : seuls les salons publics amènent leurs
    // membres, la bibliothèque reprise amène les siens dans tous les cas.
    for salon in salons.iter().filter(|salon| salon.public) {
        ajouter_invitations(&mut plan.invitations, &mut invites, &salon.membres, moi);
    }
    if let Some(bibliotheque) = bibliotheque {
        ajouter_invitations(
            &mut plan.invitations,
            &mut invites,
            &bibliotheque.membres,
            moi,
        );
    }
    plan
}

fn ajouter_invitations(
    invitations: &mut Vec<String>,
    vus: &mut HashSet<String>,
    membres: &[String],
    moi: &str,
) {
    for membre in membres {
        if !membre.is_empty() && membre != moi && vus.insert(membre.clone()) {
            invitations.push(membre.clone());
        }
    }
}

pub fn logo_jpeg(octets: &[u8]) -> Result<(), &'static str> {
    if octets.len() < 4
        || octets.len() > MAX_LOGO_OCTETS
        || !octets.starts_with(&[0xFF, 0xD8, 0xFF])
        || !octets.ends_with(&[0xFF, 0xD9])
    {
        return Err("gpui.ui.image_unreadable");
    }
    Ok(())
}

/// Invitations d'un Espace créé ou repris : `join`/`invite` sont déjà obtenus
/// (une nouvelle invitation serait du bruit), un `ban` est renvoyé à part car
/// l'invitation échouerait et l'utilisateur doit connaître la cause.
pub fn invitations_apres_creation(
    etats: &[sion_matrix::EtatSalon],
    invitations: &[String],
) -> (Vec<String>, Vec<String>) {
    let mut connus = HashSet::new();
    let mut bannis = HashSet::new();
    for etat in etats {
        match etat.content.get("membership").and_then(Value::as_str) {
            Some("join" | "invite") => {
                connus.insert(etat.state_key.as_str());
            }
            Some("ban") => {
                bannis.insert(etat.state_key.as_str());
            }
            _ => {}
        }
    }
    let mut envoyer = Vec::new();
    let mut bannis_presents = Vec::new();
    for membre in invitations {
        if connus.contains(membre.as_str()) {
            continue;
        }
        if bannis.contains(membre.as_str()) {
            bannis_presents.push(membre.clone());
            continue;
        }
        envoyer.push(membre.clone());
    }
    (envoyer, bannis_presents)
}

#[cfg(test)]
mod tests {
    use super::{
        adresse_espace, invitations_apres_creation, logo_jpeg, plan_migration, AdresseEspace,
        PlanMigration, SalonMigration, MAX_LOGO_OCTETS,
    };

    fn adresse(entree: &str) -> AdresseEspace {
        adresse_espace(entree).unwrap_or_else(|_| panic!("{entree:?} devrait être accepté"))
    }

    fn rejet(entree: &str) {
        assert_eq!(
            adresse_espace(entree),
            Err("spaces.invalidAddress"),
            "{entree:?} devrait être refusé"
        );
    }

    #[test]
    fn les_invitations_ignorent_joint_et_invite_et_signalent_un_banni() {
        let etat = |id: &str, membership: &str| sion_matrix::EtatSalon {
            state_key: id.into(),
            content: serde_json::json!({ "membership": membership }),
            sender: None,
        };
        let etats = vec![
            etat("@joint:hs", "join"),
            etat("@invite:hs", "invite"),
            etat("@banni:hs", "ban"),
            etat("@parti:hs", "leave"),
        ];
        let invitations: Vec<String> = [
            "@joint:hs",
            "@invite:hs",
            "@banni:hs",
            "@parti:hs",
            "@nouveau:hs",
        ]
        .iter()
        .map(|id| (*id).to_owned())
        .collect();
        let (envoyer, bannis) = invitations_apres_creation(&etats, &invitations);
        assert_eq!(envoyer, ["@parti:hs", "@nouveau:hs"]);
        assert_eq!(bannis, ["@banni:hs"]);
        // Une lecture d'états vide ne doit jamais perdre une invitation.
        let (tous, aucun) = invitations_apres_creation(&[], &invitations);
        assert_eq!(tous.len(), invitations.len());
        assert!(aucun.is_empty());
    }

    #[test]
    fn matrix_to_garde_les_via_et_les_id_opaques_v12() {
        let obtenu = adresse(
            "https://matrix.to/#/%21Opaque?via=sionchat.fr&via=team.example&via=sionchat.fr",
        );
        assert_eq!(obtenu.adresse, "!Opaque");
        assert_eq!(obtenu.via, ["sionchat.fr", "team.example"]);
    }

    #[test]
    fn accepte_un_serveur_international_et_un_port() {
        let obtenu = adresse(
            "https://matrix.to/#/%23%C3%A9quipe%3Aserveur.example%3A8448?via=relais.example%3A8448",
        );
        assert_eq!(obtenu.adresse, "#équipe:serveur.example:8448");
        assert_eq!(obtenu.via, ["relais.example:8448"]);
        assert_eq!(
            adresse("#équipe:serveur.example:8448").adresse,
            "#équipe:serveur.example:8448"
        );
    }

    #[test]
    fn alias_brut_et_matrix_roomid() {
        assert_eq!(
            adresse("#equipe:autre.example").adresse,
            "#equipe:autre.example"
        );
        assert_eq!(
            adresse("matrix:roomid/Opaque?via=remote.example"),
            AdresseEspace {
                adresse: "!Opaque".into(),
                via: vec!["remote.example".into()],
            }
        );
        assert_eq!(adresse("!opaqueV12").adresse, "!opaqueV12");
    }

    #[test]
    fn matrix_r_donne_un_alias() {
        let obtenu = adresse("matrix:r/equipe%3Aexemple.org?via=a.example");
        assert_eq!(obtenu.adresse, "#equipe:exemple.org");
        assert_eq!(obtenu.via, ["a.example"]);
    }

    #[test]
    fn decode_le_pour_cent_et_refuse_le_malforme() {
        assert_eq!(
            adresse("https://matrix.to/#/%23%C3%A9quipe%3Aexemple.org").adresse,
            "#équipe:exemple.org"
        );
        rejet("https://matrix.to/#/%ZZ");
        rejet("https://matrix.to/#/%2");
    }

    #[test]
    fn ordre_des_via_conserve_et_dedoublonne() {
        assert_eq!(
            adresse("https://matrix.to/#/!x:y?via=b.example&via=a.example&via=b.example").via,
            ["b.example", "a.example"]
        );
    }

    #[test]
    fn page_sion_schema_sion_et_liens_vers_un_message() {
        let attendu = AdresseEspace {
            adresse: "!78kro:sionchat.fr".into(),
            via: vec!["sionchat.fr".into()],
        };
        for entree in [
            "https://join.sionchat.fr/#/!78kro:sionchat.fr?via=sionchat.fr",
            "https://join.sionchat.fr/#/%2178kro%3Asionchat.fr?via=sionchat.fr",
            "https://join.sionchat.fr/#/!78kro:sionchat.fr/$evenement?via=sionchat.fr",
            "https://matrix.to/#/!78kro:sionchat.fr/%24evenement?via=sionchat.fr",
            "sion:roomid/78kro:sionchat.fr?via=sionchat.fr&action=join",
            "matrix:roomid/78kro:sionchat.fr/e/evenement?via=sionchat.fr",
            // Bouton « Ouvrir dans Sion » de join.sionchat.fr (web/join/app.js).
            "sion:roomid/78kro%3Asionchat.fr?action=join&via=sionchat.fr",
            "sion:roomid/78kro%3Asionchat.fr/e/evenement?action=join&via=sionchat.fr",
        ] {
            assert_eq!(adresse(entree), attendu, "{entree}");
        }
        assert_eq!(adresse("sion:r/equipe:sionchat.fr").adresse, "#equipe:sionchat.fr");
        assert_eq!(
            adresse("sion:r/equipe%3Asionchat.fr?action=join&via=sionchat.fr").adresse,
            "#equipe:sionchat.fr"
        );
        for entree in [
            "sion:u/@a:b",
            "matrix:roomid/x:y/e",
            "matrix:roomid/x:y/e/evt/plus",
            "matrix:roomid/x:y/autre/evt",
            "https://join.sionchat.fr/",
            "https://join.sionchat.fr/#/",
        ] {
            rejet(entree);
        }
    }

    #[test]
    fn rejette_les_url_etrangeres_et_identifiants_incomplets() {
        for entree in [
            "https://example.com/space",
            "#equipe",
            "#equipe:",
            "#:serveur",
            "!abc:",
            "",
            "!abc?commande=true",
            "https://matrix.to/#/!abc?via=a/b",
            "https://matrix.to/#/!abc?via=",
            "matrix:u/@a:b",
            "matrix:r/",
            "!",
        ] {
            rejet(entree);
        }
    }

    #[test]
    fn borne_la_saisie_et_le_nombre_de_via() {
        let long = format!("#a:{}", "x".repeat(5000));
        rejet(&long);
        let mut query = String::from("https://matrix.to/#/!abc:exemple");
        for index in 0..33 {
            query.push_str(if index == 0 { "?" } else { "&" });
            query.push_str(&format!("via=s{index}.example"));
        }
        rejet(&query);
    }

    fn salon(id: &str, public: bool, membres: &[&str]) -> SalonMigration {
        SalonMigration {
            salon: id.into(),
            public,
            membres: membres.iter().map(|membre| (*membre).into()).collect(),
        }
    }

    #[test]
    fn plan_migre_dans_l_ordre_et_invite_publics_plus_bibliotheque() {
        let salons = [
            salon("!un:exemple", true, &["@moi:exemple", "@a:exemple"]),
            salon("!deux:exemple", false, &["@prive:exemple"]),
            salon("!un:exemple", true, &["@b:exemple"]),
        ];
        let bibliotheque = salon(
            "!biblio:exemple",
            false,
            &["@moi:exemple", "@a:exemple", "@bib:exemple"],
        );
        let plan = plan_migration(&salons, Some(&bibliotheque), "@moi:exemple");
        assert_eq!(plan.liens, ["!un:exemple", "!deux:exemple"]);
        assert_eq!(
            plan.invitations,
            ["@a:exemple", "@b:exemple", "@bib:exemple"]
        );
    }

    #[test]
    fn plan_sans_bibliotheque_ni_membre_public() {
        let salons = [salon("!prive:exemple", false, &["@x:exemple"])];
        assert_eq!(
            plan_migration(&salons, None, "@moi:exemple"),
            PlanMigration {
                liens: vec!["!prive:exemple".into()],
                invitations: vec![],
            }
        );
    }

    #[test]
    fn logo_accepte_un_jpeg_borne_et_refuse_le_reste() {
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0xFF, 0xD9];
        assert_eq!(logo_jpeg(&jpeg), Ok(()));
        assert_eq!(logo_jpeg(&[]), Err("gpui.ui.image_unreadable"));
        assert_eq!(logo_jpeg(&[0, 1, 2, 3]), Err("gpui.ui.image_unreadable"));
        let mut gros = vec![0xFF, 0xD8, 0xFF];
        gros.resize(MAX_LOGO_OCTETS + 1, 0);
        assert_eq!(logo_jpeg(&gros), Err("gpui.ui.image_unreadable"));
    }
}
