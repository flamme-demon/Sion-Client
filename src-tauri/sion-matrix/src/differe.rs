//! MSC4140, delayed events: the delayed departure from a call.
//!
//! A participant who vanishes without a word (crash, cut, killed process)
//! leaves an `org.matrix.msc3401.call.member` declaration valid until its
//! expiry (~1 h). A server that implements MSC4140 can write this departure
//! itself: it is given a delayed state of the SAME type and SAME state key as
//! our declaration, with an empty content, and its deadline is pushed back
//! while we are in the call (as in SIP: 30 s delay, renewed every 10 s).
//!
//! Two forms of requests coexist, told apart at run time as matrix-js-sdk does
//! (`scheduleDelayedEvent`):
//!
//! - [`Format::Dedie`]: MSC4140 as merged, implemented by Continuwuity #1840:
//!   `PUT …/rooms/{salon}/ delayed_event/{type}/{txn}` with `{delay_ms,
//!   state_key, content}`, then `POST …/delayed_events/{id}/{action}`;
//! - [`Format::Historique`]: first iteration, the one of Synapse and Element
//!   Call: `PUT …/rooms/{salon}/state/{type}/
//!   {clé}?org.matrix.msc4140.delay={ms}`, then `POST …/delayed_events/{id}`
//!   with `{action}`.
//!
//! Nothing in `/versions` tells them apart: a single key is announced
//! (`org.matrix.msc4140`), and a 404 `M_UNRECOGNIZED` switches from one form to
//! the other. This module sends no request: it is pure (state machine and
//! construction of requests), `voix.rs` does the input and output.
use serde_json::{json, Value};

/// Field of OUR declaration announcing that a delayed departure is in place:
/// the other Sion clients then need not publish a witness.
pub const CHAMP_DEPART_DIFFERE: &str = "com.sion.delayed_leave";

/// Key of the feature in `unstable_features` of `/versions`.
pub(crate) const CLE_VERSIONS: &str = "org.matrix.msc4140";

/// Delay of the departure: the server writes it 30 s after the last renewal
/// (same value as the SIP keepalive).
pub(crate) const DELAI_MS: i64 = 30_000;

/// Renewal of the delayed event while we are in the call.
pub(crate) const RELANCE_MS: i64 = 10_000;

/// Retry after a passing failure (network, 429, 5xx): an announcement must
/// never fail because of MSC4140, but the server is not hammered.
const REPRISE_MS: i64 = 10_000;

/// Management actions in use (MSC4140: `restart`, `cancel`, `send`).
pub(crate) const ACTION_RELANCE: &str = "restart";
pub(crate) const ACTION_ANNULATION: &str = "cancel";

/// Does this server announce the feature?
///
/// Only the unstable key counts: `org.matrix.msc4140.stable` would announce the
/// STABLE paths (`/_matrix/client/v1/…`), which this module does not use.
pub(crate) fn disponible(versions: &Value) -> bool {
    versions
        .get("unstable_features")
        .and_then(|f| f.get(CLE_VERSIONS))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Form of MSC4140 requests the server understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    /// Current MSC: `…/rooms/{salon}/delayed_event/{type}/{txn}`.
    Dedie,
    /// First iteration: `…/rooms/{salon}/state/{type}/{clé}?…delay=`.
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

/// A request to make: `voix.rs` sends it as is to the server.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Requete {
    pub methode: &'static str,
    pub chemin: String,
    pub corps: Option<Value>,
}

/// Escapes a path segment (RFC 3986, `pchar`). Our state keys
/// (`_@a:serveur_APPAREIL_m.call`) and room identifiers (`!s:serveur`) go
/// through unchanged; a `/` or `?` in an unusual device id does not break the
/// path.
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

/// Request that leaves the delayed departure: state with an empty content, same
/// type and same key as our declaration.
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

/// Management request (`restart`, `cancel`) of a delayed event already in
/// place.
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

/// What an answer of the server tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Issue {
    Reussi,
    /// This form of requests does not exist here (404 `M_UNRECOGNIZED`).
    FormatInconnu,
    /// The delayed event is gone: already sent, cancelled or expired (404,
    /// 409).
    Perdu,
    /// Final refusal (delay too long, permissions): back to the model without
    /// it.
    Definitif,
    /// Network, 429, 5xx: to be retried.
    Temporaire,
}

/// Classifies an HTTP answer. Pure: tested without a server.
pub(crate) fn classer(status: u16, corps: &Value) -> Issue {
    let code = corps.get("errcode").and_then(Value::as_str).unwrap_or_default();
    match status {
        200..=299 => Issue::Reussi,
        404 if matches!(code, "M_UNRECOGNIZED" | "M_UNKNOWN") => Issue::FormatInconnu,
        404 | 409 => Issue::Perdu,
        // `M_DELAY_TOO_LARGE` (stable) or `ORG.MATRIX.MSC4140_DELAY_TOO_LARGE`.
        400 if code.contains("DELAY_TOO_LARGE") => Issue::Definitif,
        401 | 403 => Issue::Definitif,
        _ => Issue::Temporaire,
    }
}

/// What the session must do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Besoin {
    /// No live delayed event: leave one.
    Deposer,
    /// The delayed event exists: push its deadline back.
    Relancer,
    Rien,
}

/// State machine of the delayed departure. All dates are milliseconds of a
/// clock given by the caller, which makes the transitions testable without
/// network or waiting.
#[derive(Clone, Debug)]
pub(crate) struct Depot {
    format: Format,
    /// The other form was already tried: a second failure gives up.
    autre_essaye: bool,
    delay_id: Option<String>,
    /// Time of the next action due.
    echeance: i64,
    echecs: u32,
    /// The server refuses: final return to the model without it.
    abandonne: bool,
    /// Proper departure done: nothing left to renew.
    fini: bool,
    txn: u64,
}

impl Depot {
    pub(crate) fn nouveau() -> Self {
        Self {
            format: Format::Dedie,
            autre_essaye: false,
            delay_id: None,
            // Left with the first announcement.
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

    /// Marker to write in OUR declaration: present only when a delayed
    /// departure is really in place.
    pub(crate) fn marqueur(&self) -> bool {
        self.delay_id.is_some()
    }

    /// What the session must do now: leave a delayed event (none alive), renew
    /// the existing one, or nothing. The caller rewrites its declaration with
    /// the marker as soon as one is due.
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

    /// Milliseconds before the next action due; `None` when nothing is left to
    /// do (given up, or departure already done).
    pub(crate) fn attente(&self, maintenant: i64) -> Option<i64> {
        if self.abandonne || self.fini {
            return None;
        }
        Some((self.echeance - maintenant).max(0))
    }

    /// Transaction id of the next request (idempotence on the server).
    pub(crate) fn txn_suivante(&mut self, maintenant: i64) -> String {
        self.txn += 1;
        format!("sion.{maintenant}.{}", self.txn)
    }

    /// Success: the `delay_id` is kept and will be renewed in 10 s.
    pub(crate) fn depot_reussi(&mut self, maintenant: i64, delay_id: String) {
        self.delay_id = Some(delay_id);
        self.autre_essaye = false;
        self.echecs = 0;
        self.echeance = maintenant + RELANCE_MS;
    }

    /// Failure. A 404 switches once to the other form; a final refusal, or two
    /// unknown forms, gives up.
    pub(crate) fn depot_rate(&mut self, maintenant: i64, issue: Issue) {
        match issue {
            Issue::FormatInconnu if !self.autre_essaye => {
                self.format = self.format.autre();
                self.autre_essaye = true;
                self.echeance = maintenant;
            }
            // A new delayed event cannot be "already sent": a 404 or an
            // explicit refusal (delay too long, permissions) gives up for this
            // session.
            Issue::FormatInconnu | Issue::Perdu | Issue::Definitif => self.abandonne = true,
            // Success is handled apart (`depot_reussi`), it does not come here.
            Issue::Reussi => {}
            Issue::Temporaire => {
                self.echecs = self.echecs.saturating_add(1);
                self.echeance = maintenant + REPRISE_MS * i64::from(self.echecs.min(3));
            }
        }
    }

    /// Renewed: deadline pushed back by 10 s.
    pub(crate) fn relance_reussie(&mut self, maintenant: i64) {
        self.echecs = 0;
        self.echeance = maintenant + RELANCE_MS;
    }

    /// The delayed event is gone (404/409): the server sent it or lost it. The
    /// caller rewrites its declaration and leaves a new one.
    pub(crate) fn perdu(&mut self, maintenant: i64) {
        self.delay_id = None;
        self.echecs = 0;
        self.echeance = maintenant;
    }

    /// Passing failure of a renewal: retried in 10 s, the delayed event still
    /// runs (30 s).
    pub(crate) fn relance_rate(&mut self, maintenant: i64) {
        self.echecs = self.echecs.saturating_add(1);
        self.echeance = maintenant + RELANCE_MS;
    }

    /// Proper departure: returns the `delay_id` to cancel, if any.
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
        // Missing, false, of the wrong type, or only the "stable" variant
        // (whose paths are not the ones used here).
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
        // Sion does not use `send`, but the path can be built.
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
        // An unusual identifier does not break the path.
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
        // First announcement: immediate request, no marker yet.
        assert_eq!(d.besoin(T), Besoin::Deposer);
        assert!(!d.marqueur());
        d.depot_reussi(T, "1".into());
        // Marker present as soon as the request succeeded; renewal in 10 s.
        assert!(d.marqueur());
        assert_eq!(d.besoin(T), Besoin::Rien);
        assert_eq!(d.besoin(T + RELANCE_MS - 1), Besoin::Rien);
        assert_eq!(d.besoin(T + RELANCE_MS), Besoin::Relancer);
        d.relance_reussie(T + RELANCE_MS);
        assert_eq!(d.besoin(T + RELANCE_MS + 1), Besoin::Rien);
        assert_eq!(d.besoin(T + 2 * RELANCE_MS), Besoin::Relancer);
        // The 30 s delay is three times the renewal: it cannot expire while the
        // session lives.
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
        // New attempt at once, with the other form.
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
        // A 429 / 5xx does NOT give up: spaced new attempt.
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
        // The server sent the delayed event (or lost it): restart → 404.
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

    /// Fake server: answers the requests of the state machine. It understands
    /// only ONE form (like a real server), allocates a `delay_id` for each new
    /// event, and loses it when told to.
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

    /// Mirror of one pass of the session loop (`Etat::entretenir_differe` +
    /// `Etat::assurer_differe`). Returns `true` when the declaration must be
    /// rewritten (delayed event left, or lost).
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

    /// The whole scenario, without network: new event (the other form answers
    /// 404), renewals every 10 s, event sent during a cut → left again, then
    /// proper departure → cancelled.
    #[test]
    fn scenario_complet_avec_faux_serveur() {
        // A server that only implements the first form (Synapse).
        let mut serveur = FauxServeur::nouveau(Format::Historique);
        let mut d = Depot::nouveau();

        // 1. The request in the current form gets a 404: switch.
        assert!(!passe(&mut d, &mut serveur, T));
        assert_eq!(d.format(), Format::Historique);
        assert!(!d.marqueur(), "aucun marqueur sans dépôt réussi");
        // 2. The request in the first form succeeds → marked rewrite.
        assert!(passe(&mut d, &mut serveur, T));
        assert!(d.marqueur());
        assert_eq!(serveur.recues.len(), 2);
        assert!(serveur.recues[0].contains("/delayed_event/"));
        assert!(serveur.recues[1].contains("?org.matrix.msc4140.delay=30000"));

        // 3. Three renewals, one every 10 s, without rewriting the declaration.
        for i in 1..=3 {
            assert!(!passe(&mut d, &mut serveur, T + i * RELANCE_MS));
        }
        assert_eq!(serveur.recues.len(), 5);
        assert!(serveur.recues[4].ends_with("/delayed_events/id1"));

        // 4. The server sent the delayed event during a cut: restart → 404.
        serveur.vivant = None;
        assert!(passe(&mut d, &mut serveur, T + 4 * RELANCE_MS), "déclaration à réécrire");
        assert!(!d.marqueur(), "le marqueur disparaît avec le différé");

        // 5. Left again at once, then proper departure: cancelled.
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
