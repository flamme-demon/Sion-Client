//! MatrixRTC, the protocol of the voice: port of `matrix-js-sdk/src/matrixrtc`
//! (Apache-2.0), limited to what Sion uses.
//!
//! - **Membership**: state `org.matrix.msc3401.call.member` of the room, at the
//!   key `_@moi:serveur_APPAREIL_m.call` (old format of MSC4143: the server has
//!   neither sticky nor delayed events). Same content as
//!   `MembershipManager.makeMyMembership` plus the fields of Sion
//!   (`sion_muted`, `sion_deafened`).
//! - **LiveKit identity** of a participant: `@utilisateur:serveur:APPAREIL`.
//! - **Media keys**: encrypted to-device `io.element.call.encryption_keys`,
//!   managed like `RTCEncryptionManager`: key shared with newcomers, renewed
//!   when a participant leaves, used one second after it was handed out.
//!
//! Pure: neither network nor clock; `voix.rs` does the input and output.
use std::collections::{BTreeMap, HashMap};

use base64::Engine as _;
use serde_json::{json, Value};

use crate::appels::EvenementAppel;

pub(crate) const TYPE_CLES: &str = "io.element.call.encryption_keys";
/// Announced validity of a membership.
pub(crate) const EXPIRATION_MS: i64 = 3_600_000;
/// Validity assumed when `expires` is missing.
const EXPIRATION_PAR_DEFAUT_MS: i64 = 4 * 3_600_000;
/// Renewed when less than this validity remains.
pub(crate) const MARGE_RENOUVELLEMENT_MS: i64 = 10 * 60_000;
/// The validity is checked at least this often: a device back from sleep renews
/// within this delay.
pub(crate) const VERIFICATION_VALIDITE_MS: i64 = 5 * 60_000;

/// `expires` to announce: from the time of joining (`created_ts`) to one hour
/// from now, in REAL time (clock of the server).
///
/// A monotonic clock does not run during sleep: counted with it, a computer
/// asleep for a night announced a validity already over, and everyone dropped
/// it as expired.
pub(crate) fn expires_couvrant(cree: Option<i64>, maintenant: i64) -> i64 {
    match cree {
        Some(cree) => (maintenant - cree + EXPIRATION_MS).max(EXPIRATION_MS),
        // Before our event comes back, `created_ts` is its date.
        None => EXPIRATION_MS,
    }
}

/// Remaining validity of an announced membership (ms, negative when expired).
pub(crate) fn validite_restante(cree: Option<i64>, expires: i64, maintenant: i64) -> i64 {
    cree.map_or(expires, |cree| cree + expires - maintenant)
}
/// Delay before encrypting with a renewed key, so that it reaches the others.
pub(crate) const DELAI_CLE_MS: u64 = 1_000;
/// A younger key is simply shared with the newcomers, without rotation.
const GRACE_ROTATION_MS: i64 = 10_000;
/// Keys kept per participant: the sender may encrypt with a late index.
const TAILLE_ANNEAU: usize = 16;

/// State key of our membership.
pub(crate) fn cle_etat(utilisateur: &str, appareil: &str, version_salon: &str) -> String {
    let cle = format!("{utilisateur}_{appareil}_m.call");
    if version_salon.starts_with("org.matrix.msc3757") || version_salon.starts_with("org.matrix.msc3779") {
        cle
    } else {
        format!("_{cle}")
    }
}

/// Identity of a participant on the media server.
pub(crate) fn identite(utilisateur: &str, appareil: &str) -> String {
    format!("{utilisateur}:{appareil}")
}

/// Reverse of `identite`: `@utilisateur:serveur:APPAREIL` →
/// (`@utilisateur:serveur`, `APPAREIL`). The last `:` separates the device,
/// which lets a server name with a port through. An identifier without a server
/// part (`@a:APPAREIL`) is not a Matrix identifier: `None`. The GPUI client
/// re-exports it so that both clients share the same rule.
pub fn identite_decomposee(identite: &str) -> Option<(String, String)> {
    let (utilisateur, appareil) = identite.rsplit_once(':')?;
    if !utilisateur.starts_with('@') || !utilisateur[1..].contains(':') || appareil.is_empty() {
        return None;
    }
    Some((utilisateur.to_owned(), appareil.to_owned()))
}

/// The LiveKit service of a room and the name of the LiveKit room on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Foyer {
    pub service: String,
    pub alias: String,
}

/// Our membership, as written in the state of the room.
pub(crate) struct Annonce<'a> {
    pub moi: &'a str,
    pub appareil: &'a str,
    pub foyer: &'a Foyer,
    /// Deadline relative to `created_ts` (ms).
    pub expires: i64,
    /// Date of joining, for an update (absent when joining).
    pub cree: Option<i64>,
    pub muet: bool,
    pub sourd: bool,
    /// A delayed departure (MSC4140) is in place for this declaration: the
    /// server will write `{}` by itself, the other Sion clients need not
    /// publish a witness.
    pub depart_differe: bool,
}

/// System of this device (`sion_platform`): the list of participants tells a
/// phone from a computer, for instance when the same account is in the call
/// from both.
pub(crate) const PLATEFORME: &str = if cfg!(target_os = "android") {
    "android"
} else if cfg!(target_os = "ios") {
    "ios"
} else if cfg!(target_os = "windows") {
    "windows"
} else if cfg!(target_os = "macos") {
    "macos"
} else {
    "linux"
};

pub(crate) fn contenu_appartenance(a: &Annonce) -> Value {
    let mut contenu = json!({
        "application": "m.call",
        "call_id": "",
        "scope": "m.room",
        "device_id": a.appareil,
        "membershipID": identite(a.moi, a.appareil),
        "expires": a.expires,
        "m.call.intent": "audio",
        "focus_active": { "type": "livekit", "focus_selection": "oldest_membership" },
        "foci_preferred": [
            { "livekit_alias": a.foyer.alias, "livekit_service_url": a.foyer.service, "type": "livekit" }
        ],
        "sion_muted": a.muet,
        "sion_deafened": a.sourd,
        "sion_platform": PLATEFORME,
    });
    if let Some(ts) = a.cree {
        contenu["created_ts"] = json!(ts);
    }
    // Present ONLY when the delayed departure is really in place: the other
    // Sion clients read this field to avoid publishing a witness.
    if a.depart_differe {
        contenu[crate::differe::CHAMP_DEPART_DIFFERE] = json!(true);
    }
    contenu
}

/// A participant of the call, from their membership.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Appartenance {
    pub utilisateur: String,
    pub appareil: String,
    /// `created_ts`, else the date of the event.
    pub cree: i64,
    pub identite: String,
}

fn chaine(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str)
}

/// Membership content valid in the sense of `checkSessionsMembershipData`, for
/// the call of the room (`m.call`, empty `call_id`).
fn appartenance_valable(c: &serde_json::Map<String, Value>) -> bool {
    let cles = c.keys().filter(|k| *k != "msc4354_sticky_key").count();
    if cles <= 1 || !c.contains_key("application") {
        return false;
    }
    let foci_valables = match c.get("foci_preferred") {
        None => true,
        Some(Value::Array(foci)) => foci.iter().all(|f| f.get("type").is_some_and(Value::is_string)),
        Some(_) => false,
    };
    chaine(c.get("application")) == Some("m.call")
        && chaine(c.get("call_id")) == Some("")
        && c.get("device_id").is_some_and(Value::is_string)
        && c.get("focus_active").and_then(|f| f.get("type")).is_some_and(Value::is_string)
        && foci_valables
        && c.get("created_ts").is_none_or(Value::is_number)
}

/// Participants of the call of the room, oldest first: valid membership, not
/// expired, of a member present in the room.
pub(crate) fn appartenances(evenements: &[EvenementAppel], present: impl Fn(&str) -> bool, maintenant: i64) -> Vec<Appartenance> {
    let mut liste: Vec<Appartenance> = evenements
        .iter()
        .filter_map(|ev| {
            let c = ev.contenu.as_object()?;
            if ev.expediteur.is_empty() || !appartenance_valable(c) || !present(&ev.expediteur) {
                return None;
            }
            let cree = c.get("created_ts").and_then(Value::as_i64).unwrap_or(ev.ts);
            let duree = c.get("expires").and_then(Value::as_i64).unwrap_or(EXPIRATION_PAR_DEFAUT_MS);
            if cree + duree <= maintenant {
                return None;
            }
            let appareil = chaine(c.get("device_id"))?.to_owned();
            Some(Appartenance {
                identite: identite(&ev.expediteur, &appareil),
                utilisateur: ev.expediteur.clone(),
                appareil,
                cree,
            })
        })
        .collect();
    liste.sort_by_key(|a| a.cree);
    liste
}

/// LiveKit service announced in a membership content: `service`, `alias`.
pub(crate) fn foyer_annonce(contenu: &Value) -> Option<(String, Option<String>)> {
    let livekit = |f: &Value| {
        let service = chaine(f.get("livekit_service_url")).filter(|s| !s.is_empty())?;
        (chaine(f.get("type")) == Some("livekit"))
            .then(|| (service.to_owned(), chaine(f.get("livekit_alias")).map(str::to_owned)))
    };
    if let Some(Value::Array(adhesions)) = contenu.get("memberships") {
        for a in adhesions {
            if let Some(Value::Array(foci)) = a.get("foci_active") {
                if let Some(f) = foci.iter().find_map(livekit) {
                    return Some(f);
                }
            }
        }
    }
    match contenu.get("foci_preferred") {
        Some(Value::Array(foci)) => foci.iter().find_map(livekit),
        _ => None,
    }
}

/// `livekit:https://…` or `https://…` → `https://…`.
pub(crate) fn service_nu(service: &str) -> &str {
    service.strip_prefix("livekit:").unwrap_or(service)
}

/// Public WebSocket address of the media server, derived from the service (not
/// the `url` returned with the token, sometimes internal:
/// `ws://127.0.0.1:7880`).
pub(crate) fn adresse_media(service: &str) -> String {
    let s = service_nu(service);
    if let Some(reste) = s.strip_prefix("https://") {
        format!("wss://{reste}")
    } else if let Some(reste) = s.strip_prefix("http://") {
        format!("ws://{reste}")
    } else {
        s.to_owned()
    }
}

/// Respects the installations that separate JWT and SFU. Loopback addresses returned
/// by some deployments are still resolved through their public proxy.
pub(crate) fn adresse_media_reponse(service: &str, reponse: Option<&str>) -> String {
    if let Some(url) = reponse {
        if let Some(reste) = url.strip_prefix("wss://").or_else(|| url.strip_prefix("ws://")) {
            let autorite = reste.split(['/', '?', '#']).next().unwrap_or("");
            let hote = if autorite.starts_with('[') { autorite.split(']').next().unwrap_or("").trim_start_matches('[') }
                else { autorite.split(':').next().unwrap_or("") };
            if !hote.is_empty() && !autorite.contains('@') && hote != "localhost" && hote != "::1" && hote != "::" && hote != "0.0.0.0" && !hote.starts_with("127.") {
                return url.to_owned();
            }
        }
    }
    adresse_media(service)
}

/// Content of a key message.
pub(crate) fn contenu_cle(salon: &str, moi: &str, appareil: &str, index: u8, cle: &[u8], envoye: i64) -> Value {
    json!({
        "keys": { "index": index, "key": base64::engine::general_purpose::STANDARD.encode(cle) },
        "room_id": salon,
        "member": { "claimed_device_id": appareil, "id": identite(moi, appareil) },
        "session": { "call_id": "", "application": "m.call", "scope": "m.room" },
        "sent_ts": envoye,
    })
}

/// Key received from another device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CleRecue {
    pub utilisateur: String,
    pub appareil: String,
    pub index: u8,
    pub cle: Vec<u8>,
}

/// Reads a key message; `None` when malformed or from another room.
pub(crate) fn lire_cle(expediteur: &str, contenu: &Value, salon: &str) -> Option<CleRecue> {
    if expediteur.is_empty() || chaine(contenu.get("room_id")) != Some(salon) {
        return None;
    }
    let cles = contenu.get("keys")?;
    let texte = chaine(cles.get("key")).filter(|k| !k.is_empty())?;
    let index = cles.get("index").and_then(Value::as_u64)?;
    let appareil = chaine(contenu.pointer("/member/claimed_device_id")).filter(|d| !d.is_empty())?;
    let moteur = base64::engine::GeneralPurpose::new(
        &base64::alphabet::STANDARD,
        base64::engine::GeneralPurposeConfig::new().with_decode_padding_mode(base64::engine::DecodePaddingMode::Indifferent),
    );
    Some(CleRecue {
        utilisateur: expediteur.to_owned(),
        appareil: appareil.to_owned(),
        index: u8::try_from(index % 256).ok()?,
        cle: moteur.decode(texte).ok()?,
    })
}

/// A key for the media engine: `identite` encrypts (or decrypts) with `cle`
/// under `index`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleMedia {
    pub identite: String,
    pub index: u8,
    pub cle: Vec<u8>,
}

/// A device the current key was shared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Destinataire {
    pub utilisateur: String,
    pub appareil: String,
    pub cree: i64,
}

impl Destinataire {
    fn meme_appareil(&self, autre: &Destinataire) -> bool {
        self.utilisateur == autre.utilisateur && self.appareil == autre.appareil
    }
}

/// A sending of our key to be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Distribution {
    pub index: u8,
    pub cle: Vec<u8>,
    pub cibles: Vec<Destinataire>,
    /// New key: to be used only after `DELAI_CLE_MS`.
    pub nouvelle: bool,
}

struct Sortante {
    index: u8,
    cle: Vec<u8>,
    cree: i64,
    partagee: Vec<Destinataire>,
}

/// The keys of a call: ours, its rotation, and those of the others.
pub(crate) struct GestionCles {
    moi: String,
    appareil: String,
    sortante: Option<Sortante>,
    anneaux: BTreeMap<String, Vec<(u8, Vec<u8>)>>,
    /// Keys that arrived before the membership of their sender.
    en_attente: Vec<CleRecue>,
    /// Most recent reception per device and per index.
    receptions: HashMap<(String, String), HashMap<u8, i64>>,
}

impl GestionCles {
    pub fn nouveau(moi: &str, appareil: &str) -> Self {
        Self {
            moi: moi.to_owned(),
            appareil: appareil.to_owned(),
            sortante: None,
            anneaux: BTreeMap::new(),
            en_attente: Vec::new(),
            receptions: HashMap::new(),
        }
    }

    pub fn identite_propre(&self) -> String {
        identite(&self.moi, &self.appareil)
    }

    /// Ring of a participant, in order of arrival: the last key is the most
    /// recent, even when the index wrapped (255 → 0).
    fn noter(&mut self, m: &CleMedia) {
        let anneau = self.anneaux.entry(m.identite.clone()).or_default();
        anneau.retain(|(i, _)| *i != m.index);
        anneau.push((m.index, m.cle.clone()));
        if anneau.len() > TAILLE_ANNEAU {
            anneau.remove(0);
        }
    }

    /// Our key, for the media engine (at once for the first one, after
    /// `DELAI_CLE_MS` for a renewed one).
    pub fn utiliser(&mut self, index: u8, cle: &[u8]) -> CleMedia {
        let m = CleMedia { identite: self.identite_propre(), index, cle: cle.to_vec() };
        self.noter(&m);
        m
    }

    /// What the current participants require: the first key when there is none
    /// (to be used at once), then the sending to make: the current key to the
    /// newcomers only when it is recent, a new key to everyone when someone
    /// left or when it has aged.
    pub fn planifier(
        &mut self,
        membres: &[Appartenance],
        maintenant: i64,
        aleatoire: &mut dyn FnMut() -> [u8; 16],
    ) -> (Option<CleMedia>, Option<Distribution>) {
        let premiere = if self.sortante.is_none() {
            let cle = aleatoire().to_vec();
            self.sortante = Some(Sortante { index: 0, cle: cle.clone(), cree: maintenant, partagee: Vec::new() });
            Some(self.utiliser(0, &cle))
        } else {
            None
        };
        let a_partager: Vec<Destinataire> = membres
            .iter()
            .filter(|m| !(m.utilisateur == self.moi && m.appareil == self.appareil))
            .map(|m| Destinataire { utilisateur: m.utilisateur.clone(), appareil: m.appareil.clone(), cree: m.cree })
            .collect();
        let sortante = self.sortante.as_mut().expect("clé sortante créée ci-dessus");
        // A participant who came back (another joining date) has lost our key.
        sortante.partagee.retain(|x| !a_partager.iter().any(|o| x.meme_appareil(o) && x.cree != o.cree));
        let partis = sortante.partagee.iter().any(|x| !a_partager.contains(x));
        let arrivants: Vec<Destinataire> = a_partager.iter().filter(|x| !sortante.partagee.contains(x)).cloned().collect();
        let rotation = if partis {
            true
        } else if !arrivants.is_empty() {
            maintenant - sortante.cree >= GRACE_ROTATION_MS
        } else {
            return (premiere, None);
        };
        if rotation {
            let index = sortante.index.wrapping_add(1);
            *sortante = Sortante { index, cle: aleatoire().to_vec(), cree: maintenant, partagee: Vec::new() };
        }
        // Everyone left: `cibles` is empty, but the new key must still become
        // ours. It is shared as is with the next newcomer within the grace
        // period.
        let cibles = if rotation { a_partager } else { arrivants };
        let d = Distribution { index: sortante.index, cle: sortante.cle.clone(), cibles, nouvelle: rotation };
        (premiere, Some(d))
    }

    /// Sent: its recipients have the key.
    pub fn distribuee(&mut self, d: &Distribution) {
        if let Some(s) = self.sortante.as_mut().filter(|s| s.index == d.index && s.cle == d.cle) {
            s.partagee.extend(d.cibles.iter().cloned());
        }
    }

    /// Forgets whom the key was shared with: the next `planifier` renews it for
    /// everyone (manual republication, "nobody hears me").
    pub fn tout_repartager(&mut self) {
        if let Some(s) = self.sortante.as_mut() {
            s.partagee.clear();
            s.cree = i64::MIN / 2;
        }
    }

    fn attribuer(&mut self, cle: CleRecue, membres: &[Appartenance]) -> Option<CleMedia> {
        let Some(m) = membres.iter().find(|m| m.utilisateur == cle.utilisateur && m.appareil == cle.appareil) else {
            self.en_attente.push(cle);
            return None;
        };
        let media = CleMedia { identite: m.identite.clone(), index: cle.index, cle: cle.cle };
        self.noter(&media);
        Some(media)
    }

    /// Key received from a participant; `None` when it is outdated, or put
    /// aside until the membership of its sender arrives.
    pub fn recevoir(&mut self, cle: CleRecue, recue_a: i64, membres: &[Appartenance]) -> Option<CleMedia> {
        let par_index = self.receptions.entry((cle.utilisateur.clone(), cle.appareil.clone())).or_default();
        if par_index.get(&cle.index).is_some_and(|&ts| ts > recue_a) {
            return None;
        }
        par_index.insert(cle.index, recue_a);
        self.attribuer(cle, membres)
    }

    /// The participants changed: the waiting keys find their sender.
    pub fn liberer(&mut self, membres: &[Appartenance]) -> Vec<CleMedia> {
        std::mem::take(&mut self.en_attente).into_iter().filter_map(|c| self.attribuer(c, membres)).collect()
    }

    /// The keys for a media engine that (re)starts, or at each change of
    /// participants: those of the others in their order of arrival, and of ours
    /// ONLY the one in use. The engine encrypts with the last key it receives
    /// for us: replaying the old ones would make it encrypt for a moment with a
    /// key the newcomers never had, and the order of the indexes is wrong once
    /// they wrap.
    pub fn toutes(&self) -> Vec<CleMedia> {
        let propre = self.identite_propre();
        let mut liste = Vec::new();
        for (identite, anneau) in &self.anneaux {
            let cles = if *identite == propre { &anneau[anneau.len().saturating_sub(1)..] } else { &anneau[..] };
            liste.extend(cles.iter().map(|(index, cle)| CleMedia { identite: identite.clone(), index: *index, cle: cle.clone() }));
        }
        liste
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn adresse_sfu_distincte_et_proxy_local() {
        assert_eq!(adresse_media_reponse("https://jwt.team.example", Some("wss://sfu.team.example/rtc")), "wss://sfu.team.example/rtc");
        assert_eq!(adresse_media_reponse("https://livekit.sionchat.fr", Some("ws://127.0.0.1:7880")), "wss://livekit.sionchat.fr");
        assert_eq!(adresse_media_reponse("https://proxy.example", Some("ws://[::1]:7880")), "wss://proxy.example");
        assert_eq!(adresse_media_reponse("https://jwt.example", Some("wss://192.168.1.5:7880")), "wss://192.168.1.5:7880");
        assert_eq!(adresse_media_reponse("https://jwt.example", Some("https://invalid.example")), "wss://jwt.example");
    }

    #[test]
    fn la_validite_se_compte_en_temps_reel_meme_apres_une_veille() {
        use super::{expires_couvrant, validite_restante, EXPIRATION_MS};
        let h = 3_600_000;
        let cree = 1_000 * h;
        // Joining: one hour.
        assert_eq!(expires_couvrant(None, cree), EXPIRATION_MS);
        assert_eq!(expires_couvrant(Some(cree), cree), EXPIRATION_MS);
        // 24 h later, whatever the sleep in between: from joining to one hour
        // from now.
        let maintenant = cree + 24 * h;
        let expires = expires_couvrant(Some(cree), maintenant);
        assert_eq!(expires, 25 * h);
        assert_eq!(validite_restante(Some(cree), expires, maintenant), h);
        // 15 h after 24 h had been over for 9 h.
        assert_eq!(validite_restante(Some(cree), 15 * h, maintenant), -9 * h);
    }

    use super::*;

    const T: i64 = 1_790_000_000_000;

    fn ev(expediteur: &str, contenu: Value, ts: i64) -> EvenementAppel {
        EvenementAppel { expediteur: expediteur.into(), cle_etat: String::new(), contenu, ts }
    }

    fn foyer() -> Foyer {
        Foyer { service: "https://livekit.exemple".into(), alias: "!salon:hs".into() }
    }

    fn annonce(moi: &str, appareil: &str, cree: Option<i64>) -> Value {
        contenu_appartenance(&Annonce {
            moi,
            appareil,
            foyer: &foyer(),
            expires: EXPIRATION_MS,
            cree,
            muet: false,
            sourd: false,
            depart_differe: false,
        })
    }

    fn membre(u: &str, d: &str, cree: i64) -> Appartenance {
        Appartenance { utilisateur: u.into(), appareil: d.into(), cree, identite: identite(u, d) }
    }

    #[test]
    fn cle_d_etat_comme_le_sdk() {
        assert_eq!(cle_etat("@a:hs", "DEV", "11"), "_@a:hs_DEV_m.call");
        assert_eq!(cle_etat("@a:hs", "DEV", "org.matrix.msc3757.10"), "@a:hs_DEV_m.call");
    }

    #[test]
    fn identite_aller_retour_avec_appareil() {
        let i = identite("@a:hs", "DEV");
        assert_eq!(i, "@a:hs:DEV");
        assert_eq!(identite_decomposee(&i), Some(("@a:hs".into(), "DEV".into())));
        assert_eq!(identite_decomposee("@a:hs:8448:DEV"), Some(("@a:hs:8448".into(), "DEV".into())));
        assert_eq!(identite_decomposee("DEV"), None);
        assert_eq!(identite_decomposee("@a:hs:"), None);
    }

    #[test]
    fn contenu_comme_make_my_membership_plus_sion() {
        let c = contenu_appartenance(&Annonce {
            moi: "@a:hs",
            appareil: "DEV",
            foyer: &foyer(),
            expires: 2 * EXPIRATION_MS,
            cree: Some(T),
            muet: true,
            sourd: false,
            depart_differe: false,
        });
        assert_eq!(
            c,
            json!({
                "application": "m.call", "call_id": "", "scope": "m.room", "device_id": "DEV",
                "membershipID": "@a:hs:DEV", "expires": 7_200_000, "m.call.intent": "audio",
                "focus_active": { "type": "livekit", "focus_selection": "oldest_membership" },
                "foci_preferred": [{ "livekit_alias": "!salon:hs", "livekit_service_url": "https://livekit.exemple", "type": "livekit" }],
                "sion_muted": true, "sion_deafened": false, "sion_platform": PLATEFORME, "created_ts": T,
            })
        );
        // When joining there is no `created_ts`: the date of the event counts.
        assert!(annonce("@a:hs", "DEV", None).get("created_ts").is_none());
        // Without a delayed departure, the marker is ABSENT (not `false`).
        assert!(annonce("@a:hs", "DEV", None)
            .get(crate::differe::CHAMP_DEPART_DIFFERE)
            .is_none());
    }

    #[test]
    fn marqueur_de_depart_differe_seulement_si_depose() {
        let mut a = Annonce {
            moi: "@a:hs",
            appareil: "DEV",
            foyer: &foyer(),
            expires: EXPIRATION_MS,
            cree: None,
            muet: false,
            sourd: false,
            depart_differe: true,
        };
        let c = contenu_appartenance(&a);
        assert_eq!(c.get(crate::differe::CHAMP_DEPART_DIFFERE), Some(&json!(true)));
        // The declaration stays valid despite the extra field.
        let ev = ev("@a:hs", c.clone(), T);
        assert_eq!(appartenances(&[ev], |_| true, T).len(), 1);
        // And the marker follows the state machine: no delayed event, no field.
        a.depart_differe = false;
        assert!(contenu_appartenance(&a)
            .get(crate::differe::CHAMP_DEPART_DIFFERE)
            .is_none());
    }

    #[test]
    fn appartenances_valables_triees_par_anciennete() {
        let evs = vec![
            ev("@b:hs", annonce("@b:hs", "B", None), T - 1000),
            ev("@a:hs", annonce("@a:hs", "A", Some(T - 5000)), T - 100),
            // Departure: empty content.
            ev("@c:hs", json!({}), T),
            // Old format (`memberships`): ignored, as in the SDK.
            ev("@d:hs", json!({ "memberships": [{ "application": "m.call" }] }), T),
            // Expired: 1 h after joining.
            ev("@e:hs", annonce("@e:hs", "E", None), T - EXPIRATION_MS - 1),
            // Another call than that of the room.
            ev("@f:hs", { let mut c = annonce("@f:hs", "F", None); c["call_id"] = json!("autre"); c }, T),
            // No longer a member of the room.
            ev("@g:hs", annonce("@g:hs", "G", None), T),
        ];
        let liste = appartenances(&evs, |u| u != "@g:hs", T);
        assert_eq!(liste, vec![membre("@a:hs", "A", T - 5000), membre("@b:hs", "B", T - 1000)]);
        assert_eq!(liste[0].identite, "@a:hs:A");
    }

    #[test]
    fn expiration_par_defaut_de_quatre_heures() {
        let mut c = annonce("@a:hs", "A", None);
        c.as_object_mut().unwrap().remove("expires");
        assert_eq!(appartenances(&[ev("@a:hs", c.clone(), T - 3 * EXPIRATION_MS)], |_| true, T).len(), 1);
        assert!(appartenances(&[ev("@a:hs", c, T - 4 * EXPIRATION_MS)], |_| true, T).is_empty());
    }

    #[test]
    fn foyer_lu_dans_les_deux_formats() {
        assert_eq!(
            foyer_annonce(&annonce("@a:hs", "A", None)),
            Some(("https://livekit.exemple".into(), Some("!salon:hs".into())))
        );
        let ancien = json!({ "memberships": [{ "foci_active": [{ "type": "livekit", "livekit_service_url": "livekit:https://lk" }] }] });
        assert_eq!(foyer_annonce(&ancien), Some(("livekit:https://lk".into(), None)));
        assert_eq!(foyer_annonce(&json!({})), None);
        assert_eq!(service_nu("livekit:https://lk"), "https://lk");
        assert_eq!(adresse_media("https://livekit.sionchat.fr"), "wss://livekit.sionchat.fr");
    }

    #[test]
    fn cle_aller_retour() {
        let c = contenu_cle("!s:hs", "@a:hs", "A", 3, &[7; 16], T);
        assert_eq!(c["member"], json!({ "claimed_device_id": "A", "id": "@a:hs:A" }));
        assert_eq!(c["session"], json!({ "call_id": "", "application": "m.call", "scope": "m.room" }));
        assert_eq!(
            lire_cle("@a:hs", &c, "!s:hs"),
            Some(CleRecue { utilisateur: "@a:hs".into(), appareil: "A".into(), index: 3, cle: vec![7; 16] })
        );
        assert_eq!(lire_cle("@a:hs", &c, "!autre:hs"), None);
        let mut sans_appareil = c.clone();
        sans_appareil["member"] = json!({});
        assert_eq!(lire_cle("@a:hs", &sans_appareil, "!s:hs"), None);
        // Base64 without padding (other clients) accepted.
        let mut nu = c;
        nu["keys"]["key"] = json!(base64::engine::general_purpose::STANDARD_NO_PAD.encode([7u8; 16]));
        assert_eq!(lire_cle("@a:hs", &nu, "!s:hs").unwrap().cle, vec![7; 16]);
    }

    fn generateur() -> impl FnMut() -> [u8; 16] {
        let mut n = 0u8;
        move || {
            n += 1;
            [n; 16]
        }
    }

    #[test]
    fn premiere_cle_puis_partage_aux_arrivants_puis_rotation_au_depart() {
        let mut g = GestionCles::nouveau("@moi:hs", "M");
        let mut alea = generateur();
        let moi = membre("@moi:hs", "M", T);
        let b = membre("@b:hs", "B", T + 1);

        // Alone: the first key, used at once, nobody to send it to.
        let (premiere, envoi) = g.planifier(std::slice::from_ref(&moi), T, &mut alea);
        assert_eq!(premiere, Some(CleMedia { identite: "@moi:hs:M".into(), index: 0, cle: vec![1; 16] }));
        assert_eq!(envoi, None);

        // A newcomer, recent key: the same key, for them only, without
        // rotation.
        let (premiere, envoi) = g.planifier(&[moi.clone(), b.clone()], T + 2000, &mut alea);
        assert_eq!(premiere, None);
        let envoi = envoi.unwrap();
        assert_eq!((envoi.index, envoi.cle.clone(), envoi.nouvelle), (0, vec![1; 16], false));
        assert_eq!(envoi.cibles, vec![Destinataire { utilisateur: "@b:hs".into(), appareil: "B".into(), cree: T + 1 }]);
        g.distribuee(&envoi);
        assert_eq!(g.planifier(&[moi.clone(), b.clone()], T + 3000, &mut alea).1, None);

        // A second newcomer after the grace period: new key for everyone.
        let c = membre("@c:hs", "C", T + 20_000);
        let envoi = g.planifier(&[moi.clone(), b.clone(), c.clone()], T + 20_000, &mut alea).1.unwrap();
        assert_eq!((envoi.index, envoi.cle.clone(), envoi.nouvelle, envoi.cibles.len()), (1, vec![2; 16], true, 2));
        g.distribuee(&envoi);

        // B leaves: rotation, sent only to those who remain.
        let envoi = g.planifier(&[moi.clone(), c.clone()], T + 21_000, &mut alea).1.unwrap();
        assert_eq!((envoi.index, envoi.nouvelle), (2, true));
        assert_eq!(envoi.cibles.iter().map(|d| d.utilisateur.as_str()).collect::<Vec<_>>(), vec!["@c:hs"]);
        // Used after the delay: recorded like the others.
        assert_eq!(g.utiliser(envoi.index, &envoi.cle).identite, "@moi:hs:M");
    }

    #[test]
    fn tous_partis_la_cle_neuve_devient_la_notre() {
        let mut g = GestionCles::nouveau("@moi:hs", "M");
        let mut alea = generateur();
        let b = membre("@b:hs", "B", T);
        let d = g.planifier(std::slice::from_ref(&b), T, &mut alea).1.unwrap();
        g.distribuee(&d);
        let d = g.planifier(&[], T + 1000, &mut alea).1.unwrap();
        assert!(d.cibles.is_empty() && d.nouvelle && d.index == 1);
        // A newcomer right after receives THIS key, the one in use.
        let c = membre("@c:hs", "C", T + 2000);
        let d2 = g.planifier(std::slice::from_ref(&c), T + 2000, &mut alea).1.unwrap();
        assert_eq!((d2.index, d2.cle, d2.nouvelle), (1, d.cle, false));
    }

    #[test]
    fn un_participant_revenu_recoit_une_cle_neuve() {
        let mut g = GestionCles::nouveau("@moi:hs", "M");
        let mut alea = generateur();
        let b = membre("@b:hs", "B", T);
        let d = g.planifier(std::slice::from_ref(&b), T, &mut alea).1.unwrap();
        g.distribuee(&d);
        // Same device, other joining date (left and came back): treated as a
        // newcomer, recent key therefore sent again as is.
        let d = g.planifier(&[membre("@b:hs", "B", T + 500)], T + 600, &mut alea).1.unwrap();
        assert_eq!((d.index, d.nouvelle, d.cibles[0].cree), (0, false, T + 500));
    }

    #[test]
    fn index_de_cle_boucle_a_256() {
        let mut g = GestionCles::nouveau("@moi:hs", "M");
        let mut alea = || [0u8; 16];
        g.planifier(&[], T, &mut alea);
        g.sortante.as_mut().unwrap().index = 255;
        g.tout_repartager();
        let d = g.planifier(&[membre("@b:hs", "B", T)], T, &mut alea).1.unwrap();
        assert_eq!((d.index, d.nouvelle), (0, true));
    }

    #[test]
    fn cles_recues_attribuees_a_l_identite_du_participant() {
        let mut g = GestionCles::nouveau("@moi:hs", "M");
        let recue = CleRecue { utilisateur: "@b:hs".into(), appareil: "B".into(), index: 4, cle: vec![9; 16] };
        // Before its membership: put aside.
        assert_eq!(g.recevoir(recue.clone(), T, &[]), None);
        let membres = [membre("@b:hs", "B", T)];
        assert_eq!(g.liberer(&membres), vec![CleMedia { identite: "@b:hs:B".into(), index: 4, cle: vec![9; 16] }]);
        assert!(g.liberer(&membres).is_empty());
        // Older reception than the last one for this index: ignored.
        assert_eq!(g.recevoir(recue.clone(), T - 1, &membres), None);
        assert!(g.recevoir(recue, T + 1, &membres).is_some());
    }

    #[test]
    fn anneau_borne_et_rejoue_dans_l_ordre_d_arrivee() {
        let mut g = GestionCles::nouveau("@moi:hs", "M");
        let membres = [membre("@b:hs", "B", T)];
        for i in (0..20u8).rev() {
            let c = CleRecue { utilisateur: "@b:hs".into(), appareil: "B".into(), index: i, cle: vec![i; 16] };
            g.recevoir(c, T + i64::from(20 - i), &membres);
        }
        let toutes = g.toutes();
        assert_eq!(toutes.len(), TAILLE_ANNEAU);
        // The oldest received (high indexes) were evicted; the others in the
        // order they arrived.
        assert_eq!(toutes.iter().map(|c| c.index).collect::<Vec<_>>(), (0..16).rev().collect::<Vec<_>>());
        // A key sent again unchanged goes last.
        let c = CleRecue { utilisateur: "@b:hs".into(), appareil: "B".into(), index: 9, cle: vec![9; 16] };
        g.recevoir(c, T + 100, &membres);
        assert_eq!(g.toutes().last().map(|c| c.index), Some(9));
    }

    #[test]
    fn de_la_notre_seule_la_cle_en_usage_est_rejouee() {
        let mut g = GestionCles::nouveau("@moi:hs", "M");
        g.utiliser(0, &[1; 16]);
        g.utiliser(1, &[2; 16]);
        assert_eq!(g.toutes(), vec![CleMedia { identite: "@moi:hs:M".into(), index: 1, cle: vec![2; 16] }]);
        // The index wraps: 0 comes AFTER 255 and is the one in use.
        g.utiliser(255, &[3; 16]);
        g.utiliser(0, &[4; 16]);
        assert_eq!(g.toutes(), vec![CleMedia { identite: "@moi:hs:M".into(), index: 0, cle: vec![4; 16] }]);
    }
}
