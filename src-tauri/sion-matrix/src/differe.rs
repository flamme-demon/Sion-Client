//! MSC4140, événements différés : le départ différé de l'appel.
//!
//! Un participant qui disparaît sans le dire (plantage, coupure, processus
//! tué) laisse sa déclaration `org.matrix.msc3401.call.member` valable jusqu'à
//! son expiration (~1 h). Un serveur qui implémente MSC4140 peut écrire ce
//! départ lui-même : on lui dépose un état différé de MÊME type et MÊME clé
//! d'état que notre déclaration, de contenu vide, et on repousse son échéance
//! tant qu'on est dans l'appel (SIP : 30 s de délai, relance toutes les 10 s).
//!
//! Deux formes de requêtes coexistent, départagées à l'exécution exactement
//! comme le fait matrix-js-sdk (`scheduleDelayedEvent`) :
//!
//! - [`Format::Dedie`] — MSC4140 telle que fusionnée (08/09/2026) et
//!   implémentée par la PR Continuwuity #1840 : `PUT …/rooms/{salon}/
//!   delayed_event/{type}/{txn}` avec `{delay_ms, state_key, content}`, puis
//!   `POST …/delayed_events/{id}/{action}` ;
//! - [`Format::Historique`] — première itération, celle qu'implémentent
//!   Synapse et Element Call aujourd'hui : `PUT …/rooms/{salon}/state/{type}/
//!   {clé}?org.matrix.msc4140.delay={ms}`, puis `POST …/delayed_events/{id}`
//!   avec `{action}`.
//!
//! Rien dans `/versions` ne distingue les deux : on annonce une seule clé
//! (`org.matrix.msc4140`) et c'est un 404 `M_UNRECOGNIZED` qui fait basculer
//! d'une forme à l'autre. Aucune requête n'est faite ici : le module est pur
//! (machine d'état + construction de requêtes), `voix.rs` fait les entrées-
//! sorties.
use serde_json::{json, Value};

/// Champ de NOTRE déclaration qui annonce qu'un départ différé est déposé :
/// les autres clients Sion n'ont alors pas à publier de témoin.
pub const CHAMP_DEPART_DIFFERE: &str = "com.sion.delayed_leave";

/// Clé de la fonctionnalité dans `unstable_features` de `/versions`.
pub(crate) const CLE_VERSIONS: &str = "org.matrix.msc4140";

/// Délai du départ différé : le serveur écrit notre départ 30 s après la
/// dernière relance (même valeur que le « keepalive » SIP).
pub(crate) const DELAI_MS: i64 = 30_000;

/// Relance du différé tant que nous sommes dans l'appel.
pub(crate) const RELANCE_MS: i64 = 10_000;

/// Reprise après un échec passager (réseau, 429, 5xx) : une annonce ne doit
/// jamais échouer à cause de MSC4140, mais on ne martèle pas le serveur.
const REPRISE_MS: i64 = 10_000;

/// Actions de gestion employées (MSC4140 : `restart`, `cancel`, `send`).
pub(crate) const ACTION_RELANCE: &str = "restart";
pub(crate) const ACTION_ANNULATION: &str = "cancel";

/// La fonctionnalité est-elle annoncée par ce serveur ?
///
/// Seule la clé instable compte : `org.matrix.msc4140.stable` annoncerait les
/// chemins STABLES (`/_matrix/client/v1/…`), que ce module n'emploie pas.
pub(crate) fn disponible(versions: &Value) -> bool {
    versions
        .get("unstable_features")
        .and_then(|f| f.get(CLE_VERSIONS))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Forme des requêtes MSC4140 comprise par le serveur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    /// MSC actuelle : `…/rooms/{salon}/delayed_event/{type}/{txn}`.
    Dedie,
    /// Première itération : `…/rooms/{salon}/state/{type}/{clé}?…delay=`.
    Historique,
}

impl Format {
    pub(crate) fn autre(self) -> Self {
        match self {
            Self::Dedie => Self::Historique,
            Self::Historique => Self::Dedie,
        }
    }
}

/// Une requête à faire : `voix.rs` l'envoie telle quelle au serveur.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Requete {
    pub methode: &'static str,
    pub chemin: String,
    pub corps: Option<Value>,
}

/// Échappement d'un segment de chemin (RFC 3986, `pchar`). Nos clés d'état
/// (`_@a:serveur_APPAREIL_m.call`) et nos identifiants de salon (`!s:serveur`)
/// passent tels quels ; un `/` ou un `?` d'appareil exotique ne casse pas le
/// chemin.
fn segment(valeur: &str) -> String {
    let mut sortie = String::with_capacity(valeur.len());
    for octet in valeur.bytes() {
        let garde = octet.is_ascii_alphanumeric()
            || matches!(octet, b'-' | b'.' | b'_' | b'~' | b'!' | b'$' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'=' | b':' | b'@');
        if garde {
            sortie.push(octet as char);
        } else {
            sortie.push_str(&format!("%{octet:02X}"));
        }
    }
    sortie
}

/// Requête de dépôt du départ différé : état de contenu vide, même type et
/// même clé que notre déclaration.
pub(crate) fn requete_depot(
    format: Format,
    salon: &str,
    type_evenement: &str,
    cle_etat: &str,
    txn: &str,
    delai_ms: i64,
) -> Requete {
    let (salon, type_evenement) = (segment(salon), segment(type_evenement));
    match format {
        Format::Dedie => Requete {
            methode: "PUT",
            chemin: format!(
                "/_matrix/client/unstable/org.matrix.msc4140/rooms/{salon}/delayed_event/{type_evenement}/{}",
                segment(txn)
            ),
            corps: Some(json!({ "delay_ms": delai_ms, "state_key": cle_etat, "content": {} })),
        },
        Format::Historique => Requete {
            methode: "PUT",
            chemin: format!(
                "/_matrix/client/v3/rooms/{salon}/state/{type_evenement}/{}?org.matrix.msc4140.delay={delai_ms}",
                segment(cle_etat)
            ),
            corps: Some(json!({})),
        },
    }
}

/// Requête de gestion (`restart`, `cancel`) d'un différé déjà déposé.
pub(crate) fn requete_gestion(format: Format, delay_id: &str, action: &str) -> Requete {
    let delay_id = segment(delay_id);
    match format {
        Format::Dedie => Requete {
            methode: "POST",
            chemin: format!("/_matrix/client/unstable/org.matrix.msc4140/delayed_events/{delay_id}/{action}"),
            corps: Some(json!({})),
        },
        Format::Historique => Requete {
            methode: "POST",
            chemin: format!("/_matrix/client/unstable/org.matrix.msc4140/delayed_events/{delay_id}"),
            corps: Some(json!({ "action": action })),
        },
    }
}

/// Ce qu'une réponse du serveur apprend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Issue {
    Reussi,
    /// Cette forme de requêtes n'existe pas ici (404 `M_UNRECOGNIZED`).
    FormatInconnu,
    /// Le différé n'existe plus : déjà envoyé, annulé ou expiré (404, 409).
    Perdu,
    /// Refus définitif (délai trop long, droits) : repli sur le modèle actuel.
    Definitif,
    /// Réseau, 429, 5xx : à réessayer.
    Temporaire,
}

/// Classe une réponse HTTP. Pure : testée sans serveur.
pub(crate) fn classer(status: u16, corps: &Value) -> Issue {
    let code = corps.get("errcode").and_then(Value::as_str).unwrap_or_default();
    match status {
        200..=299 => Issue::Reussi,
        404 if matches!(code, "M_UNRECOGNIZED" | "M_UNKNOWN") => Issue::FormatInconnu,
        404 | 409 => Issue::Perdu,
        // `M_DELAY_TOO_LARGE` (stable) ou `ORG.MATRIX.MSC4140_DELAY_TOO_LARGE`.
        400 if code.contains("DELAY_TOO_LARGE") => Issue::Definitif,
        401 | 403 => Issue::Definitif,
        _ => Issue::Temporaire,
    }
}

/// Ce que la session doit faire à cet instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Besoin {
    /// Aucun différé vivant : en déposer un.
    Deposer,
    /// Le différé existe : repousser son échéance.
    Relancer,
    Rien,
}

/// Machine d'état du départ différé. Toutes les dates sont en millisecondes
/// d'une horloge fournie par l'appelant (aucune horloge interne), ce qui rend
/// les transitions testables sans réseau ni attente.
#[derive(Clone, Debug)]
pub(crate) struct Depot {
    format: Format,
    /// L'autre forme a déjà été essayée : un second échec abandonne.
    autre_essaye: bool,
    delay_id: Option<String>,
    /// Instant de la prochaine action due.
    echeance: i64,
    echecs: u32,
    /// Le serveur refuse : repli définitif sur le modèle actuel.
    abandonne: bool,
    /// Départ propre effectué : plus rien à relancer.
    fini: bool,
    txn: u64,
}

impl Depot {
    pub(crate) fn nouveau() -> Self {
        Self {
            format: Format::Dedie,
            autre_essaye: false,
            delay_id: None,
            // Dépôt dès la première annonce.
            echeance: i64::MIN / 2,
            echecs: 0,
            abandonne: false,
            fini: false,
            txn: 0,
        }
    }

    pub(crate) fn format(&self) -> Format {
        self.format
    }

    pub(crate) fn delay_id(&self) -> Option<&str> {
        self.delay_id.as_deref()
    }

    /// Marqueur à écrire dans NOTRE déclaration : présent seulement quand un
    /// départ différé est effectivement déposé.
    pub(crate) fn marqueur(&self) -> bool {
        self.delay_id.is_some()
    }

    /// Ce que la session doit faire à cet instant : déposer (aucun différé
    /// vivant), relancer celui qui existe, ou rien. L'appelant réécrit sa
    /// déclaration avec le marqueur dès qu'un dépôt est dû.
    pub(crate) fn besoin(&self, maintenant: i64) -> Besoin {
        if self.abandonne || self.fini || maintenant < self.echeance {
            return Besoin::Rien;
        }
        if self.delay_id.is_some() {
            Besoin::Relancer
        } else {
            Besoin::Deposer
        }
    }

    /// Millisecondes avant la prochaine action due ; `None` quand il n'y a
    /// plus rien à faire (abandon, ou départ déjà effectué).
    pub(crate) fn attente(&self, maintenant: i64) -> Option<i64> {
        if self.abandonne || self.fini {
            return None;
        }
        Some((self.echeance - maintenant).max(0))
    }

    /// Identifiant de transaction du prochain dépôt (idempotence côté serveur).
    pub(crate) fn txn_suivante(&mut self, maintenant: i64) -> String {
        self.txn += 1;
        format!("sion.{maintenant}.{}", self.txn)
    }

    /// Le dépôt a réussi : on garde le `delay_id` et on relancera dans 10 s.
    pub(crate) fn depot_reussi(&mut self, maintenant: i64, delay_id: String) {
        self.delay_id = Some(delay_id);
        self.autre_essaye = false;
        self.echecs = 0;
        self.echeance = maintenant + RELANCE_MS;
    }

    /// Le dépôt a échoué. Un 404 fait basculer une fois sur l'autre forme ;
    /// un refus définitif, ou deux formes inconnues, abandonnent.
    pub(crate) fn depot_rate(&mut self, maintenant: i64, issue: Issue) {
        match issue {
            Issue::FormatInconnu if !self.autre_essaye => {
                self.format = self.format.autre();
                self.autre_essaye = true;
                self.echeance = maintenant;
            }
            // Un dépôt ne peut pas être « déjà envoyé » : un 404 ou un refus
            // explicite (délai trop long, droits) abandonne pour cette session.
            Issue::FormatInconnu | Issue::Perdu | Issue::Definitif => self.abandonne = true,
            // Le succès est traité à part (`depot_reussi`), il n'arrive pas ici.
            Issue::Reussi => {}
            Issue::Temporaire => {
                self.echecs = self.echecs.saturating_add(1);
                self.echeance = maintenant + REPRISE_MS * i64::from(self.echecs.min(3));
            }
        }
    }

    /// La relance a réussi : échéance repoussée de 10 s.
    pub(crate) fn relance_reussie(&mut self, maintenant: i64) {
        self.echecs = 0;
        self.echeance = maintenant + RELANCE_MS;
    }

    /// Le différé a disparu (404/409) : le serveur l'a envoyé ou l'a perdu.
    /// L'appelant réécrit sa déclaration et en dépose un neuf.
    pub(crate) fn perdu(&mut self, maintenant: i64) {
        self.delay_id = None;
        self.echecs = 0;
        self.echeance = maintenant;
    }

    /// Échec passager d'une relance : on réessaie dans 10 s, le différé court
    /// toujours (30 s).
    pub(crate) fn relance_rate(&mut self, maintenant: i64) {
        self.echecs = self.echecs.saturating_add(1);
        self.echeance = maintenant + RELANCE_MS;
    }

    /// Départ propre : rend le `delay_id` à annuler, s'il y en a un.
    pub(crate) fn annuler(&mut self) -> Option<String> {
        self.fini = true;
        self.delay_id.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_790_000_000_000;

    #[test]
    fn detection_de_la_fonctionnalite() {
        assert!(disponible(&json!({ "unstable_features": { "org.matrix.msc4140": true } })));
        assert!(disponible(&json!({
            "versions": ["v1.11"],
            "unstable_features": { "org.matrix.msc4140": true, "org.matrix.msc4143": true }
        })));
        // Absente, fausse, mal typée, ou seule la variante « stable » (dont
        // les chemins ne sont pas ceux employés ici).
        assert!(!disponible(&json!({ "unstable_features": { "org.matrix.msc4143": true } })));
        assert!(!disponible(&json!({ "unstable_features": { "org.matrix.msc4140": false } })));
        assert!(!disponible(&json!({ "unstable_features": { "org.matrix.msc4140": "true" } })));
        assert!(!disponible(&json!({ "unstable_features": { "org.matrix.msc4140.stable": true } })));
        assert!(!disponible(&json!({ "versions": ["v1.11"] })));
        assert!(!disponible(&json!(null)));
    }

    #[test]
    fn chemins_du_format_actuel() {
        let depot = requete_depot(
            Format::Dedie,
            "!s:hs",
            "org.matrix.msc3401.call.member",
            "_@a:hs_DEV_m.call",
            "sion.1.1",
            DELAI_MS,
        );
        assert_eq!(depot.methode, "PUT");
        assert_eq!(
            depot.chemin,
            "/_matrix/client/unstable/org.matrix.msc4140/rooms/!s:hs/delayed_event/org.matrix.msc3401.call.member/sion.1.1"
        );
        assert_eq!(
            depot.corps,
            Some(json!({ "delay_ms": 30_000, "state_key": "_@a:hs_DEV_m.call", "content": {} }))
        );

        let relance = requete_gestion(Format::Dedie, "42", ACTION_RELANCE);
        assert_eq!(relance.methode, "POST");
        assert_eq!(relance.chemin, "/_matrix/client/unstable/org.matrix.msc4140/delayed_events/42/restart");
        assert_eq!(relance.corps, Some(json!({})));

        let annulation = requete_gestion(Format::Dedie, "42", ACTION_ANNULATION);
        assert_eq!(annulation.chemin, "/_matrix/client/unstable/org.matrix.msc4140/delayed_events/42/cancel");
        // `send` n'est pas employé par Sion mais le chemin se construit.
        assert_eq!(
            requete_gestion(Format::Dedie, "42", "send").chemin,
            "/_matrix/client/unstable/org.matrix.msc4140/delayed_events/42/send"
        );
    }

    #[test]
    fn chemins_du_format_historique() {
        let depot = requete_depot(
            Format::Historique,
            "!s:hs",
            "org.matrix.msc3401.call.member",
            "_@a:hs_DEV_m.call",
            "sion.1.1",
            DELAI_MS,
        );
        assert_eq!(depot.methode, "PUT");
        assert_eq!(
            depot.chemin,
            "/_matrix/client/v3/rooms/!s:hs/state/org.matrix.msc3401.call.member/_@a:hs_DEV_m.call?org.matrix.msc4140.delay=30000"
        );
        assert_eq!(depot.corps, Some(json!({})), "départ : contenu vide");

        let relance = requete_gestion(Format::Historique, "42", ACTION_RELANCE);
        assert_eq!(relance.chemin, "/_matrix/client/unstable/org.matrix.msc4140/delayed_events/42");
        assert_eq!(relance.corps, Some(json!({ "action": "restart" })));
    }

    #[test]
    fn echappement_des_segments_de_chemin() {
        assert_eq!(segment("_@a:hs_DEV_m.call"), "_@a:hs_DEV_m.call");
        assert_eq!(segment("!s:hs"), "!s:hs");
        // Un identifiant exotique ne casse pas le chemin.
        assert_eq!(segment("a/b?c d"), "a%2Fb%3Fc%20d");
        assert_eq!(segment("é"), "%C3%A9");
    }

    #[test]
    fn classement_des_reponses() {
        assert_eq!(classer(200, &json!({ "delay_id": "1" })), Issue::Reussi);
        assert_eq!(classer(204, &json!(null)), Issue::Reussi);
        assert_eq!(classer(404, &json!({ "errcode": "M_UNRECOGNIZED" })), Issue::FormatInconnu);
        assert_eq!(classer(404, &json!({ "errcode": "M_UNKNOWN" })), Issue::FormatInconnu);
        assert_eq!(classer(404, &json!({ "errcode": "M_NOT_FOUND" })), Issue::Perdu);
        assert_eq!(classer(409, &json!({ "errcode": "M_CONFLICT" })), Issue::Perdu);
        assert_eq!(classer(400, &json!({ "errcode": "M_DELAY_TOO_LARGE" })), Issue::Definitif);
        assert_eq!(
            classer(400, &json!({ "errcode": "ORG.MATRIX.MSC4140_DELAY_TOO_LARGE" })),
            Issue::Definitif
        );
        assert_eq!(classer(403, &json!({ "errcode": "M_FORBIDDEN" })), Issue::Definitif);
        assert_eq!(classer(429, &json!({ "errcode": "M_LIMIT_EXCEEDED" })), Issue::Temporaire);
        assert_eq!(classer(500, &json!(null)), Issue::Temporaire);
        assert_eq!(classer(502, &json!({})), Issue::Temporaire);
    }

    #[test]
    fn depot_puis_relance_toutes_les_dix_secondes() {
        let mut d = Depot::nouveau();
        // Première annonce : dépôt immédiat, aucun marqueur encore.
        assert_eq!(d.besoin(T), Besoin::Deposer);
        assert!(!d.marqueur());
        d.depot_reussi(T, "1".into());
        // Marqueur présent dès que le dépôt a réussi ; relance dans 10 s.
        assert!(d.marqueur());
        assert_eq!(d.besoin(T), Besoin::Rien);
        assert_eq!(d.besoin(T + RELANCE_MS - 1), Besoin::Rien);
        assert_eq!(d.besoin(T + RELANCE_MS), Besoin::Relancer);
        d.relance_reussie(T + RELANCE_MS);
        assert_eq!(d.besoin(T + RELANCE_MS + 1), Besoin::Rien);
        assert_eq!(d.besoin(T + 2 * RELANCE_MS), Besoin::Relancer);
        // Le délai de 30 s est trois fois la relance : il ne peut pas expirer
        // tant que la session vit.
        assert!(DELAI_MS > RELANCE_MS * 2);
        assert_eq!(d.attente(T + RELANCE_MS), Some(RELANCE_MS));
    }

    #[test]
    fn format_inconnu_bascule_une_seule_fois() {
        let mut d = Depot::nouveau();
        assert_eq!(d.format(), Format::Dedie);
        d.depot_rate(T, Issue::FormatInconnu);
        assert_eq!(d.format(), Format::Historique);
        assert!(!d.abandonne);
        // Nouvelle tentative immédiate, avec l'autre forme.
        assert_eq!(d.besoin(T), Besoin::Deposer);
        d.depot_rate(T, Issue::FormatInconnu);
        assert!(d.abandonne, "aucune des deux formes : repli sur le modèle actuel");
        assert_eq!(d.besoin(T + 60_000), Besoin::Rien);
        assert_eq!(d.attente(T), None);
        assert!(!d.marqueur());
    }

    #[test]
    fn refus_definitif_abandonne() {
        for issue in [Issue::Definitif, Issue::Perdu] {
            let mut d = Depot::nouveau();
            d.depot_rate(T, issue);
            assert!(d.abandonne, "{issue:?} : délai trop long, droits ou salon inconnu");
            assert_eq!(d.besoin(T + 60_000), Besoin::Rien);
        }
        // Un 429 / 5xx ne fait PAS abandonner : nouvelle tentative espacée.
        let mut d = Depot::nouveau();
        d.depot_rate(T, Issue::Temporaire);
        assert!(!d.abandonne);
        assert_eq!(d.besoin(T + REPRISE_MS - 1), Besoin::Rien);
        assert_eq!(d.besoin(T + REPRISE_MS), Besoin::Deposer);
        d.depot_rate(T + REPRISE_MS, Issue::Temporaire);
        assert_eq!(d.besoin(T + REPRISE_MS + 2 * REPRISE_MS - 1), Besoin::Rien);
        assert_eq!(d.besoin(T + REPRISE_MS + 2 * REPRISE_MS), Besoin::Deposer);
    }

    #[test]
    fn relance_404_redepose_et_efface_le_marqueur() {
        let mut d = Depot::nouveau();
        d.depot_reussi(T, "1".into());
        // Le serveur a envoyé le différé (ou l'a perdu) : restart → 404.
        d.perdu(T + 12_000);
        assert!(!d.marqueur(), "plus de différé déposé : le marqueur disparaît");
        assert_eq!(d.besoin(T + 12_000), Besoin::Deposer, "on en redépose un aussitôt");
        d.depot_reussi(T + 12_500, "2".into());
        assert!(d.marqueur());
        assert_eq!(d.delay_id(), Some("2"));
    }

    #[test]
    fn relance_5xx_reessaie_sans_abandonner() {
        let mut d = Depot::nouveau();
        d.depot_reussi(T, "1".into());
        d.relance_rate(T + RELANCE_MS);
        assert!(d.marqueur(), "le différé court toujours");
        assert_eq!(d.delay_id(), Some("1"));
        assert_eq!(d.besoin(T + 2 * RELANCE_MS - 1), Besoin::Rien);
        assert_eq!(d.besoin(T + 2 * RELANCE_MS), Besoin::Relancer);
    }

    #[test]
    fn depart_propre_annule_une_seule_fois() {
        let mut d = Depot::nouveau();
        d.depot_reussi(T, "1".into());
        assert_eq!(d.annuler(), Some("1".into()));
        assert_eq!(d.annuler(), None, "rien à annuler une seconde fois");
        assert!(!d.marqueur());
        assert_eq!(d.besoin(T + 60_000), Besoin::Rien);
        assert_eq!(d.attente(T), None, "plus aucune relance après le départ");
    }

    #[test]
    fn transaction_unique_par_depot() {
        let mut d = Depot::nouveau();
        assert_eq!(d.txn_suivante(T), format!("sion.{T}.1"));
        assert_eq!(d.txn_suivante(T), format!("sion.{T}.2"));
    }

    /// Faux serveur : répond aux requêtes produites par la machine d'état.
    /// Il ne comprend qu'UNE forme (comme un vrai serveur), alloue un
    /// `delay_id` à chaque dépôt, et perd le différé quand on le lui dit.
    struct FauxServeur {
        forme: Format,
        vivant: Option<String>,
        recues: Vec<String>,
        prochain: u32,
    }

    impl FauxServeur {
        fn nouveau(forme: Format) -> Self {
            Self { forme, vivant: None, recues: Vec::new(), prochain: 0 }
        }

        fn envoyer(&mut self, requete: &Requete) -> Issue {
            self.recues.push(requete.chemin.clone());
            let dedie = requete.chemin.contains("/delayed_event/");
            let historique = requete.chemin.contains("org.matrix.msc4140.delay=");
            if (dedie && self.forme != Format::Dedie) || (historique && self.forme != Format::Historique) {
                return Issue::FormatInconnu;
            }
            if requete.methode == "PUT" {
                self.prochain += 1;
                self.vivant = Some(format!("id{}", self.prochain));
                return Issue::Reussi;
            }
            match self.vivant.as_deref() {
                Some(id) if requete.chemin.contains(id) => Issue::Reussi,
                _ => Issue::Perdu,
            }
        }
    }

    /// Miroir d'une passe de la boucle de session (`Etat::entretenir_differe`
    /// + `Etat::assurer_differe`). Rend `true` quand la déclaration doit être
    /// réécrite (dépôt fait, ou différé perdu).
    fn passe(d: &mut Depot, serveur: &mut FauxServeur, t: i64) -> bool {
        match d.besoin(t) {
            Besoin::Rien => false,
            Besoin::Deposer => {
                let txn = d.txn_suivante(t);
                let requete = requete_depot(
                    d.format(),
                    "!s:hs",
                    "org.matrix.msc3401.call.member",
                    "_@a:hs_DEV_m.call",
                    &txn,
                    DELAI_MS,
                );
                match serveur.envoyer(&requete) {
                    Issue::Reussi => {
                        d.depot_reussi(t, serveur.vivant.clone().expect("le serveur a alloué un delay_id"));
                        true
                    }
                    issue => {
                        d.depot_rate(t, issue);
                        false
                    }
                }
            }
            Besoin::Relancer => {
                let requete = requete_gestion(d.format(), d.delay_id().expect("un différé vivant"), ACTION_RELANCE);
                match serveur.envoyer(&requete) {
                    Issue::Reussi => {
                        d.relance_reussie(t);
                        false
                    }
                    Issue::Perdu | Issue::FormatInconnu => {
                        d.perdu(t);
                        true
                    }
                    Issue::Definitif => {
                        d.perdu(t);
                        d.depot_rate(t, Issue::Definitif);
                        true
                    }
                    Issue::Temporaire => {
                        d.relance_rate(t);
                        false
                    }
                }
            }
        }
    }

    /// Le scénario complet, sans réseau : dépôt (l'autre forme répond 404),
    /// relances toutes les 10 s, différé envoyé pendant une coupure → redépôt,
    /// puis départ propre → annulation.
    #[test]
    fn scenario_complet_avec_faux_serveur() {
        // Un serveur qui n'implémente que la forme historique (Synapse).
        let mut serveur = FauxServeur::nouveau(Format::Historique);
        let mut d = Depot::nouveau();

        // 1. Le dépôt dans la forme actuelle essuie un 404 : bascule.
        assert!(!passe(&mut d, &mut serveur, T));
        assert_eq!(d.format(), Format::Historique);
        assert!(!d.marqueur(), "aucun marqueur sans dépôt réussi");
        // 2. Le dépôt dans la forme historique réussit → réécriture marquée.
        assert!(passe(&mut d, &mut serveur, T));
        assert!(d.marqueur());
        assert_eq!(serveur.recues.len(), 2);
        assert!(serveur.recues[0].contains("/delayed_event/"));
        assert!(serveur.recues[1].contains("?org.matrix.msc4140.delay=30000"));

        // 3. Trois relances, une toutes les 10 s, sans réécrire la déclaration.
        for i in 1..=3 {
            assert!(!passe(&mut d, &mut serveur, T + i * RELANCE_MS));
        }
        assert_eq!(serveur.recues.len(), 5);
        assert!(serveur.recues[4].ends_with("/delayed_events/id1"));

        // 4. Le serveur a envoyé le différé pendant une coupure : restart → 404.
        serveur.vivant = None;
        assert!(passe(&mut d, &mut serveur, T + 4 * RELANCE_MS), "déclaration à réécrire");
        assert!(!d.marqueur(), "le marqueur disparaît avec le différé");

        // 5. Redépôt immédiat, puis départ propre : annulation.
        assert!(passe(&mut d, &mut serveur, T + 4 * RELANCE_MS));
        assert!(d.marqueur());
        let a_annuler = d.annuler().expect("un différé à annuler");
        assert_eq!(a_annuler, "id2");
        let annulation = requete_gestion(Format::Historique, &a_annuler, ACTION_ANNULATION);
        assert_eq!(serveur.envoyer(&annulation), Issue::Reussi);
        assert_eq!(annulation.corps, Some(json!({ "action": "cancel" })));
        assert_eq!(d.besoin(T + 60_000), Besoin::Rien, "plus rien après le départ");
    }
}
