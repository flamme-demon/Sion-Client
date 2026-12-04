//! Participants vocaux lus dans l'état `org.matrix.msc3401.call.member` :
//! visibles dans la barre latérale sans avoir rejoint l'appel.
//!
//! Port fidèle de `extractVoiceUsers` (src/stores/useMatrixStore.ts), tests
//! compris : deux formats (l'ancien avec `memberships[]`, le nouveau par
//! appareil de MSC4143), expiration absolue ou relative, mute / sourdine
//! propres à Sion. Pur : l'heure du SERVEUR est passée par l'appelant — une
//! horloge locale fausse vidait sinon la liste des participants.
//!
//! Y compris le **témoin de départ** (`com.sion.call.left`) : un participant
//! coupé par LiveKit laisse sa déclaration valable jusqu'à son expiration
//! (~1 h). Un autre membre du salon peut écrire, à la clé EXACTE de cette
//! déclaration, un témoin qui l'invalide jusqu'à sa prochaine RÉÉCRITURE
//! (`origin_server_ts`, et non `created_ts`, préservé aux renouvellements).
use serde::Serialize;
use serde_json::Value;

/// Type d'état du témoin de départ (`com.sion.call.left`), à la clé d'état
/// exacte de la déclaration `call.member` qu'il invalide.
pub const TYPE_TEMOIN_APPEL: &str = "com.sion.call.left";

/// Un événement d'état `call.member` tel que lu dans le salon.
#[derive(Clone, Debug)]
pub(crate) struct EvenementAppel {
    pub expediteur: String,
    pub cle_etat: String,
    pub contenu: Value,
    /// `origin_server_ts` (ms).
    pub ts: i64,
}

/// Un témoin de départ (`com.sion.call.left`) lu dans l'état du salon.
#[derive(Clone, Debug)]
pub(crate) struct EvenementTemoin {
    pub expediteur: String,
    pub cle_etat: String,
    pub contenu: Value,
    /// `origin_server_ts` (ms) du témoin : borne son `left_ts`, que
    /// l'auteur choisit librement.
    pub ts: i64,
}

/// Une déclaration d'appel, telle que l'interface la lit pour écrire un témoin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclarationAppel {
    pub state_key: String,
    pub user_id: String,
    pub device_id: String,
    /// `created_ts` (jonction), informatif : préservé à chaque renouvellement.
    pub membership_ts: i64,
    /// `origin_server_ts` de la DERNIÈRE écriture de la déclaration : c'est
    /// lui qui date la version courante pour un témoin de départ.
    pub origin_server_ts: i64,
    /// Le client a déposé un départ différé MSC4140
    /// (`com.sion.delayed_leave`) : le serveur écrira lui-même le départ, un
    /// témoin en plus masquerait la déclaration sans raison.
    pub depart_differe: bool,
}

/// Miroir de `VoiceChannelUser` (src/types/matrix.ts).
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
    /// Chacun de ses appareils en appel : on peut y être depuis le PC et le
    /// téléphone, avec un micro coupé sur l'un et ouvert sur l'autre (29/09).
    pub devices: Vec<AppareilVocal>,
    /// Tous ses appareils en appel sont des téléphones.
    pub mobile_only: bool,
}

/// Un appareil en appel (une appartenance `call.member` par appareil).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppareilVocal {
    pub id: String,
    pub muted: bool,
    pub deafened: bool,
    /// `sion_platform` : téléphone (android, ios).
    pub mobile: bool,
    /// Jonction de la déclaration de cet appareil (`created_ts`, sinon date
    /// de l'événement) : informative, préservée aux renouvellements.
    pub membership_ts: i64,
    /// `origin_server_ts` de la dernière écriture : un témoin local ne vaut
    /// que tant que la déclaration n'a pas été réécrite après lui.
    pub origin_server_ts: i64,
}

/// Vérité au sens de JavaScript : `null`, `false`, `0`, `""` sont faux.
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

/// Une adhésion (entrée de `memberships[]`, ou le contenu entier au nouveau
/// format) est-elle encore valable à l'instant `maintenant` ?
///
/// `expires` court depuis la JONCTION (`created_ts`), comme pour MatrixRTC
/// (`CallMembership.getAbsoluteExpiry`), pas depuis la dernière réécriture :
/// chaque renouvellement ajoute une heure à `expires` en gardant
/// `created_ts`. Compté depuis l'événement, un client parti sans le dire
/// restait affiché des heures après que l'appel l'avait oublié (picsou, 27/09 :
/// `expires` 6 h, jonction il y a 7,5 h, réécrit il y a 2,5 h). Le moteur JS
/// (`extractVoiceUsers`) a encore ce défaut.
fn valable(adhesion: &Value, ts_origine: i64, maintenant: i64) -> bool {
    if let Some(fin) = nombre(adhesion.get("expires_ts")) {
        return fin > maintenant;
    }
    let jonction = nombre(adhesion.get("created_ts")).unwrap_or(ts_origine);
    if let (Some(duree), true) = (nombre(adhesion.get("expires")), jonction != 0) {
        return jonction + duree > maintenant;
    }
    true // aucune expiration connue : présumé actif
}

/// Horodatage de JONCTION de la déclaration (`created_ts`, sinon `ev.ts`) —
/// informatif, et seule référence pour l'expiration (`valable`). Ne plus s'en
/// servir pour décider d'un témoin : il est préservé à chaque renouvellement,
/// donc une reconnexion dans le même processus gardait le même `created_ts`.
/// L'ancien format place ces dates dans `memberships[]`.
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

/// Le témoin qui invalide `declaration`, s'il existe : même clé d'état,
/// `left_ts` (heure serveur de la coupure) au moins aussi récent que
/// l'`origin_server_ts` de la DERNIÈRE écriture de la déclaration, témoin
/// distinct de la personne visée et membre rejoint du salon. `None` sinon —
/// y compris pour un témoin mal formé (sans `left_ts`), qui ne doit jamais
/// masquer quelqu'un.
///
/// On ne compare PAS `membership_ts` (`created_ts`) : il est préservé par le
/// renouvellement périodique et par une reconnexion dans le même processus.
/// Après une coupure réseau de 20 s, B revenait avec le même `created_ts` et
/// restait masqué jusqu'à l'expiration (~1 h). La version qui fait foi est
/// celle de l'événement courant (`ev.ts`) : une réécriture postérieure au
/// témoin le rend caduc, une déclaration non réécrite reste masquée.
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
        // Personne ne peut témoigner contre soi-même, ni un non-membre.
        if temoin.expediteur == cible || !est_membre(&temoin.expediteur) {
            return false;
        }
        // `left_ts` absent ou illisible : témoin ignoré (jamais masquant).
        let Some(left_ts) = nombre(temoin.contenu.get("left_ts")) else { return false };
        // `left_ts` vient du client qui écrit le témoin : une date future
        // masquerait la personne visée même après ses réécritures. Le témoin
        // ne peut pas parler d'une coupure postérieure à sa propre arrivée
        // sur le serveur.
        if declaration.ts > left_ts.min(temoin.ts) {
            return false;
        }
        // `user_id` est informatif : s'il est là, il doit désigner la même
        // personne que la déclaration.
        match temoin.contenu.get("user_id").and_then(Value::as_str) {
            Some(u) => u == cible,
            None => true,
        }
    })
}

/// Journal : une déclaration écartée par un témoin, une seule fois par clé et
/// par version de déclaration (`origin_server_ts`) — de quoi comprendre un
/// fantôme disparu, et sa réapparition après réécriture.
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

/// Participant actif (expiration comprise) — pour la liste des participants.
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

/// Contenu d'appel non vide, SANS regarder l'expiration : c'est ce qui fait
/// d'un salon un salon vocal (`hasCallMembers` du moteur JS).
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

/// Identifiant du participant : l'expéditeur, sinon la clé d'état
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

/// Partie locale d'un identifiant (`@alice:hs` → `alice`), dernier repli du nom.
pub(crate) fn partie_locale(id: &str) -> String {
    id.strip_prefix('@')
        .and_then(|r| r.split(':').next())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| id.to_owned())
}

/// Journal : une appartenance non vide écartée (expirée…), une seule fois par
/// événement — de quoi comprendre un participant entendu mais pas affiché.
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

/// Déclarations d'appel exploitables (contenu valable, appareil et auteur
/// connus), pour retrouver la clé et l'horodatage d'un participant observé
/// dans LiveKit.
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

/// Participants actifs, dédoublonnés par utilisateur (première occurrence).
/// `profil(id)` donne le nom affiché et l'URL d'avatar, s'ils sont connus.
/// Une déclaration invalidée par un témoin est écartée avant tout le reste.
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
        // Téléphone ou ordinateur, par appareil : un même utilisateur peut
        // être en appel des deux.
        let mobile = matches!(ev.contenu.get("sion_platform").and_then(Value::as_str), Some("android" | "ios"));
        // Champs propres à Sion : absents chez un client non-Sion.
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
    //! Les 9 cas de `src/stores/extractVoiceUsers.test.ts`, à l'identique.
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
            // Écrit au moment de la coupure, comme le fait un vrai client.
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
        // Micro coupé sur le PC, ouvert sur le téléphone : chacun le sien.
        assert_eq!(
            l[0].devices,
            vec![
                AppareilVocal { id: "PC".into(), muted: true, deafened: false, mobile: false, membership_ts: NOW, origin_server_ts: NOW },
                AppareilVocal { id: "TEL".into(), muted: false, deafened: false, mobile: true, membership_ts: NOW, origin_server_ts: NOW },
            ]
        );
        assert!(!l[0].mobile_only, "Alice est aussi sur ordinateur");
        assert!(l[1].mobile_only);
        // Client sans `sion_platform` : pas un téléphone.
        assert!(!liste(&[ev("@c:hs", json!({ "application": "m.call", "device_id": "C" }))])[0].devices[0].mobile);
    }

    #[test]
    fn expiration_comptee_depuis_la_jonction() {
        // Renouvelée : `expires` de 6 h depuis une jonction il y a 7,5 h,
        // réécrite il y a 2,5 h — expirée depuis 1,5 h.
        let h = 3_600_000;
        let mut e = ev("@picsou:hs", json!({ "application": "m.call", "device_id": "dev1", "expires": 6 * h, "created_ts": NOW - 15 * h / 2 }));
        e.ts = NOW - 5 * h / 2;
        assert!(liste(&[e.clone()]).is_empty());
        // Toujours dans les temps : jonction il y a 5 h.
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

    // Au-delà du port : cas propres au Rust.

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

    // ── Témoin de départ (`com.sion.call.left`) ─────────────────────────────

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
        // Une déclaration réécrite après le témoin réapparaît, même à jonction
        // égale : c'est l'`origin_server_ts` de l'écriture qui fait foi.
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
        // `left_ts` est la seule date qui décide : absent, le témoin ne masque pas.
        let mut sans_left = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW, NOW, "timeout");
        sans_left.contenu.as_object_mut().unwrap().remove("left_ts");
        assert_eq!(participants(std::slice::from_ref(&a), std::slice::from_ref(&sans_left), NOW, |_| true, |_| (None, None)).len(), 1);
        // `membership_ts` n'est plus qu'informatif : son absence n'empêche rien.
        let mut sans_jonction = temoin(&a.cle_etat, "@bob:hs", "@alice:hs", NOW, NOW, "timeout");
        sans_jonction.contenu.as_object_mut().unwrap().remove("membership_ts");
        assert!(participants(std::slice::from_ref(&a), std::slice::from_ref(&sans_jonction), NOW, |_| true, |_| (None, None)).is_empty());
        let autre_user = temoin(&a.cle_etat, "@bob:hs", "@carol:hs", NOW, NOW, "timeout");
        assert_eq!(participants(std::slice::from_ref(&a), std::slice::from_ref(&autre_user), NOW, |_| true, |_| (None, None)).len(), 1);
    }

    #[test]
    fn temoin_retracte_est_ignore() {
        // Rétractation automatique d'un client GPUI : même clé d'état, contenu
        // marqué `retracted` et SANS `left_ts`. Le moteur doit rendre la
        // déclaration visible (et les clients Tauri aussi, sans auto-réparation).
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
        // B coupé 20 s, témoin publié à NOW, puis B se reconnecte dans le
        // même processus : `created_ts` inchangé, mais nouvelle écriture.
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
        // Un membre écrit un témoin daté de très loin dans le futur : il ne
        // vaut qu'à partir de son arrivée sur le serveur.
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
        // Sans `created_ts` dans l'ancien format : la date de l'événement fait foi.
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
        // Une valeur qui n'est pas le booléen `true` ne compte pas.
        let faux = ev("@dave:hs", json!({ "application": "m.call", "device_id": "dev3", "com.sion.delayed_leave": "oui" }));
        assert!(!declarations(&[faux])[0].depart_differe);
    }
}
