//! Call participants read from the `org.matrix.msc3401.call.member` state:
//! shown in the side bar without having joined the call.
//!
//! Two formats (the old one with `memberships[]`, the new one per device from
//! MSC4143), absolute or relative expiry, Sion's own mute / deafen. Pure: the
//! time of the SERVER is given by the caller, since a wrong local clock emptied
//! the list of participants.
//!
//! Includes the **departure witness** (`com.sion.call.left`): a participant cut
//! by LiveKit leaves a declaration valid until its expiry (~1 h). Another
//! member of the room can write, at the EXACT key of that declaration, a
//! witness that invalidates it until it is next REWRITTEN (`origin_server_ts`,
//! not `created_ts`, which renewals keep).
use serde::Serialize;
use serde_json::Value;

/// State type of the departure witness (`com.sion.call.left`), at the exact
/// state key of the `call.member` declaration it invalidates.
pub const TYPE_TEMOIN_APPEL: &str = "com.sion.call.left";

/// A `call.member` state event as read from the room.
#[derive(Clone, Debug)]
pub(crate) struct EvenementAppel {
    pub expediteur: String,
    pub cle_etat: String,
    pub contenu: Value,
    /// `origin_server_ts` (ms).
    pub ts: i64,
}

/// A departure witness (`com.sion.call.left`) read from the state of the room.
#[derive(Clone, Debug)]
pub(crate) struct EvenementTemoin {
    pub expediteur: String,
    pub cle_etat: String,
    pub contenu: Value,
    /// `origin_server_ts` (ms) of the witness: bounds its `left_ts`, which the
    /// author chooses freely.
    pub ts: i64,
}

/// A call declaration, as the interface reads it to write a witness.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclarationAppel {
    pub state_key: String,
    pub user_id: String,
    pub device_id: String,
    /// `created_ts` (time of joining), informative: kept at each renewal.
    pub membership_ts: i64,
    /// `origin_server_ts` of the LAST write of the declaration: dates the
    /// current version for a departure witness.
    pub origin_server_ts: i64,
    /// The client left a delayed departure (MSC4140, `com.sion.delayed_leave`):
    /// the server will write the departure itself, so a witness would hide the
    /// declaration for no reason.
    pub depart_differe: bool,
}

/// Mirror of `VoiceChannelUser` (src/types/matrix.ts).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UtilisateurVocal {
    pub id: String,
    pub name: String,
    pub role: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
    pub speaking: bool,
    pub muted: bool,
    pub deafened: bool,
    /// Each device in the call: one can be there from a computer and a phone,
    /// muted on one and not on the other.
    pub devices: Vec<AppareilVocal>,
    /// All the devices in the call are phones.
    pub mobile_only: bool,
}

/// A device in the call (one `call.member` membership per device).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppareilVocal {
    pub id: String,
    pub muted: bool,
    pub deafened: bool,
    /// `sion_platform`: phone (android, ios).
    pub mobile: bool,
    /// Time this device joined (`created_ts`, else the date of the event):
    /// informative, kept at renewals.
    pub membership_ts: i64,
    /// `origin_server_ts` of the last write: a local witness only holds while
    /// the declaration has not been rewritten after it.
    pub origin_server_ts: i64,
}

/// Truth in the JavaScript sense: `null`, `false`, `0`, `""` are false.
fn vrai(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

fn nombre(v: Option<&Value>) -> Option<i64> {
    v.and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64))).filter(|&x| x != 0)
}

/// Is a membership (entry of `memberships[]`, or the whole content in the new
/// format) still valid at `maintenant`?
///
/// `expires` runs from the time of JOINING (`created_ts`), as in MatrixRTC
/// (`CallMembership.getAbsoluteExpiry`), not from the last rewrite: each
/// renewal adds an hour to `expires` and keeps `created_ts`. Counted from the
/// event, a client gone without a word stayed displayed for hours after the
/// call had forgotten it.
fn valable(adhesion: &Value, ts_origine: i64, maintenant: i64) -> bool {
    if let Some(fin) = nombre(adhesion.get("expires_ts")) {
        return fin > maintenant;
    }
    let jonction = nombre(adhesion.get("created_ts")).unwrap_or(ts_origine);
    if let (Some(duree), true) = (nombre(adhesion.get("expires")), jonction != 0) {
        return jonction + duree > maintenant;
    }
    true // no known expiry: presumed active
}

/// Time of JOINING (`created_ts`, else `ev.ts`): informative, and the only
/// reference for the expiry (`valable`). Not to be used against a witness:
/// renewals keep it, so a reconnection in the same process has the same
/// `created_ts`. The old format puts these dates in `memberships[]`.
pub(crate) fn horodatage_declaration(ev: &EvenementAppel) -> i64 {
    if let Some(cree) = nombre(ev.contenu.get("created_ts")) {
        return cree;
    }
    if let Some(Value::Array(adhesions)) = ev.contenu.get("memberships") {
        if let Some(cree) = adhesions.iter().filter_map(|a| nombre(a.get("created_ts"))).max() {
            return cree;
        }
    }
    ev.ts
}

/// The witness that invalidates `declaration`, if any: same state key,
/// `left_ts` (server time of the cut) at least as recent as the
/// `origin_server_ts` of the LAST write of the declaration, witness other than
/// the person concerned and joined member of the room. A malformed witness
/// (without `left_ts`) must never hide anyone.
///
/// `membership_ts` (`created_ts`) is NOT compared: renewals and reconnections
/// in the same process keep it, and someone back after a 20 s cut stayed hidden
/// until the expiry (~1 h). The current event (`ev.ts`) decides: a rewrite
/// after the witness makes it void.
pub(crate) fn temoin_invalide<'a>(
    declaration: &EvenementAppel,
    temoins: &'a [EvenementTemoin],
    est_membre: impl Fn(&str) -> bool,
) -> Option<&'a EvenementTemoin> {
    let cible = utilisateur(declaration)?;
    temoins.iter().find(|temoin| {
        if temoin.cle_etat.is_empty() || temoin.cle_etat != declaration.cle_etat || temoin.expediteur.is_empty() {
            return false;
        }
        // Nobody can witness against themselves, nor can a non-member.
        if temoin.expediteur == cible || !est_membre(&temoin.expediteur) {
            return false;
        }
        // `left_ts` missing or unreadable: witness ignored (never hides).
        let Some(left_ts) = nombre(temoin.contenu.get("left_ts")) else { return false };
        // `left_ts` comes from the client that writes the witness: a future
        // date would hide the person even after their rewrites. A witness
        // cannot speak of a cut later than its own arrival on the server.
        if declaration.ts > left_ts.min(temoin.ts) {
            return false;
        }
        // `user_id` is informative: when present, it must name the same person
        // as the declaration.
        match temoin.contenu.get("user_id").and_then(Value::as_str) {
            Some(u) => u == cible,
            None => true,
        }
    })
}

/// Logs a declaration set aside by a witness, once per key and per version
/// (`origin_server_ts`): enough to understand a vanished ghost and its return
/// after a rewrite.
fn signaler_invalidation(declaration: &EvenementAppel, temoin: &EvenementTemoin) {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static VUS: OnceLock<Mutex<HashSet<(String, i64)>>> = OnceLock::new();
    let nouveau = VUS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap()
        .insert((declaration.cle_etat.clone(), declaration.ts));
    if !nouveau {
        return;
    }
    log::info!(
        "[Sion][vocal] déclaration invalidée par témoin {} ({}) : origin_ts={} membership_ts={} left_ts={:?} reason={:?} temoin={}",
        declaration.expediteur,
        declaration.contenu.get("device_id").and_then(Value::as_str).unwrap_or("?"),
        declaration.ts,
        horodatage_declaration(declaration),
        temoin.contenu.get("left_ts"),
        temoin.contenu.get("reason"),
        temoin.expediteur,
    );
}

/// Active participant (expiry included), for the list of participants.
pub(crate) fn est_actif(ev: &EvenementAppel, maintenant: i64) -> bool {
    match ev.contenu.get("memberships") {
        Some(Value::Array(adhesions)) => adhesions.iter().any(|a| valable(a, ev.ts, maintenant)),
        Some(v) if !v.is_null() => false,
        _ => {
            vrai(ev.contenu.get("application"))
                && vrai(ev.contenu.get("device_id"))
                && valable(&ev.contenu, ev.ts, maintenant)
        }
    }
}

/// Non-empty call content, WITHOUT looking at the expiry: this is what makes a
/// room a voice room.
pub(crate) fn a_contenu_appel(ev: &EvenementAppel) -> bool {
    let Some(objet) = ev.contenu.as_object() else { return false };
    if objet.is_empty() {
        return false;
    }
    match objet.get("memberships") {
        Some(Value::Array(adhesions)) => !adhesions.is_empty(),
        Some(v) if !v.is_null() => false,
        _ => vrai(objet.get("application")) && vrai(objet.get("device_id")),
    }
}

/// Identifier of the participant: the sender, else the state key
/// `_@utilisateur:serveur_appareil_m.call`.
fn utilisateur(ev: &EvenementAppel) -> Option<String> {
    if !ev.expediteur.is_empty() {
        return Some(ev.expediteur.clone());
    }
    let reste = ev.cle_etat.strip_prefix('_')?;
    if !reste.starts_with('@') {
        return None;
    }
    Some(reste.split('_').next()?.to_owned())
}

/// Local part of an identifier (`@alice:hs` → `alice`), last fallback for the
/// name.
pub(crate) fn partie_locale(id: &str) -> String {
    id.strip_prefix('@')
        .and_then(|r| r.split(':').next())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| id.to_owned())
}

/// Logs a non-empty membership set aside (expired…), once per event: enough to
/// understand a participant heard but not displayed.
fn signaler_ecarte(ev: &EvenementAppel, maintenant: i64) {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static VUS: OnceLock<Mutex<HashSet<(String, i64)>>> = OnceLock::new();
    if !a_contenu_appel(ev) {
        return; // parti proprement : contenu vide
    }
    let nouveau = VUS.get_or_init(Mutex::default).lock().unwrap().insert((ev.cle_etat.clone(), ev.ts));
    if !nouveau {
        return;
    }
    let c = &ev.contenu;
    log::info!(
        "[Sion][vocal] appartenance écartée {} ({}) : created_ts={:?} expires={:?} expires_ts={:?} origin_ts={} maintenant={} memberships={}",
        ev.expediteur,
        c.get("device_id").and_then(Value::as_str).unwrap_or("?"),
        c.get("created_ts"),
        c.get("expires"),
        c.get("expires_ts"),
        ev.ts,
        maintenant,
        c.get("memberships").is_some(),
    );
}

/// Usable call declarations (valid content, known device and author), to find
/// the key and the date of a participant seen in LiveKit.
pub(crate) fn declarations(evenements: &[EvenementAppel]) -> Vec<DeclarationAppel> {
    evenements
        .iter()
        .filter(|ev| a_contenu_appel(ev))
        .filter_map(|ev| {
            let device_id = ev.contenu.get("device_id").and_then(Value::as_str).filter(|d| !d.is_empty())?;
            Some(DeclarationAppel {
                state_key: ev.cle_etat.clone(),
                user_id: utilisateur(ev)?,
                device_id: device_id.to_owned(),
                membership_ts: horodatage_declaration(ev),
                origin_server_ts: ev.ts,
                depart_differe: ev.contenu.get(crate::differe::CHAMP_DEPART_DIFFERE) == Some(&Value::Bool(true)),
            })
        })
        .collect()
}

/// Active participants, once per user (first occurrence). `profil(id)` gives
/// the display name and avatar URL when known. A declaration invalidated by a
/// witness is dropped first.
pub(crate) fn participants(
    evenements: &[EvenementAppel],
    temoins: &[EvenementTemoin],
    maintenant: i64,
    temoin_membre: impl Fn(&str) -> bool,
    profil: impl Fn(&str) -> (Option<String>, Option<String>),
) -> Vec<UtilisateurVocal> {
    let mut rang: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut liste: Vec<UtilisateurVocal> = Vec::new();
    for ev in evenements {
        if let Some(temoin) = temoin_invalide(ev, temoins, &temoin_membre) {
            signaler_invalidation(ev, temoin);
            continue;
        }
        if !est_actif(ev, maintenant) {
            signaler_ecarte(ev, maintenant);
            continue;
        }
        let Some(id) = utilisateur(ev) else { continue };
        // Phone or computer, per device: the same account can be in the call
        // from both.
        let mobile = matches!(ev.contenu.get("sion_platform").and_then(Value::as_str), Some("android" | "ios"));
        // Fields specific to Sion: missing from another client.
        let muted = ev.contenu.get("sion_muted") == Some(&Value::Bool(true));
        let deafened = ev.contenu.get("sion_deafened") == Some(&Value::Bool(true));
        let appareil = ev
            .contenu
            .get("device_id")
            .and_then(Value::as_str)
            .map(|id| AppareilVocal {
                id: id.to_owned(),
                muted,
                deafened,
                mobile,
                membership_ts: horodatage_declaration(ev),
                origin_server_ts: ev.ts,
            });
        if let Some(&i) = rang.get(&id) {
            let deja = &mut liste[i];
            deja.devices.extend(appareil);
            deja.mobile_only &= mobile;
            continue;
        }
        rang.insert(id.clone(), liste.len());
        let (nom, avatar) = profil(&id);
        liste.push(UtilisateurVocal {
            name: nom.unwrap_or_else(|| partie_locale(&id)),
            avatar_url: avatar,
            role: "user",
            speaking: false,
            muted,
            deafened,
            devices: appareil.into_iter().collect(),
            mobile_only: mobile,
            id,
        });
    }
    liste
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_790_000_000_000;

    fn ev(expediteur: &str, contenu: Value) -> EvenementAppel {
        EvenementAppel {
            expediteur: expediteur.into(),
            cle_etat: format!("_{expediteur}_dev1_m.call"),
            contenu,
            ts: NOW,
        }
    }

    fn liste(evs: &[EvenementAppel]) -> Vec<UtilisateurVocal> {
        participants(evs, &[], NOW, |_| true, |_| (None, None))
    }

    fn temoin(cle: &str, expediteur: &str, vise: &str, membership_ts: i64, left_ts: i64, reason: &str) -> EvenementTemoin {
        EvenementTemoin {
            expediteur: expediteur.into(),
            cle_etat: cle.into(),
            // Written at the time of the cut, as a real client does.
            ts: left_ts,
            contenu: json!({
                "user_id": vise,
                "device_id": "dev1",
                "membership_ts": membership_ts,
                "left_ts": left_ts,
                "reason": reason,
            }),
        }
    }

    #[test]
    fn membre_actif_nouveau_format_sans_expiration() {
        assert_eq!(
            liste(&[ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }))]),
            vec![UtilisateurVocal {
                id: "@alice:hs".into(),
                name: "alice".into(),
                role: "user",
                avatar_url: None,
                speaking: false,
                muted: false,
                deafened: false,
                devices: vec![AppareilVocal { id: "dev1".into(), muted: false, deafened: false, mobile: false, membership_ts: NOW, origin_server_ts: NOW }],
                mobile_only: false,
            }]
        );
    }

    #[test]
    fn etat_et_plateforme_par_appareil() {
        let mut pc = ev("@alice:hs", json!({ "application": "m.call", "device_id": "PC", "sion_platform": "linux", "sion_muted": true }));
        pc.cle_etat = "_@alice:hs_PC_m.call".into();
        let mut tel = ev("@alice:hs", json!({ "application": "m.call", "device_id": "TEL", "sion_platform": "android" }));
        tel.cle_etat = "_@alice:hs_TEL_m.call".into();
        let bob = ev("@bob:hs", json!({ "application": "m.call", "device_id": "B", "sion_platform": "android" }));

        let l = liste(&[pc, tel, bob]);
        assert_eq!(l.len(), 2, "un utilisateur, une ligne");
        // Muted on the computer, not on the phone: each its own.
        assert_eq!(
            l[0].devices,
            vec![
                AppareilVocal { id: "PC".into(), muted: true, deafened: false, mobile: false, membership_ts: NOW, origin_server_ts: NOW },
                AppareilVocal { id: "TEL".into(), muted: false, deafened: false, mobile: true, membership_ts: NOW, origin_server_ts: NOW },
            ]
        );
        assert!(!l[0].mobile_only, "Alice est aussi sur ordinateur");
        assert!(l[1].mobile_only);
        // Client without `sion_platform`: not a phone.
        assert!(!liste(&[ev("@c:hs", json!({ "application": "m.call", "device_id": "C" }))])[0].devices[0].mobile);
    }

    #[test]
    fn expiration_comptee_depuis_la_jonction() {
        // Renewed: `expires` of 6 h from a joining 7.5 h ago, rewritten 2.5 h
        // ago: expired for 1.5 h.
        let h = 3_600_000;
        let mut e = ev("@picsou:hs", json!({ "application": "m.call", "device_id": "dev1", "expires": 6 * h, "created_ts": NOW - 15 * h / 2 }));
        e.ts = NOW - 5 * h / 2;
        assert!(liste(&[e.clone()]).is_empty());
        // Still in time: joined 5 h ago.
        e.contenu["created_ts"] = json!(NOW - 5 * h);
        assert_eq!(liste(&[e]).len(), 1);
    }

    #[test]
    fn nouveau_format_expire_exclu() {
        let mut e = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1", "expires_ts": NOW - 1000 }));
        e.ts = NOW - 5000;
        assert!(liste(&[e]).is_empty());
    }

    #[test]
    fn nouveau_format_expiration_future_garde() {
        let e = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1", "expires_ts": NOW + 60_000 }));
        assert_eq!(liste(&[e]).len(), 1);
    }

    #[test]
    fn expiration_relative_nouveau_format() {
        let mut expire = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1", "expires": 1000 }));
        expire.ts = NOW - 5000;
        assert!(liste(&[expire]).is_empty());
        let mut actif = ev("@bob:hs", json!({ "application": "m.call", "device_id": "dev1", "expires": 60_000 }));
        actif.ts = NOW - 1000;
        assert_eq!(liste(&[actif]).len(), 1);
    }

    #[test]
    fn ancien_format_une_entree_active_suffit() {
        let e = ev("@alice:hs", json!({ "memberships": [{ "expires_ts": NOW - 1000 }, { "expires_ts": NOW + 60_000 }] }));
        assert_eq!(liste(&[e]).len(), 1);
    }

    #[test]
    fn contenu_vide_depart_absent() {
        assert!(liste(&[ev("@alice:hs", json!({}))]).is_empty());
    }

    #[test]
    fn multi_appareils_dedoublonne() {
        let mut a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }));
        a.cle_etat = "_@alice:hs_dev1_m.call".into();
        let mut b = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev2" }));
        b.cle_etat = "_@alice:hs_dev2_m.call".into();
        assert_eq!(liste(&[a, b]).len(), 1);
    }

    #[test]
    fn mute_et_sourdine_propres_a_sion() {
        let e = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1", "sion_muted": true, "sion_deafened": true }));
        let l = liste(&[e]);
        assert!(l[0].muted && l[0].deafened);
    }

    #[test]
    fn client_non_sion_ni_mute_ni_sourdine() {
        let l = liste(&[ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }))]);
        assert!(!l[0].muted && !l[0].deafened);
    }


    #[test]
    fn sans_expediteur_on_lit_la_cle_d_etat() {
        let mut e = ev("", json!({ "application": "m.call", "device_id": "dev1" }));
        e.cle_etat = "_@carol:hs_dev9_m.call".into();
        assert_eq!(liste(&[e])[0].id, "@carol:hs");
    }

    #[test]
    fn salon_vocal_meme_si_la_presence_a_expire() {
        let mut e = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1", "expires_ts": NOW - 1 }));
        e.ts = NOW - 10;
        assert!(a_contenu_appel(&e));
        assert!(!a_contenu_appel(&ev("@alice:hs", json!({}))));
        assert!(!a_contenu_appel(&ev("@alice:hs", json!({ "memberships": [] }))));
    }

    #[test]
    fn le_profil_fournit_nom_et_avatar() {
        let l = participants(
            &[ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }))],
            &[],
            NOW,
            |_| true,
            |_| (Some("Alice".into()), Some("https://hs/a.png".into())),
        );
        assert_eq!((l[0].name.as_str(), l[0].avatar_url.as_deref()), ("Alice", Some("https://hs/a.png")));
    }

    // --- Departure witness (`com.sion.call.left`) ---

    #[test]
    fn temoin_invalide_la_declaration_visee() {
        let a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }));
        let t = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW, NOW, "timeout");
        let l = participants(std::slice::from_ref(&a), std::slice::from_ref(&t), NOW, |_| true, |_| (None, None));
        assert!(l.is_empty(), "la déclaration visée est écartée");
    }

    #[test]
    fn temoin_seulement_aussi_recent_que_la_declaration() {
        let a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }));
        let vieux = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW - 1, NOW - 1, "timeout");
        assert_eq!(liste(&[a.clone()]).len(), 1);
        assert_eq!(
            participants(std::slice::from_ref(&a), std::slice::from_ref(&vieux), NOW, |_| true, |_| (None, None)).len(),
            1,
            "un témoin antérieur à la déclaration ne l'invalide pas"
        );
        let recent = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW + 1, NOW + 1, "timeout");
        assert!(participants(std::slice::from_ref(&a), std::slice::from_ref(&recent), NOW, |_| true, |_| (None, None)).is_empty());
        // A declaration rewritten after the witness comes back, even with the
        // same joining time: the `origin_server_ts` of the write decides.
        let mut nouvelle = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1", "created_ts": NOW + 2 }));
        nouvelle.ts = NOW + 2;
        assert_eq!(
            participants(std::slice::from_ref(&nouvelle), std::slice::from_ref(&recent), NOW + 2, |_| true, |_| (None, None)).len(),
            1
        );
    }

    #[test]
    fn un_temoin_ne_peut_pas_viser_sa_propre_declaration() {
        let a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }));
        let t = temoin(&a.cle_etat, "@alice:hs", "@alice:hs", NOW, NOW, "timeout");
        assert_eq!(participants(std::slice::from_ref(&a), std::slice::from_ref(&t), NOW, |_| true, |_| (None, None)).len(), 1);
    }

    #[test]
    fn un_temoin_non_membre_du_salon_est_ignore() {
        let a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }));
        let t = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW, NOW, "timeout");
        assert_eq!(
            participants(std::slice::from_ref(&a), std::slice::from_ref(&t), NOW, |u| u != "@bob:hs", |_| (None, None)).len(),
            1
        );
    }

    #[test]
    fn un_temoin_d_un_autre_appareil_n_affecte_pas_celui_ci() {
        let a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }));
        let t = temoin("_@alice:hs_dev2_m.call", "@bob:hs", "@alice:hs", NOW, NOW, "timeout");
        assert_eq!(participants(std::slice::from_ref(&a), std::slice::from_ref(&t), NOW, |_| true, |_| (None, None)).len(), 1);
    }

    #[test]
    fn un_temoin_mal_forme_ou_mensonger_est_ignore() {
        let a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }));
        // `left_ts` is the only date that decides: without it, the witness hides
        // nothing.
        let mut sans_left = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW, NOW, "timeout");
        sans_left.contenu.as_object_mut().unwrap().remove("left_ts");
        assert_eq!(participants(std::slice::from_ref(&a), std::slice::from_ref(&sans_left), NOW, |_| true, |_| (None, None)).len(), 1);
        // `membership_ts` is only informative: its absence prevents nothing.
        let mut sans_jonction = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW, NOW, "timeout");
        sans_jonction.contenu.as_object_mut().unwrap().remove("membership_ts");
        assert!(participants(std::slice::from_ref(&a), std::slice::from_ref(&sans_jonction), NOW, |_| true, |_| (None, None)).is_empty());
        let autre_user = temoin(&a.cle_etat, "@bob:hs", "@carol:hs", NOW, NOW, "timeout");
        assert_eq!(participants(std::slice::from_ref(&a), std::slice::from_ref(&autre_user), NOW, |_| true, |_| (None, None)).len(), 1);
    }

    #[test]
    fn temoin_retracte_est_ignore() {
        // Automatic retraction by a client: same state key, content marked
        // `retracted` and WITHOUT `left_ts`. The declaration must be visible
        // again.
        let a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }));
        let mut t = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW, NOW, "timeout");
        t.contenu = json!({
            "retracted": true,
            "retracted_ts": NOW + 1,
            "retracted_by": "@bob:hs",
            "user_id": "@alice:hs",
            "device_id": "dev1",
        });
        let l = participants(std::slice::from_ref(&a), std::slice::from_ref(&t), NOW, |_| true, |_| (None, None));
        assert_eq!(l.len(), 1, "un témoin rétracté ne masque plus personne");
        assert!(temoin_invalide(&a, std::slice::from_ref(&t), |_| true).is_none());
    }

    #[test]
    fn declaration_non_reecrite_apres_le_temoin_reste_masquee() {
        let mut a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1", "created_ts": NOW - 5000 }));
        a.ts = NOW - 1000;
        let t = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW - 5000, NOW, "timeout");
        assert!(
            participants(std::slice::from_ref(&a), std::slice::from_ref(&t), NOW, |_| true, |_| (None, None)).is_empty(),
            "la déclaration est antérieure au témoin : masquée"
        );
    }

    #[test]
    fn reconnexion_meme_jonction_declaration_reecrite_apres_le_temoin_est_visible() {
        // Cut for 20 s, witness published at NOW, then reconnection in the same
        // process: `created_ts` unchanged, but a new write.
        let mut a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1", "created_ts": NOW - 5000 }));
        a.ts = NOW + 1;
        let t = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW - 5000, NOW, "timeout");
        assert_eq!(
            participants(std::slice::from_ref(&a), std::slice::from_ref(&t), NOW + 1, |_| true, |_| (None, None)).len(),
            1,
            "déclaration réécrite APRÈS le témoin : visible malgré la même jonction"
        );
    }

    #[test]
    fn un_left_ts_futur_ne_masque_pas_une_declaration_reecrite() {
        // A witness dated far in the future only holds from its arrival on the
        // server.
        let mut t = temoin("_@alice:hs_dev1_m.call", "@bob:hs", "@alice:hs", NOW, 9_000_000_000_000_000, "timeout");
        t.ts = NOW;
        let mut a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }));
        a.ts = NOW - 1;
        assert!(
            participants(std::slice::from_ref(&a), std::slice::from_ref(&t), NOW, |_| true, |_| (None, None)).is_empty(),
            "la déclaration antérieure au témoin reste masquée"
        );
        a.ts = NOW + 1;
        assert_eq!(
            participants(std::slice::from_ref(&a), std::slice::from_ref(&t), NOW + 1, |_| true, |_| (None, None)).len(),
            1,
            "la réécriture postérieure au témoin réapparaît malgré le left_ts futur"
        );
    }

    #[test]
    fn temoin_sans_left_ts_est_ignore() {
        let a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1" }));
        let mut t = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW, NOW, "timeout");
        t.contenu.as_object_mut().unwrap().remove("left_ts");
        assert_eq!(
            participants(std::slice::from_ref(&a), std::slice::from_ref(&t), NOW, |_| true, |_| (None, None)).len(),
            1,
            "un témoin sans left_ts ne masque jamais"
        );
    }

    #[test]
    fn ancien_format_memberships_et_temoin() {
        let mut a = ev(
            "@alice:hs",
            json!({ "memberships": [{ "application": "m.call", "device_id": "dev1", "created_ts": NOW - 5000, "expires": 60_000 }] }),
        );
        a.ts = NOW - 10_000;
        let t = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW - 4000, NOW, "timeout");
        assert!(participants(std::slice::from_ref(&a), std::slice::from_ref(&t), NOW, |_| true, |_| (None, None)).is_empty());
        // Without `created_ts` in the old format, the date of the event decides.
        let mut b = ev("@bob:hs", json!({ "memberships": [{ "application": "m.call", "device_id": "dev1", "expires": 60_000 }] }));
        b.ts = NOW - 3000;
        let tb = temoin(&b.cle_etat, "@alice:hs", "@bob:hs", NOW - 3000, NOW, "timeout");
        assert!(participants(std::slice::from_ref(&b), std::slice::from_ref(&tb), NOW, |_| true, |_| (None, None)).is_empty());
    }

    #[test]
    fn seul_l_appareil_vise_disparait() {
        let mut pc = ev("@alice:hs", json!({ "application": "m.call", "device_id": "PC" }));
        pc.cle_etat = "_@alice:hs_PC_m.call".into();
        let mut tel = ev("@alice:hs", json!({ "application": "m.call", "device_id": "TEL" }));
        tel.cle_etat = "_@alice:hs_TEL_m.call".into();
        let t = temoin(&pc.cle_etat, "@bob:hs", "@alice:hs", NOW, NOW, "timeout");
        let l = participants(&[pc, tel], std::slice::from_ref(&t), NOW, |_| true, |_| (None, None));
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].devices.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["TEL"]);
    }

    #[test]
    fn declarations_pour_le_temoin() {
        let mut a = ev("@alice:hs", json!({ "application": "m.call", "device_id": "dev1", "created_ts": NOW - 5000 }));
        a.cle_etat = "_@alice:hs_dev1_m.call".into();
        let mut marquee = ev(
            "@bob:hs",
            json!({ "application": "m.call", "device_id": "dev2", "com.sion.delayed_leave": true }),
        );
        marquee.cle_etat = "_@bob:hs_dev2_m.call".into();
        let vide = ev("@carol:hs", json!({}));
        let liste = declarations(&[a, marquee, vide]);
        assert_eq!(liste.len(), 2);
        assert_eq!(liste[0], DeclarationAppel {
            state_key: "_@alice:hs_dev1_m.call".into(),
            user_id: "@alice:hs".into(),
            device_id: "dev1".into(),
            membership_ts: NOW - 5000,
            origin_server_ts: NOW,
            depart_differe: false,
        });
        assert_eq!(liste[1].membership_ts, NOW, "sans created_ts, la date de l'événement");
        assert!(liste[1].depart_differe, "marqueur de départ différé lu dans le contenu");
        // A value other than the boolean `true` does not count.
        let faux = ev("@dave:hs", json!({ "application": "m.call", "device_id": "dev3", "com.sion.delayed_leave": "oui" }));
        assert!(!declarations(&[faux])[0].depart_differe);
    }
}
