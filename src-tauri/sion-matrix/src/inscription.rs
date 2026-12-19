//! Inscription sur invitation, commune à l'ordinateur et à Android.
//!
//! - **Mode d'inscription** : ce que les étapes annoncées par le serveur
//!   permettent à Sion. Le serveur peut proposer plusieurs suites d'étapes ;
//!   la première que Sion sait mener l'emporte, une suite sans token avant une
//!   suite à token.
//! - **Lien d'invitation** : page Sion (ou schéma `sion:`) qui porte le
//!   serveur, un token d'inscription et, au besoin, l'Espace à rejoindre une
//!   fois le compte validé. Tout passe après le `#` : le navigateur ne
//!   l'envoie jamais au serveur de la page, le token n'apparaît dans aucun
//!   journal web. Le chemin `/inscription` est le seul que l'app Android
//!   réclame (App Links) : les liens de salon (`/#/…`), qu'elle n'ouvre pas,
//!   restent au navigateur.
//!
//! Continuwuity n'offre l'étape du token que tant qu'un token valide existe :
//! un serveur « fermé » alors qu'on tient une invitation veut dire que cette
//! invitation a déjà servi, a expiré ou a été révoquée.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Page d'invitation de Sion (`web/join`).
pub const PAGE_INVITATION: &str = "https://join.sionchat.fr/";
/// Chemin de la page d'inscription, et de l'URI `sion:inscription?…`.
const CHEMIN: &str = "inscription";
/// Étape du token d'inscription (spec Matrix 1.2).
pub const ETAPE_TOKEN: &str = "m.login.registration_token";
/// Étape vide qui clôt une suite.
pub const ETAPE_FACTICE: &str = "m.login.dummy";
/// Étape du captcha de Google, que seule l'app Android sait afficher.
pub const ETAPE_CAPTCHA: &str = "m.login.recaptcha";
/// Un lien réel tient en quelques centaines d'octets.
const MAX_LIEN_OCTETS: usize = 2048;

/// Ce que Sion peut faire sur un serveur pour créer un compte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RegimeInscription {
    /// Une suite d'étapes sans token suffit.
    Libre,
    /// Toutes les suites que Sion sait mener demandent un token.
    Jeton,
    /// Le serveur refuse les nouveaux comptes.
    Fermee,
    /// Les suites demandent une étape que Sion ne mène pas (e-mail,
    /// conditions d'utilisation, captcha sur ordinateur).
    NonPrise,
}

/// Mode retenu et étapes de la suite choisie, dans l'ordre du serveur.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModeInscription {
    pub regime: RegimeInscription,
    pub etapes: Vec<String>,
}

/// Mode d'inscription d'après les suites annoncées (`flows`) et le refus du
/// serveur (`disabled`). `connues` liste les étapes que l'appelant sait
/// franchir : l'ordinateur ne sait pas afficher de captcha, Android si.
pub fn mode_inscription(flows: &Value, disabled: bool, connues: &[&str]) -> ModeInscription {
    let fermee = ModeInscription { regime: RegimeInscription::Fermee, etapes: Vec::new() };
    if disabled {
        return fermee;
    }
    let suites = flows.as_array().map(Vec::as_slice).unwrap_or_default();
    if suites.is_empty() {
        return fermee;
    }
    let mut avec_token: Option<Vec<String>> = None;
    for suite in suites {
        let etapes: Vec<String> = suite["stages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        if !etapes.iter().all(|etape| etape == ETAPE_TOKEN || connues.contains(&etape.as_str())) {
            continue;
        }
        if !etapes.iter().any(|etape| etape == ETAPE_TOKEN) {
            return ModeInscription { regime: RegimeInscription::Libre, etapes };
        }
        avec_token.get_or_insert(etapes);
    }
    match avec_token {
        Some(etapes) => ModeInscription { regime: RegimeInscription::Jeton, etapes },
        None => ModeInscription { regime: RegimeInscription::NonPrise, etapes: Vec::new() },
    }
}

/// Invitation à créer un compte.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    /// Nom du serveur (`sionchat.fr`), jamais une URL.
    pub serveur: String,
    /// Token d'inscription.
    pub jeton: String,
    /// Espace à rejoindre une fois le compte validé : `!id:serveur`, `!id`
    /// (salons v12, sans serveur) ou alias.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub espace: Option<String>,
    /// Échéance affichée, en secondes UNIX. Indicative : c'est la révocation
    /// du token par un admin qui la rend effective.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expire: Option<i64>,
}

impl Invitation {
    /// Lien de la page Sion, à partager.
    pub fn lien(&self) -> String {
        format!("{PAGE_INVITATION}{CHEMIN}#{}", self.requete())
    }

    /// Lien qui ouvre Sion sur ordinateur (bouton de la page).
    pub fn lien_sion(&self) -> String {
        format!("sion:{CHEMIN}?{}", self.requete())
    }

    fn requete(&self) -> String {
        let mut requete = format!("serveur={}&jeton={}", encoder(&self.serveur), encoder(&self.jeton));
        if let Some(espace) = &self.espace {
            requete.push_str(&format!("&espace={}", encoder(espace)));
        }
        if let Some(expire) = self.expire {
            requete.push_str(&format!("&expire={expire}"));
        }
        requete
    }

    /// L'invitation reste-t-elle valable à `maintenant` (secondes UNIX) ?
    pub fn expiree(&self, maintenant: i64) -> bool {
        self.expire.is_some_and(|expire| expire <= maintenant)
    }
}

/// Invitation lue dans un lien de la page Sion ou un lien `sion:`. Rien n'est
/// contacté : un texte qui n'en est pas une, ou dont un champ est douteux,
/// rend `None`.
pub fn lire_invitation(texte: &str) -> Option<Invitation> {
    let texte = texte.trim();
    if texte.len() > MAX_LIEN_OCTETS {
        return None;
    }
    let requete = if let Some(reste) = sans_prefixe(texte, PAGE_INVITATION) {
        let reste = sans_prefixe(reste, CHEMIN)?;
        let reste = reste.strip_prefix('/').unwrap_or(reste);
        reste.strip_prefix('#')?
    } else if let Some(reste) = sans_prefixe(texte, "sion:") {
        let reste = reste.strip_prefix("//").unwrap_or(reste);
        reste.strip_prefix(CHEMIN)?.strip_prefix('?')?
    } else {
        return None;
    };
    let (mut serveur, mut jeton, mut espace, mut expire) = (None, None, None, None);
    for morceau in requete.split('&').filter(|morceau| !morceau.is_empty()) {
        let (cle, valeur) = morceau.split_once('=').unwrap_or((morceau, ""));
        let valeur = decoder(&valeur.replace('+', " "))?;
        match cle {
            "serveur" => serveur = Some(valeur),
            "jeton" => jeton = Some(valeur),
            "espace" => espace = Some(valeur),
            "expire" => expire = Some(valeur.parse::<i64>().ok().filter(|expire| *expire > 0)?),
            _ => {}
        }
    }
    let invitation = Invitation { serveur: serveur?, jeton: jeton?, espace, expire };
    (serveur_valide(&invitation.serveur)
        && jeton_valide(&invitation.jeton)
        && invitation.espace.as_deref().is_none_or(espace_valide))
    .then_some(invitation)
}

/// Le texte est-il un lien d'invitation à créer un compte ?
pub fn est_invitation(texte: &str) -> bool {
    lire_invitation(texte).is_some()
}

fn sans_prefixe<'a>(texte: &'a str, prefixe: &str) -> Option<&'a str> {
    (texte.len() >= prefixe.len()
        && texte.is_char_boundary(prefixe.len())
        && texte[..prefixe.len()].eq_ignore_ascii_case(prefixe))
    .then(|| &texte[prefixe.len()..])
}

/// Nom de serveur Matrix : nom d'hôte ou IP, port facultatif.
fn serveur_valide(serveur: &str) -> bool {
    (1..=255).contains(&serveur.len())
        && !serveur.starts_with(['.', '-', ':'])
        && serveur.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
}

/// Token d'inscription : `[A-Za-z0-9._~-]`, 64 caractères au plus (spec).
pub fn jeton_valide(jeton: &str) -> bool {
    (1..=64).contains(&jeton.len())
        && jeton.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '-'))
}

/// Alias `#nom:serveur`, ou ID de salon `!id:serveur` ou `!id` : depuis la
/// version 12, l'ID d'un salon n'a plus de serveur.
fn espace_valide(espace: &str) -> bool {
    let complet = |(nom, serveur): (&str, &str)| !nom.is_empty() && !serveur.is_empty();
    (2..=255).contains(&espace.len())
        && !espace.chars().any(|c| c.is_whitespace() || c.is_control())
        && match (espace.strip_prefix('#'), espace.strip_prefix('!')) {
            (Some(alias), _) => alias.split_once(':').is_some_and(complet),
            (_, Some(id)) => id.split_once(':').is_none_or(complet),
            _ => false,
        }
}

/// Encodage d'une valeur de requête : tout sauf les caractères non réservés.
fn encoder(texte: &str) -> String {
    let mut sortie = String::with_capacity(texte.len());
    for octet in texte.bytes() {
        if octet.is_ascii_alphanumeric() || matches!(octet, b'-' | b'.' | b'_' | b'~') {
            sortie.push(octet as char);
        } else {
            sortie.push_str(&format!("%{octet:02X}"));
        }
    }
    sortie
}

/// Décodage strict, comme `decodeURIComponent` : un échappement invalide
/// rend `None`.
fn decoder(texte: &str) -> Option<String> {
    let octets = texte.as_bytes();
    let mut sortie = Vec::with_capacity(octets.len());
    let mut index = 0;
    while index < octets.len() {
        if octets[index] == b'%' {
            let haut = (*octets.get(index + 1)? as char).to_digit(16)?;
            let bas = (*octets.get(index + 2)? as char).to_digit(16)?;
            sortie.push((haut * 16 + bas) as u8);
            index += 3;
        } else {
            sortie.push(octets[index]);
            index += 1;
        }
    }
    String::from_utf8(sortie).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ORDINATEUR: [&str; 1] = [ETAPE_FACTICE];
    const ANDROID: [&str; 2] = [ETAPE_FACTICE, ETAPE_CAPTCHA];

    #[test]
    fn le_mode_suit_les_suites_que_sion_sait_mener() {
        let token = json!([{ "stages": [ETAPE_TOKEN] }]);
        assert_eq!(mode_inscription(&token, false, &ORDINATEUR).regime, RegimeInscription::Jeton);
        let libre = json!([{ "stages": [ETAPE_FACTICE] }, { "stages": [ETAPE_TOKEN] }]);
        assert_eq!(mode_inscription(&libre, false, &ORDINATEUR), ModeInscription { regime: RegimeInscription::Libre, etapes: vec![ETAPE_FACTICE.into()] });
        let courriel = json!([{ "stages": ["m.login.email.identity"] }]);
        assert_eq!(mode_inscription(&courriel, false, &ANDROID).regime, RegimeInscription::NonPrise);
        assert_eq!(mode_inscription(&token, true, &ORDINATEUR).regime, RegimeInscription::Fermee);
        assert_eq!(mode_inscription(&json!([]), false, &ORDINATEUR).regime, RegimeInscription::Fermee);
        assert_eq!(mode_inscription(&Value::Null, false, &ORDINATEUR).regime, RegimeInscription::Fermee);
    }

    #[test]
    fn le_captcha_ne_compte_que_pour_qui_sait_l_afficher() {
        let mixte = json!([{ "stages": [ETAPE_CAPTCHA] }, { "stages": [ETAPE_TOKEN, ETAPE_FACTICE] }]);
        assert_eq!(
            mode_inscription(&mixte, false, &ORDINATEUR),
            ModeInscription { regime: RegimeInscription::Jeton, etapes: vec![ETAPE_TOKEN.into(), ETAPE_FACTICE.into()] }
        );
        assert_eq!(
            mode_inscription(&mixte, false, &ANDROID),
            ModeInscription { regime: RegimeInscription::Libre, etapes: vec![ETAPE_CAPTCHA.into()] }
        );
        // Android ne regardait que la première suite : un serveur qui propose
        // l'e-mail d'abord et le token ensuite reste ouvert au token.
        let courriel_puis_token = json!([{ "stages": ["m.login.email.identity"] }, { "stages": [ETAPE_TOKEN] }]);
        assert_eq!(mode_inscription(&courriel_puis_token, false, &ANDROID).regime, RegimeInscription::Jeton);
    }

    fn invitation() -> Invitation {
        Invitation { serveur: "sionchat.fr".into(), jeton: "k7Qx9_a-b.c~d".into(), espace: Some("!abc:sionchat.fr".into()), expire: Some(1_798_000_000) }
    }

    #[test]
    fn un_lien_se_relit_a_l_identique() {
        let invitation = invitation();
        let lien = invitation.lien();
        assert_eq!(lien, "https://join.sionchat.fr/inscription#serveur=sionchat.fr&jeton=k7Qx9_a-b.c~d&espace=%21abc%3Asionchat.fr&expire=1798000000");
        assert_eq!(lire_invitation(&lien), Some(invitation.clone()));
        let barre = lien.replace("inscription#", "inscription/#");
        assert_eq!(lire_invitation(&barre), Some(invitation.clone()));
        assert_eq!(invitation.lien_sion(), "sion:inscription?serveur=sionchat.fr&jeton=k7Qx9_a-b.c~d&espace=%21abc%3Asionchat.fr&expire=1798000000");
        assert_eq!(lire_invitation(&invitation.lien_sion()), Some(invitation.clone()));
        assert_eq!(lire_invitation(&format!("  {lien}\n")), Some(invitation.clone()));
        let simple = Invitation { espace: None, expire: None, ..invitation };
        assert_eq!(lire_invitation(&simple.lien()), Some(simple));
    }

    #[test]
    fn un_espace_v12_sans_serveur_est_accepte() {
        let v12 = Invitation { espace: Some("!Qx7kP2mZ9aBcDeFgHiJkLmNoPqRsTuVwXyZ0123456_-".into()), ..invitation() };
        assert_eq!(lire_invitation(&v12.lien()), Some(v12.clone()));
        assert_eq!(lire_invitation(&v12.lien_sion()), Some(v12.clone()));
        // Recopié depuis la barre d'adresse, le « ! » arrive souvent non encodé.
        let recopie = v12.lien().replace("%21", "!");
        assert_eq!(lire_invitation(&recopie), Some(v12));
        let alias = Invitation { espace: Some("#jeux:sionchat.fr".into()), ..invitation() };
        assert_eq!(lire_invitation(&alias.lien()), Some(alias));
    }

    #[test]
    fn les_autres_liens_et_les_champs_douteux_sont_refuses() {
        for texte in [
            "https://join.sionchat.fr/#/!salon:sionchat.fr?via=sionchat.fr",
            "https://join.sionchat.fr/inscription#serveur=sionchat.fr",
            "https://join.sionchat.fr/inscription#jeton=abc",
            "https://join.sionchat.fr/inscription#serveur=https%3A%2F%2Fsionchat.fr&jeton=abc",
            "https://join.sionchat.fr/inscription#serveur=sionchat.fr&jeton=a%20b",
            "https://join.sionchat.fr/inscription#serveur=sionchat.fr&jeton=abc&espace=salon",
            "https://join.sionchat.fr/inscription#serveur=sionchat.fr&jeton=abc&espace=%21",
            "https://join.sionchat.fr/inscription#serveur=sionchat.fr&jeton=abc&espace=%21abc%3A",
            "https://join.sionchat.fr/inscription#serveur=sionchat.fr&jeton=abc&espace=%23jeux",
            "https://join.sionchat.fr/inscription#serveur=sionchat.fr&jeton=abc&espace=%23%3Asionchat.fr",
            "https://join.sionchat.fr/inscription#serveur=sionchat.fr&jeton=abc&expire=demain",
            "https://join.sionchat.fr/inscription#serveur=sionchat.fr&jeton=%ZZ",
            // Le token dans la requête partirait au serveur de la page.
            "https://join.sionchat.fr/inscription?serveur=sionchat.fr&jeton=abc",
            "https://join.sionchat.fr/inscriptions#serveur=sionchat.fr&jeton=abc",
            "https://exemple.fr/inscription#serveur=sionchat.fr&jeton=abc",
            "sion:r/salon:sionchat.fr",
            "",
        ] {
            assert_eq!(lire_invitation(texte), None, "{texte}");
        }
        let long = format!("https://join.sionchat.fr/inscription#serveur=sionchat.fr&jeton={}", "a".repeat(65));
        assert_eq!(lire_invitation(&long), None);
    }

    #[test]
    fn l_echeance_est_indicative() {
        let invitation = invitation();
        assert!(!invitation.expiree(1_797_999_999));
        assert!(invitation.expiree(1_798_000_000));
        assert!(!Invitation { expire: None, ..invitation }.expiree(i64::MAX));
    }
}
