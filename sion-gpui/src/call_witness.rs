//! Departure witness of a call (`com.sion.call.left`) and local fallback cache:
//! a participant cut by LiveKit leaves their `call.member` declaration valid
//! until it expires (~1 h). When the witness event could not be published
//! (rights, network), the display keeps the same rule locally until the next
//! LiveKit connection or the disappearance of the declaration.
//!
//! Pure module: no GPUI access, network or clock of its own.
use std::collections::BTreeSet;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use sion_matrix::{DeclarationAppel, EtatSalon, Salon};

/// Beyond this, the oldest witnesses are forgotten: the cache must not grow
/// over the years of use.
pub(crate) const MAX_TEMOINS: usize = 200;

/// Grace delay before ANY witness is published. A client cut briefly (network,
/// sleep) must be able to come back to LiveKit without leaving a witness that
/// would hide it: the clients that do not repair themselves ignore the witness
/// and only rewrite their declaration at their next periodic renewal (~50 min).
pub(crate) const GRACE_TEMOIN: std::time::Duration = std::time::Duration::from_secs(45);

/// Extra wait of the publishers that were not elected: the time for the elected
/// one to publish, before reading the state again.
pub(crate) const ATTENTE_AUTRE_PUBLIEUR: std::time::Duration = std::time::Duration::from_secs(10);

/// Signature window of a local cut: two distinct peers who "leave" less than 3
/// s apart are not two real departures, it is the user's own link to the SFU
/// that has just dropped.
pub(crate) const FENETRE_COUPURE_LOCALE: Duration = Duration::from_secs(3);

/// Margin before the cut: a connection event of the user's OWN LiveKit session
/// up to 10 s before it explains why the peers disappeared.
pub(crate) const MARGE_AVANT_COUPURE: Duration = Duration::from_secs(10);

/// Outcome of the grace delay before a witness is published.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SuiteTemoin {
    /// Nothing came back: publish `com.sion.call.left`.
    Publier,
    /// The same identity (user + device) reappeared in LiveKit: its declaration
    /// is valid, do not hide it.
    AnnulerReconnexion,
    /// The local voice session was left or replaced: nothing to observe any
    /// more, do not publish.
    AnnulerSession,
    /// The user's OWN session had a cut (Reconnecting, Reconnected, resumption,
    /// connection state, lost quality) or several peers disappeared together:
    /// the observed "departures" are those of its own link, no witness may be
    /// published.
    AnnulerCoupureLocale,
}

/// Decides, at the end of the grace delay, whether to publish the witness or
/// cancel it. `reconnecte`: the same identity (user + device) was seen again in
/// LiveKit during the grace. `session_active`: the generation of the local
/// voice session has not changed since the cut. `coupure_locale`: the local
/// session had a connection event in the window, or several peers left
/// together.
pub(crate) fn suite_apres_grace(
    reconnecte: bool,
    session_active: bool,
    coupure_locale: bool,
) -> SuiteTemoin {
    if reconnecte {
        SuiteTemoin::AnnulerReconnexion
    } else if coupure_locale {
        SuiteTemoin::AnnulerCoupureLocale
    } else if !session_active {
        SuiteTemoin::AnnulerSession
    } else {
        SuiteTemoin::Publier
    }
}

/// True when a connection event of the user's OWN LiveKit session fell in the
/// window `[start of the cut - 10 s, now]`. `dernier`: time of the last local
/// event (Reconnecting, Reconnected, change of state, lost quality), monotonic
/// clock.
pub(crate) fn evenement_local_dans_fenetre(dernier: Option<Instant>, debut_coupure: Instant) -> bool {
    dernier.is_some_and(|instant| instant + MARGE_AVANT_COUPURE >= debut_coupure)
}

/// True when at least two DISTINCT peers "disappeared" less than 3 s apart:
/// signature of a local cut, not of two real departures. `deconnexions`:
/// LiveKit identity and local time of each recent `ParticipantDisconnected`.
pub(crate) fn coupure_locale_signature(deconnexions: &[(String, Instant)]) -> bool {
    for (index, (identite, instant)) in deconnexions.iter().enumerate() {
        for (autre, autre_instant) in &deconnexions[index + 1..] {
            if identite == autre {
                // The same peer dropping again is not a local cut.
                continue;
            }
            let ecart = if instant >= autre_instant {
                instant.duration_since(*autre_instant)
            } else {
                autre_instant.duration_since(*instant)
            };
            if ecart <= FENETRE_COUPURE_LOCALE {
                return true;
            }
        }
    }
    false
}

/// Cuts waiting for the grace delay: LiveKit identity -> token.
///
/// The key is the COMPLETE LiveKit identity (`@user:server:DEVICE`): another
/// device of the same user does not touch the wait. A new cut of the same
/// identity replaces the token, which cancels the publication of the previous
/// one.
#[derive(Debug, Default)]
pub(crate) struct AttentesTemoin {
    jetons: std::collections::HashMap<String, u64>,
    prochain: u64,
}

impl AttentesTemoin {
    /// Records a cut and returns the token of this wait.
    pub(crate) fn ouvrir(&mut self, identite: &str) -> u64 {
        self.prochain += 1;
        let jeton = self.prochain;
        self.jetons.insert(identite.to_owned(), jeton);
        jeton
    }

    /// Cancels the wait of this EXACT identity (same user AND same device).
    /// Returns `true` when a wait was cancelled.
    pub(crate) fn annuler(&mut self, identite: &str) -> bool {
        self.jetons.remove(identite).is_some()
    }

    /// True when this cut is still waiting (token neither cancelled nor
    /// replaced).
    pub(crate) fn en_attente(&self, identite: &str, jeton: u64) -> bool {
        self.jetons.get(identite) == Some(&jeton)
    }

    /// Removes the wait when it is still that of this token.
    pub(crate) fn clore(&mut self, identite: &str, jeton: u64) {
        if self.en_attente(identite, jeton) {
            self.jetons.remove(identite);
        }
    }

    /// Clears all the waits (probable local cut: the observed "departures" are
    /// not real) and returns how many were cancelled.
    pub(crate) fn vider(&mut self) -> usize {
        let n = self.jetons.len();
        self.jetons.clear();
        n
    }
}

/// A local witness, kept in the preferences.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TemoinLocal {
    pub salon: String,
    /// EXACT state key of the target declaration.
    pub state_key: String,
    pub user_id: String,
    pub device_id: String,
    /// Joining time of the target declaration (`created_ts` or date of the
    /// event): for INFORMATION only, the decision compares `left_ts` with the
    /// `origin_server_ts` of the last write.
    pub membership_ts: i64,
    /// Estimated server time of the cut: the witness only holds as long as the
    /// declaration was not rewritten after this date.
    pub left_ts: i64,
}

/// Reverse of the LiveKit identity `@user:server:DEVICE`, a single
/// implementation shared with the core (`sion_matrix::identite_decomposee`):
/// the departure witness and the reading of the participants must split it the
/// same way.
pub(crate) use sion_matrix::identite_decomposee;

/// Matrix user of a LiveKit identity, falling back to the raw identity.
pub(crate) fn utilisateur_de_identite(identite: &str) -> String {
    identite_decomposee(identite)
        .map(|(utilisateur, _)| utilisateur)
        .unwrap_or_else(|| identite.to_owned())
}

/// Adds (or refreshes) a witness, then limits the size of the cache.
pub(crate) fn ajouter(entrees: &mut Vec<TemoinLocal>, temoin: TemoinLocal) {
    match entrees
        .iter()
        .position(|e| e.salon == temoin.salon && e.state_key == temoin.state_key)
    {
        Some(i) => {
            if temoin.left_ts < entrees[i].left_ts {
                return; // an older witness does not overwrite a more recent one
            }
            entrees[i] = temoin;
        }
        None => entrees.push(temoin),
    }
    entrees.sort_by_key(|e| std::cmp::Reverse(e.left_ts));
    entrees.truncate(MAX_TEMOINS);
}

/// Erases the witnesses of a user (all their devices when `appareil` is empty),
/// for instance when LiveKit sees them again. Returns `true` when the cache has
/// changed.
pub(crate) fn oublier(entrees: &mut Vec<TemoinLocal>, salon: &str, user_id: &str, appareil: &str) -> bool {
    let avant = entrees.len();
    entrees.retain(|e| {
        !(e.salon == salon
            && e.user_id == user_id
            && (appareil.is_empty() || e.device_id == appareil))
    });
    entrees.len() != avant
}

/// Witnesses that concern this room, except for the local user.
pub(crate) fn pour_salon<'a>(entrees: &'a [TemoinLocal], salon: &str, moi: &str) -> Vec<&'a TemoinLocal> {
    entrees
        .iter()
        .filter(|e| e.salon == salon && e.user_id != moi)
        .collect()
}

/// A user only disappears when ALL their devices in the declaration are covered
/// by a witness that still applies (`left_ts` at least as recent as the
/// `origin_server_ts` of their last write). Another active device, or a
/// declaration rewritten after the witness, keeps them displayed. `appareils`:
/// (device_id, origin_server_ts).
pub(crate) fn est_fantome(
    user_id: &str,
    appareils: &[(String, i64)],
    temoins: &[&TemoinLocal],
) -> bool {
    let siens: Vec<&&TemoinLocal> = temoins.iter().filter(|t| t.user_id == user_id).collect();
    if siens.is_empty() {
        return false;
    }
    if appareils.is_empty() {
        return true;
    }
    appareils.iter().all(|(appareil, origin_server_ts)| {
        siens
            .iter()
            .any(|t| t.device_id == *appareil && t.left_ts >= *origin_server_ts)
    })
}

/// Purges the witnesses whose room disappeared, whose device is no longer
/// declared, or whose declaration was REWRITTEN after the witness. Returns
/// `true` when the cache has changed.
pub(crate) fn purger_disparus(entrees: &mut Vec<TemoinLocal>, salons: &[Salon], moi: &str) -> bool {
    let avant = entrees.len();
    entrees.retain(|e| {
        if e.user_id == moi {
            return false;
        }
        salons.iter().any(|salon| {
            salon.id == e.salon
                && salon.voice_users.iter().any(|u| {
                    u.id == e.user_id
                        && u.devices.iter().any(|d| {
                            d.id == e.device_id && d.origin_server_ts <= e.left_ts
                        })
                })
        })
    });
    entrees.len() != avant
}

/// Decides whether the user's own declaration must be rewritten: a witness
/// carries EXACTLY its state key and its `left_ts` is at least as recent as the
/// `origin_server_ts` of the last write. Returns this `left_ts` to repair, or
/// `None`. `deja`: last witness already handled, so that there is a single
/// rewrite per witness even when the state read has not caught up yet.
pub(crate) fn reparation_necessaire(
    ma_cle: &str,
    mon_origin_server_ts: i64,
    temoins: &[sion_matrix::EtatSalon],
    deja: Option<i64>,
) -> Option<i64> {
    let left_ts = temoins
        .iter()
        .filter(|t| t.state_key == ma_cle)
        .filter_map(|t| t.content.get("left_ts").and_then(Value::as_i64))
        .filter(|&ts| ts != 0 && ts >= mon_origin_server_ts)
        .max()?;
    (deja != Some(left_ts)).then_some(left_ts)
}

/// Retraction of a witness: the state to rewrite to make a declaration visible
/// when its owner really is in LiveKit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Retractation {
    /// EXACT state key targeted by the witness.
    pub state_key: String,
    pub user_id: String,
    pub device_id: String,
    /// `left_ts` of the retracted witness: serves as a version (a single write
    /// per witness, a new value triggers again).
    pub left_ts: i64,
}

/// Witnesses to retract: a declaration that has NOT expired, whose owner is in
/// LiveKit, but that a still active `com.sion.call.left` (`left_ts` >=
/// `origin_server_ts`) hides. Any connected GPUI client can do it; the decision
/// is pure and the election is that of the publication (`elu`). The local user
/// is left out: their declaration is repaired by `reparation_necessaire`, not
/// retracted.
///
/// `presentes`: complete LiveKit identities (`@user:server:DEVICE`).
pub(crate) fn retractations_necessaires(
    declarations: &[DeclarationAppel],
    temoins: &[EtatSalon],
    presentes: &[String],
    moi: &str,
) -> Vec<Retractation> {
    let mut liste = Vec::new();
    for declaration in declarations {
        if declaration.user_id == moi {
            continue;
        }
        // Another device of the same user does not make this one visible.
        let identite = format!("{}:{}", declaration.user_id, declaration.device_id);
        if !presentes.iter().any(|presente| presente == &identite) {
            continue;
        }
        let temoin = temoins.iter().find(|temoin| {
            temoin.state_key == declaration.state_key
                && temoin
                    .sender
                    .as_deref()
                    .is_some_and(|sender| sender != declaration.user_id)
                && left_ts(temoin).is_some_and(|left_ts| left_ts >= declaration.origin_server_ts)
        });
        let Some(temoin) = temoin else { continue };
        let Some(left_ts) = left_ts(temoin) else { continue };
        liste.push(Retractation {
            state_key: declaration.state_key.clone(),
            user_id: declaration.user_id.clone(),
            device_id: declaration.device_id.clone(),
            left_ts,
        });
    }
    liste
}

/// `left_ts` of a witness, `None` for an empty or already retracted content:
/// this is what makes the retraction harmless for the engine.
fn left_ts(temoin: &EtatSalon) -> Option<i64> {
    temoin
        .content
        .get("left_ts")
        .and_then(Value::as_i64)
        .filter(|ts| *ts > 0)
}

/// True when the state read still carries EXACTLY the witness about to be
/// retracted (same key, same `left_ts`). Another client may have retracted it
/// in the meantime: there is then nothing left to write.
pub(crate) fn temoin_encore_actif(temoin: &EtatSalon, state_key: &str, left_ts: i64) -> bool {
    temoin.state_key == state_key
        && temoin
            .content
            .get("left_ts")
            .and_then(Value::as_i64)
            .is_some_and(|ts| ts == left_ts)
}


/// Identity that publishes at once: the smallest Matrix user id among the
/// identities still connected and oneself, then the smallest device to decide
/// between two devices of the same user. Returns `None` only when the list and
/// `moi` are empty.
pub(crate) fn elu(identites: &[String], moi: &str) -> Option<String> {
    let mut cles: Vec<((String, String), &str)> = identites
        .iter()
        .map(String::as_str)
        .chain(std::iter::once(moi))
        .filter(|identite| !identite.is_empty())
        .map(|identite| {
            let cle = identite_decomposee(identite)
                .unwrap_or_else(|| (identite.to_owned(), String::new()));
            (cle, identite)
        })
        .collect();
    cles.sort();
    cles.first().map(|(_, identite)| (*identite).to_owned())
}

/// After the 10 s wait: publish when no witness exists for this key, or when
/// the existing one is older.
pub(crate) fn doit_publier(existant: Option<&Value>, left_ts: i64) -> bool {
    match existant
        .and_then(|contenu| contenu.get("left_ts"))
        .and_then(Value::as_i64)
    {
        Some(ts) => left_ts > ts,
        None => true,
    }
}

/// Should a witness (`com.sion.call.left`) be published against this
/// declaration?
///
/// Not when it carries `com.sion.delayed_leave`: its client left an MSC4140
/// delayed departure, the server will write `{}` itself, 30 s later but without
/// any other participant having to hide the declaration (and without a
/// malicious client being able to do it in the name of the server). The local
/// cache keeps its immediate effect on the display.
pub(crate) fn doit_temoigner(depart_differe: bool) -> bool {
    !depart_differe
}

/// Single log line of the differences between the Matrix list and LiveKit:
/// `fantomes` = declared without a peer, `hors_matrix` = peers without a
/// declaration. `None` when both lists agree (local user aside).
pub(crate) fn ligne_ecart(salon: &str, matrix: &[String], livekit: &[String], moi: &str) -> Option<String> {
    let matrix: BTreeSet<&str> = matrix.iter().map(String::as_str).filter(|u| *u != moi).collect();
    let livekit: BTreeSet<String> = livekit
        .iter()
        .map(|identite| utilisateur_de_identite(identite))
        .filter(|u| u != moi)
        .collect();
    let fantomes: Vec<&str> = matrix
        .iter()
        .copied()
        .filter(|u| !livekit.contains(*u))
        .collect();
    let hors_matrix: Vec<&str> = livekit
        .iter()
        .map(String::as_str)
        .filter(|u| !matrix.contains(u))
        .collect();
    if fantomes.is_empty() && hors_matrix.is_empty() {
        return None;
    }
    Some(format!(
        "[Sion][vocal] écart Matrix/LiveKit fantomes=[{}] hors_matrix=[{}] salon={salon}",
        fantomes.join(", "),
        hors_matrix.join(", ")
    ))
}

/// Logs the difference without writing the same line at each render.
pub(crate) fn journaliser_ecart(salon: &str, matrix: &[String], livekit: &[String], moi: &str) {
    static DERNIERE: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    let ligne = ligne_ecart(salon, matrix, livekit, moi);
    let mut derniere = DERNIERE.get_or_init(Mutex::default).lock().unwrap();
    match ligne {
        Some(ligne) => {
            if derniere.as_deref() != Some(&ligne) {
                log::info!("{ligne}");
                *derniere = Some(ligne);
            }
        }
        None => *derniere = None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ajouter, coupure_locale_signature, doit_publier, doit_temoigner, elu, est_fantome,
        evenement_local_dans_fenetre, identite_decomposee, ligne_ecart, oublier, pour_salon,
        purger_disparus, reparation_necessaire, retractations_necessaires, suite_apres_grace,
        temoin_encore_actif, utilisateur_de_identite, AttentesTemoin, Retractation, SuiteTemoin,
        TemoinLocal, MAX_TEMOINS,
    };
    use serde_json::json;
    use sion_matrix::{AppareilVocal, DeclarationAppel, EtatSalon, Salon, UtilisateurVocal};
    use std::time::{Duration, Instant};

    fn temoin(salon: &str, cle: &str, user: &str, appareil: &str, left_ts: i64) -> TemoinLocal {
        TemoinLocal {
            salon: salon.into(),
            state_key: cle.into(),
            user_id: user.into(),
            device_id: appareil.into(),
            membership_ts: left_ts,
            left_ts,
        }
    }

    fn salon(id: &str, personnes: &[(&str, i64)]) -> Salon {
        Salon {
            id: id.into(),
            name: id.into(),
            has_voice: true,
            voice_users: personnes
                .iter()
                .map(|(id, membership_ts)| UtilisateurVocal {
                    id: (*id).into(),
                    name: (*id).into(),
                    role: "user",
                    avatar_url: None,
                    speaking: false,
                    muted: false,
                    deafened: false,
                    devices: vec![AppareilVocal {
                        id: "DEV".into(),
                        muted: false,
                        deafened: false,
                        mobile: false,
                        membership_ts: *membership_ts,
                        origin_server_ts: *membership_ts,
                    }],
                    mobile_only: false,
                })
                .collect(),
            membership: "join".into(),
            ..Salon::default()
        }
    }

    #[test]
    fn identite_livekit_se_decompose_en_utilisateur_et_appareil() {
        assert_eq!(
            identite_decomposee("@a:b.fr:DEVICE"),
            Some(("@a:b.fr".into(), "DEVICE".into()))
        );
        assert_eq!(
            identite_decomposee("@a:b.fr:8448:DEVICE"),
            Some(("@a:b.fr:8448".into(), "DEVICE".into())),
            "un serveur avec port reste entier"
        );
        assert_eq!(identite_decomposee("@a:b.fr"), None);
        assert_eq!(identite_decomposee("DEVICE"), None);
        assert_eq!(utilisateur_de_identite("DEVICE"), "DEVICE");
    }

    #[test]
    fn election_du_publieur_plus_petit_user_puis_appareil() {
        let identites = vec![
            "@b:hs:TEL".to_owned(),
            "@a:hs:TEL".to_owned(),
            "@a:hs:PC".to_owned(),
        ];
        assert_eq!(elu(&identites, "@z:hs:MOI").as_deref(), Some("@a:hs:PC"));
        assert_eq!(elu(&[], "@z:hs:MOI").as_deref(), Some("@z:hs:MOI"));
        assert_eq!(elu(&["@z:hs:MOI".to_owned()], "@z:hs:MOI").as_deref(), Some("@z:hs:MOI"));
    }

    #[test]
    fn republication_seulement_si_absent_ou_plus_ancien() {
        assert!(doit_publier(None, 100));
        assert!(doit_publier(Some(&json!({ "left_ts": 50 })), 100));
        assert!(!doit_publier(Some(&json!({ "left_ts": 100 })), 100));
        assert!(!doit_publier(Some(&json!({ "left_ts": 150 })), 100));
        assert!(doit_publier(Some(&json!({})), 100), "témoin illisible : on republie");
    }

    #[test]
    fn temoin_seulement_pour_une_declaration_sans_depart_differe() {
        // Without a marker: witness published.
        assert!(doit_temoigner(false));
        // `com.sion.delayed_leave: true`: the server will write the departure.
        assert!(!doit_temoigner(true));
        // And the second reading that avoids overwriting a more recent witness
        // stays.
        assert!(!doit_publier(Some(&json!({ "left_ts": 500 })), 500));
    }

    #[test]
    fn grace_ecoulee_publie_le_temoin() {
        let mut attentes = AttentesTemoin::default();
        let jeton = attentes.ouvrir("@b:hs:PC");
        assert!(attentes.en_attente("@b:hs:PC", jeton));
        assert_eq!(suite_apres_grace(false, true, false), SuiteTemoin::Publier);
        attentes.clore("@b:hs:PC", jeton);
        assert!(!attentes.en_attente("@b:hs:PC", jeton));
    }

    #[test]
    fn reconnexion_pendant_la_grace_annule_la_publication() {
        let mut attentes = AttentesTemoin::default();
        let jeton = attentes.ouvrir("@b:hs:PC");
        assert!(attentes.annuler("@b:hs:PC"), "LiveKit revoit la même identité");
        assert!(!attentes.en_attente("@b:hs:PC", jeton));
        assert_eq!(suite_apres_grace(true, true, false), SuiteTemoin::AnnulerReconnexion);
    }

    #[test]
    fn sortie_de_l_appel_pendant_la_grace_annule_la_publication() {
        let mut attentes = AttentesTemoin::default();
        let jeton = attentes.ouvrir("@b:hs:PC");
        assert!(attentes.en_attente("@b:hs:PC", jeton), "aucune reconnexion");
        // The voice generation has changed: the session that observed the cut
        // is over, nothing left to publish.
        assert_eq!(suite_apres_grace(false, false, false), SuiteTemoin::AnnulerSession);
    }

    #[test]
    fn un_autre_appareil_du_meme_utilisateur_n_annule_pas_la_grace() {
        let mut attentes = AttentesTemoin::default();
        let jeton = attentes.ouvrir("@b:hs:PC");
        assert!(!attentes.annuler("@b:hs:TEL"), "autre appareil, autre identité");
        assert!(attentes.en_attente("@b:hs:PC", jeton));
        assert_eq!(suite_apres_grace(false, true, false), SuiteTemoin::Publier);
    }

    #[test]
    fn une_coupure_plus_recente_remplace_le_jeton_precedent() {
        let mut attentes = AttentesTemoin::default();
        let premier = attentes.ouvrir("@b:hs:PC");
        let second = attentes.ouvrir("@b:hs:PC");
        assert_ne!(premier, second);
        assert!(!attentes.en_attente("@b:hs:PC", premier), "l'ancienne attente est close");
        assert!(attentes.en_attente("@b:hs:PC", second));
        attentes.clore("@b:hs:PC", premier);
        assert!(attentes.en_attente("@b:hs:PC", second), "clore n'efface pas un jeton plus récent");
    }

    #[test]
    fn cache_ajout_rafraichissement_et_borne() {
        let mut cache = Vec::new();
        ajouter(&mut cache, temoin("!s", "_@a_d_m.call", "@a", "d", 100));
        ajouter(&mut cache, temoin("!s", "_@a_d_m.call", "@a", "d", 200));
        assert_eq!(cache.len(), 1, "même clé, une seule entrée");
        assert_eq!(cache[0].left_ts, 200);
        ajouter(&mut cache, temoin("!s", "_@a_d_m.call", "@a", "d", 150));
        assert_eq!(cache[0].left_ts, 200, "un ancien n'écrase pas un récent");
        for i in 0..(MAX_TEMOINS + 10) {
            ajouter(
                &mut cache,
                temoin("!s", &format!("_@u{i}_d_m.call"), "@u", "d", 1000 + i as i64),
            );
        }
        assert_eq!(cache.len(), MAX_TEMOINS);
        assert!(
            cache.iter().all(|t| t.left_ts >= 1000),
            "les plus anciens sont partis"
        );
    }

    #[test]
    fn cache_efface_a_la_reconnexion_et_par_appareil() {
        let mut cache = vec![
            temoin("!s", "_@a_pc_m.call", "@a", "PC", 100),
            temoin("!s", "_@a_tel_m.call", "@a", "TEL", 100),
        ];
        assert!(oublier(&mut cache, "!s", "@a", "PC"));
        assert_eq!(cache.len(), 1, "l'autre appareil reste caché");
        assert!(oublier(&mut cache, "!s", "@a", ""));
        assert!(cache.is_empty());
        assert!(!oublier(&mut cache, "!s", "@a", ""));
    }

    #[test]
    fn cache_ne_masque_pas_un_autre_appareil_actif() {
        let cache = vec![temoin("!s", "_@a_pc_m.call", "@a", "PC", 100)];
        let pour = pour_salon(&cache, "!s", "@moi");
        assert!(est_fantome("@a", &[("PC".to_owned(), 100)], &pour));
        assert!(!est_fantome(
            "@a",
            &[("PC".to_owned(), 100), ("TEL".to_owned(), 100)],
            &pour
        ));
        assert!(!est_fantome("@b", &[("PC".to_owned(), 100)], &pour));
    }

    #[test]
    fn cache_purge_quand_la_declaration_disparait_ou_change() {
        let cache = vec![
            temoin("!s", "_@a_DEV_m.call", "@a", "DEV", 100),
            temoin("!g", "_@b_DEV_m.call", "@b", "DEV", 100),
        ];
        let salons = vec![salon("!s", &[("@a", 100)])];
        assert!(purger_disparus(
            &mut vec![temoin("!g", "_@b_DEV_m.call", "@b", "DEV", 100)],
            &salons,
            "@moi"
        ));
        let mut restant = cache;
        assert!(purger_disparus(&mut restant, &salons, "@moi"));
        assert_eq!(restant.len(), 1, "le salon absent et l'utilisateur parti sont purgés");
        assert_eq!(restant[0].salon, "!s");
        // A declaration rewritten after the witness lifts the eviction.
        let mut remplace = vec![temoin("!s", "_@a_DEV_m.call", "@a", "DEV", 100)];
        assert!(purger_disparus(
            &mut remplace,
            &[salon("!s", &[("@a", 250)])],
            "@moi"
        ));
        assert!(remplace.is_empty(), "la déclaration a changé : cache périmé");
    }

    #[test]
    fn cache_purge_sur_reecriture_a_jonction_inchangee() {
        // B reconnects in the same process: `created_ts` (membership)
        // unchanged, but the `origin_server_ts` of the declaration is later
        // than the witness. The decision must not look at the joining time.
        let mut apres = salon("!s", &[("@a", 100)]);
        apres.voice_users[0].devices[0].origin_server_ts = 250;
        let mut cache = vec![temoin("!s", "_@a_DEV_m.call", "@a", "DEV", 100)];
        assert!(!est_fantome("@a", &[("DEV".into(), 250)], &pour_salon(&cache, "!s", "@moi")));
        assert!(purger_disparus(&mut cache, &[apres], "@moi"));
        assert!(cache.is_empty(), "déclaration réécrite après le témoin : cache périmé");
    }

    #[test]
    fn reparation_une_seule_fois_et_seulement_pour_sa_cle() {
        fn etat(cle: &str, left_ts: Option<i64>) -> EtatSalon {
            let mut contenu = json!({ "user_id": "@a", "device_id": "DEV", "membership_ts": 50, "reason": "timeout" });
            if let Some(ts) = left_ts {
                contenu["left_ts"] = json!(ts);
            }
            EtatSalon { state_key: cle.into(), content: contenu, sender: Some("@b".into()) }
        }
        let mienne = "_@a:hs:DEV";
        let temoins = vec![etat("_@autre:hs:DEV", Some(200)), etat(mienne, Some(150))];
        assert_eq!(reparation_necessaire(mienne, 100, &temoins, None), Some(150));
        assert_eq!(
            reparation_necessaire(mienne, 100, &temoins, Some(150)),
            None,
            "une seule réécriture par témoin"
        );
        // Witness older than the last write: the declaration has already taken
        // over.
        assert_eq!(reparation_necessaire(mienne, 200, &temoins, None), None);
        // Witness without a `left_ts`: ignored.
        assert_eq!(reparation_necessaire(mienne, 100, &[etat(mienne, None)], None), None);
        // A new, more recent witness triggers once again.
        assert_eq!(
            reparation_necessaire(mienne, 100, &[etat(mienne, Some(160))], Some(150)),
            Some(160)
        );
    }

    #[test]
    fn ligne_d_ecart_seulement_quand_les_listes_divergent() {
        let matrix = vec!["@a:hs".to_owned(), "@b:hs".to_owned()];
        let livekit = vec!["@b:hs:PC".to_owned(), "@c:hs:TEL".to_owned()];
        let ligne = ligne_ecart("!s", &matrix, &livekit, "@moi:hs").unwrap();
        assert!(ligne.contains("fantomes=[@a:hs]"), "{ligne}");
        assert!(ligne.contains("hors_matrix=[@c:hs]"), "{ligne}");
        assert!(ligne_ecart("!s", &matrix[1..], &livekit[..1], "@moi:hs").is_none());
        // Oneself is never a difference.
        assert!(ligne_ecart("!s", &["@moi:hs".into()], &[], "@moi:hs").is_none());
    }

    #[test]
    fn deux_pairs_partis_ensemble_signent_une_coupure_locale() {
        let debut = Instant::now();
        // Both peers "drop" 60 ms apart: the local link to the SFU.
        assert!(coupure_locale_signature(&[
            ("@narkow:sionchat.fr:oWMq6gu0cm".into(), debut),
            (
                "@picsou:sionchat.fr:1imSpFDuBW".into(),
                debut + Duration::from_millis(60)
            ),
        ]));
        // A single peer: a real departure is possible, the witness stays
        // allowed.
        assert!(!coupure_locale_signature(&[(
            "@picsou:sionchat.fr:1imSpFDuBW".into(),
            debut
        )]));
        // Two peers but 4 s apart: independent departures.
        assert!(!coupure_locale_signature(&[
            ("@a:hs:PC".into(), debut),
            ("@b:hs:PC".into(), debut + Duration::from_secs(4)),
        ]));
        // The same peer dropping twice is not two peers.
        assert!(!coupure_locale_signature(&[
            ("@a:hs:PC".into(), debut),
            ("@a:hs:PC".into(), debut + Duration::from_secs(1)),
        ]));
    }

    #[test]
    fn un_evenement_de_connexion_local_bloque_le_temoin() {
        let debut = Instant::now();
        // Reconnecting/Reconnected during the grace: never a witness.
        assert!(evenement_local_dans_fenetre(
            Some(debut + Duration::from_secs(20)),
            debut
        ));
        // Up to 10 s BEFORE the cut: the local reconnection still explains why
        // the peers disappeared.
        assert!(evenement_local_dans_fenetre(
            Some(debut - Duration::from_secs(5)),
            debut
        ));
        // Older: a real departure can be witnessed.
        assert!(!evenement_local_dans_fenetre(
            Some(debut - Duration::from_secs(11)),
            debut
        ));
        assert!(!evenement_local_dans_fenetre(None, debut));
        // The pure decision prefers the reconnection, then the local cut, then
        // the end of the session.
        assert_eq!(
            suite_apres_grace(false, true, true),
            SuiteTemoin::AnnulerCoupureLocale
        );
        assert_eq!(
            suite_apres_grace(true, true, true),
            SuiteTemoin::AnnulerReconnexion
        );
        assert_eq!(
            suite_apres_grace(false, false, true),
            SuiteTemoin::AnnulerCoupureLocale
        );
    }

    #[test]
    fn scenario_du_15_novembre_ne_publie_aucun_temoin() {
        // Reproduces a sequence taken from a real log, with its timestamps:
        // local cut, peers "gone" together, resumption without
        // `ParticipantConnected`, then a false witness to retract.
        let t0 = Instant::now();
        // Two peers gone 60 ms apart.
        assert!(
            coupure_locale_signature(&[
                ("@narkow:sionchat.fr:oWMq6gu0cm".into(), t0),
                (
                    "@picsou:sionchat.fr:1imSpFDuBW".into(),
                    t0 + Duration::from_millis(60)
                ),
            ]),
            "la première vague est notre coupure locale"
        );
        // One of them "leaves" again alone, but the local reconnection happened
        // 6 s earlier: the window [cut - 10 s, end of the grace] covers it.
        let coupure = t0 + Duration::from_secs(31);
        let reconnexion = t0 + Duration::from_secs(25);
        assert!(evenement_local_dans_fenetre(Some(reconnexion), coupure));
        assert_eq!(
            suite_apres_grace(false, true, true),
            SuiteTemoin::AnnulerCoupureLocale
        );
        // The published witness targets the current declaration of a peer who
        // is in LiveKit: retraction, not a second witness.
        let picsou = declaration("@picsou:sionchat.fr", "1imSpFDuBW", 1794695696673);
        let faux = etat_temoin(
            &picsou.state_key,
            "@flamme:sionchat.fr",
            json!({ "left_ts": 1794697486164i64, "reason": "timeout" }),
        );
        assert_eq!(
            retractations_necessaires(
                std::slice::from_ref(&picsou),
                std::slice::from_ref(&faux),
                &["@picsou:sionchat.fr:1imSpFDuBW".to_owned()],
                "@flamme:sionchat.fr",
            )
            .len(),
            1
        );
    }

    #[test]
    fn vidage_des_attentes_sur_coupure_locale() {
        let mut attentes = AttentesTemoin::default();
        attentes.ouvrir("@a:hs:PC");
        attentes.ouvrir("@b:hs:PC");
        assert_eq!(attentes.vider(), 2);
        assert_eq!(attentes.vider(), 0);
    }

    fn declaration(user: &str, appareil: &str, origin_server_ts: i64) -> DeclarationAppel {
        DeclarationAppel {
            state_key: format!("_{user}_{appareil}_m.call"),
            user_id: user.into(),
            device_id: appareil.into(),
            membership_ts: 1,
            origin_server_ts,
            depart_differe: false,
        }
    }

    fn etat_temoin(cle: &str, expediteur: &str, contenu: serde_json::Value) -> EtatSalon {
        EtatSalon {
            state_key: cle.into(),
            content: contenu,
            sender: Some(expediteur.into()),
        }
    }

    #[test]
    fn retractation_seulement_si_present_et_temoin_encore_actif() {
        let picsou = declaration("@picsou:sionchat.fr", "1imSpFDuBW", 1000);
        let cle = picsou.state_key.clone();
        let temoin_actif = etat_temoin(
            &cle,
            "@flamme:sionchat.fr",
            json!({ "user_id": "@picsou:sionchat.fr", "device_id": "1imSpFDuBW", "left_ts": 1500 }),
        );
        let present = vec!["@picsou:sionchat.fr:1imSpFDuBW".to_owned()];

        // In LiveKit and active witness: retract.
        assert_eq!(
            retractations_necessaires(
                std::slice::from_ref(&picsou),
                std::slice::from_ref(&temoin_actif),
                &present,
                "@flamme:sionchat.fr",
            ),
            vec![Retractation {
                state_key: cle.clone(),
                user_id: "@picsou:sionchat.fr".into(),
                device_id: "1imSpFDuBW".into(),
                left_ts: 1500,
            }]
        );
        // Missing from LiveKit: nothing to do (they may really be gone).
        assert!(retractations_necessaires(
            std::slice::from_ref(&picsou),
            std::slice::from_ref(&temoin_actif),
            &["@picsou:sionchat.fr:TEL".to_owned()],
            "@flamme:sionchat.fr",
        )
        .is_empty());
        // Another device present: does not make the target one visible.
        assert!(retractations_necessaires(
            std::slice::from_ref(&picsou),
            std::slice::from_ref(&temoin_actif),
            &[],
            "@flamme:sionchat.fr",
        )
        .is_empty());
        // Witness older than the declaration: it has already taken over.
        let ancien = etat_temoin(
            &cle,
            "@flamme:sionchat.fr",
            json!({ "user_id": "@picsou:sionchat.fr", "device_id": "1imSpFDuBW", "left_ts": 999 }),
        );
        assert!(retractations_necessaires(
            std::slice::from_ref(&picsou),
            std::slice::from_ref(&ancien),
            &present,
            "@flamme:sionchat.fr",
        )
        .is_empty());
        // Already retracted (empty content or marker, without left_ts):
        // nothing.
        for contenu in [json!({}), json!({ "retracted": true })] {
            assert!(retractations_necessaires(
                std::slice::from_ref(&picsou),
                &[etat_temoin(&cle, "@flamme:sionchat.fr", contenu)],
                &present,
                "@flamme:sionchat.fr",
            )
            .is_empty());
        }
        // The user's own declaration is repaired, never retracted.
        assert!(retractations_necessaires(
            &[declaration("@flamme:sionchat.fr", "PC", 1000)],
            &[etat_temoin(
                &format!("_@flamme:sionchat.fr_PC_m.call"),
                "@picsou:sionchat.fr",
                json!({ "left_ts": 1500 }),
            )],
            &["@flamme:sionchat.fr:PC".to_owned()],
            "@flamme:sionchat.fr",
        )
        .is_empty());
        // And the second reading that avoids overwriting a retraction already
        // done.
        assert!(temoin_encore_actif(&temoin_actif, &cle, 1500));
        assert!(!temoin_encore_actif(&etat_temoin(&cle, "@flamme:sionchat.fr", json!({ "retracted": true })), &cle, 1500));
    }
}
