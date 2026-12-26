//! Invitation link to create an account, shared by the computer and Android.
//! What the server offers to come in is in `entree.rs`.
//!
//! - **Invitation link**: Sion page (or `sion:` scheme) that carries the
//!   server, a registration token and, when needed, the space to join once the
//!   account is approved. Everything goes after the `#`: the browser never
//!   sends it to the server of the page, and the token appears in no web log.
//!   The path `/inscription` is the only one the Android application claims
//!   (App Links): room links (`/#/…`), which it does not open, stay with the
//!   browser.
//!
//! Continuwuity only offers the token stage while a valid token exists: a
//! "closed" server while holding an invitation means that the invitation was
//! already used, has expired or was revoked.
use serde::{Deserialize, Serialize};

/// Invitation page of Sion (`web/join`).
pub const PAGE_INVITATION: &str = "https://join.sionchat.fr/";
/// Path of the registration page, and of the URI `sion:inscription?…`.
const CHEMIN: &str = "inscription";
/// A real link takes a few hundred bytes.
const MAX_LIEN_OCTETS: usize = 2048;

/// Invitation to create an account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    /// Name of the server (`sionchat.fr`), never a URL.
    pub serveur: String,
    /// Token d'inscription.
    pub jeton: String,
    /// Space to join once the account is approved: `!id:serveur`, `!id` (v12
    /// rooms, without a server) or alias.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub espace: Option<String>,
    /// Displayed deadline, in UNIX seconds. Informative: the revocation of the
    /// token by an administrator makes it effective.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expire: Option<i64>,
}

impl Invitation {
    /// Link of the Sion page, to share.
    pub fn lien(&self) -> String {
        format!("{PAGE_INVITATION}{CHEMIN}#{}", self.requete())
    }

    /// Link that opens Sion on a computer (button of the page).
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

    /// Is the invitation still valid at `maintenant` (UNIX seconds)?
    pub fn expiree(&self, maintenant: i64) -> bool {
        self.expire.is_some_and(|expire| expire <= maintenant)
    }
}

/// Invitation read from a link of the Sion page or a `sion:` link. Nothing is
/// contacted: a text that is not one, or with a doubtful field, returns `None`.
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

/// Is the text an invitation link to create an account?
pub fn est_invitation(texte: &str) -> bool {
    lire_invitation(texte).is_some()
}

fn sans_prefixe<'a>(texte: &'a str, prefixe: &str) -> Option<&'a str> {
    (texte.len() >= prefixe.len()
        && texte.is_char_boundary(prefixe.len())
        && texte[..prefixe.len()].eq_ignore_ascii_case(prefixe))
    .then(|| &texte[prefixe.len()..])
}

/// Matrix server name: host name or IP, optional port.
fn serveur_valide(serveur: &str) -> bool {
    (1..=255).contains(&serveur.len())
        && !serveur.starts_with(['.', '-', ':'])
        && serveur.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
}

/// Registration token: `[A-Za-z0-9._~-]`, 64 characters at most
/// (specification).
pub fn jeton_valide(jeton: &str) -> bool {
    (1..=64).contains(&jeton.len())
        && jeton.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '-'))
}

/// Alias `#nom:serveur`, or room id `!id:serveur` or `!id`: since version 12, a
/// room id no longer has a server.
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

/// Encodes a query value: everything but the unreserved characters.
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

/// Strict decoding, like `decodeURIComponent`: an invalid escape returns
/// `None`.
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
        // Copied from the address bar, the "!" often arrives unencoded.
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
            // A token in the query would go to the server of the page.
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
