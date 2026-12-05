//! Témoin de départ d'un appel (`com.sion.call.left`) et cache local de
//! secours : un participant coupé par LiveKit laisse sa déclaration
//! `call.member` valable jusqu'à son expiration (~1 h). Quand l'événement
//! témoin n'a pas pu être publié (droits, réseau), l'affichage garde la même
//! règle localement jusqu'à la prochaine connexion LiveKit ou la disparition
//! de la déclaration.
//!
//! Module pur : aucun accès GPUI, réseau ni horloge propre.
use std::collections::BTreeSet;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use sion_matrix::{DeclarationAppel, EtatSalon, Salon};

/// Au-delà, les témoins les plus anciens sont oubliés : le cache ne doit pas
/// grandir avec les années d'utilisation.
pub(crate) const MAX_TEMOINS: usize = 200;

/// Délai de grâce avant TOUTE publication de témoin. Un client coupé
/// brièvement (réseau, veille) doit pouvoir revenir dans LiveKit sans laisser
/// un témoin qui le masquerait — les clients sans auto-réparation (Tauri
/// installé) ignorent le témoin et ne réécrivent pas leur déclaration avant
/// leur prochain renouvellement périodique (~50 min).
pub(crate) const GRACE_TEMOIN: std::time::Duration = std::time::Duration::from_secs(45);

/// Attente supplémentaire des publieurs non élus : le temps que l'élu publie,
/// avant de relire l'état.
pub(crate) const ATTENTE_AUTRE_PUBLIEUR: std::time::Duration = std::time::Duration::from_secs(10);

/// Fenêtre de signature d'une coupure locale : deux pairs distincts qui
/// « partent » à moins de 3 s d'intervalle ne sont pas deux départs réels,
/// c'est notre propre lien au SFU qui vient de tomber.
pub(crate) const FENETRE_COUPURE_LOCALE: Duration = Duration::from_secs(3);

/// Marge avant la coupure : un événement de connexion de NOTRE session
/// LiveKit survenu jusqu'à 10 s avant elle explique la disparition des pairs.
pub(crate) const MARGE_AVANT_COUPURE: Duration = Duration::from_secs(10);

/// Issue de l'attente de grâce avant publication d'un témoin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SuiteTemoin {
    /// Rien n'est revenu : publier `com.sion.call.left`.
    Publier,
    /// La même identité (utilisateur + appareil) est réapparue dans LiveKit :
    /// sa déclaration est valide, ne pas la masquer.
    AnnulerReconnexion,
    /// La session vocale locale a été quittée ou remplacée : plus rien à
    /// observer, ne pas publier.
    AnnulerSession,
    /// NOTRE session a connu une coupure (Reconnecting, Reconnected, reprise,
    /// état de connexion, qualité perdue) ou plusieurs pairs ont disparu
    /// ensemble : les « départs » observés sont ceux de notre lien, aucun
    /// témoin ne doit être publié.
    AnnulerCoupureLocale,
}

/// Décide, à l'issue du délai de grâce, s'il faut publier le témoin ou
/// l'annuler. `reconnecte` : la même identité (utilisateur + appareil) a été
/// revue dans LiveKit pendant la grâce. `session_active` : la génération de la
/// session vocale locale n'a pas changé depuis la coupure. `coupure_locale` :
/// notre session a connu un événement de connexion dans la fenêtre, ou
/// plusieurs pairs sont partis ensemble.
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

/// Vrai si un événement de connexion de NOTRE session LiveKit est tombé dans
/// la fenêtre `[début de coupure - 10 s, maintenant]`. `dernier` : instant du
/// dernier événement local (Reconnecting, Reconnected, changement d'état,
/// qualité perdue), horloge monotone.
pub(crate) fn evenement_local_dans_fenetre(dernier: Option<Instant>, debut_coupure: Instant) -> bool {
    dernier.is_some_and(|instant| instant + MARGE_AVANT_COUPURE >= debut_coupure)
}

/// Vrai si au moins deux pairs DISTINCTS ont « disparu » à moins de 3 s
/// d'intervalle : signature d'une coupure locale, pas de deux départs réels.
/// `deconnexions` : identité LiveKit et instant local de chaque
/// `ParticipantDisconnected` récent.
pub(crate) fn coupure_locale_signature(deconnexions: &[(String, Instant)]) -> bool {
    for (index, (identite, instant)) in deconnexions.iter().enumerate() {
        for (autre, autre_instant) in &deconnexions[index + 1..] {
            if identite == autre {
                // Le même pair qui retombe n'est pas une coupure locale.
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

/// Coupures en attente du délai de grâce : identité LiveKit -> jeton.
///
/// La clé est l'identité LiveKit COMPLÈTE (`@utilisateur:serveur:APPAREIL`) :
/// un autre appareil du même utilisateur ne touche pas l'attente. Une nouvelle
/// coupure de la même identité remplace le jeton, ce qui annule la publication
/// de la précédente.
#[derive(Debug, Default)]
pub(crate) struct AttentesTemoin {
    jetons: std::collections::HashMap<String, u64>,
    prochain: u64,
}

impl AttentesTemoin {
    /// Enregistre une coupure et rend le jeton de cette attente.
    pub(crate) fn ouvrir(&mut self, identite: &str) -> u64 {
        self.prochain += 1;
        let jeton = self.prochain;
        self.jetons.insert(identite.to_owned(), jeton);
        jeton
    }

    /// Annule l'attente de cette identité EXACTE (même utilisateur ET même
    /// appareil). Rend `true` si une attente a bien été annulée.
    pub(crate) fn annuler(&mut self, identite: &str) -> bool {
        self.jetons.remove(identite).is_some()
    }

    /// Vrai si cette coupure attend encore (jeton ni annulé ni remplacé).
    pub(crate) fn en_attente(&self, identite: &str, jeton: u64) -> bool {
        self.jetons.get(identite) == Some(&jeton)
    }

    /// Retire l'attente si c'est encore celle de ce jeton.
    pub(crate) fn clore(&mut self, identite: &str, jeton: u64) {
        if self.en_attente(identite, jeton) {
            self.jetons.remove(identite);
        }
    }

    /// Efface toutes les attentes (coupure locale probable : les « départs »
    /// observés ne sont pas réels) et rend le nombre annulé.
    pub(crate) fn vider(&mut self) -> usize {
        let n = self.jetons.len();
        self.jetons.clear();
        n
    }
}

/// Un témoin local, persisté dans les préférences.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TemoinLocal {
    pub salon: String,
    /// Clé d'état EXACTE de la déclaration visée.
    pub state_key: String,
    pub user_id: String,
    pub device_id: String,
    /// Jonction de la déclaration visée (`created_ts` ou date de l'événement) :
    /// INFORMATION seule depuis la correction du 14/11 — la décision se fait
    /// sur `left_ts` face à l'`origin_server_ts` de la dernière écriture.
    pub membership_ts: i64,
    /// Heure serveur estimée de la coupure : le témoin ne vaut que tant que
    /// la déclaration n'a pas été réécrite après cette date.
    pub left_ts: i64,
}

/// Inverse de l'identité LiveKit `@utilisateur:serveur:APPAREIL`, une seule
/// implémentation avec le cœur (`sion_matrix::identite_decomposee`) : le
/// témoin de départ et la lecture des participants doivent découper pareil.
pub(crate) use sion_matrix::identite_decomposee;

/// Utilisateur Matrix d'une identité LiveKit, avec repli sur l'identité brute.
pub(crate) fn utilisateur_de_identite(identite: &str) -> String {
    identite_decomposee(identite)
        .map(|(utilisateur, _)| utilisateur)
        .unwrap_or_else(|| identite.to_owned())
}

/// Ajoute (ou rafraîchit) un témoin, puis borne la taille du cache.
pub(crate) fn ajouter(entrees: &mut Vec<TemoinLocal>, temoin: TemoinLocal) {
    match entrees
        .iter()
        .position(|e| e.salon == temoin.salon && e.state_key == temoin.state_key)
    {
        Some(i) => {
            if temoin.left_ts < entrees[i].left_ts {
                return; // un témoin plus ancien n'écrase pas un plus récent
            }
            entrees[i] = temoin;
        }
        None => entrees.push(temoin),
    }
    entrees.sort_by_key(|e| std::cmp::Reverse(e.left_ts));
    entrees.truncate(MAX_TEMOINS);
}

/// Efface les témoins d'un utilisateur (tous ses appareils si `appareil` est
/// vide), par exemple quand LiveKit le revoit. Rend `true` si le cache a changé.
pub(crate) fn oublier(entrees: &mut Vec<TemoinLocal>, salon: &str, user_id: &str, appareil: &str) -> bool {
    let avant = entrees.len();
    entrees.retain(|e| {
        !(e.salon == salon
            && e.user_id == user_id
            && (appareil.is_empty() || e.device_id == appareil))
    });
    entrees.len() != avant
}

/// Témoins qui concernent ce salon, pour l'utilisateur local excepté.
pub(crate) fn pour_salon<'a>(entrees: &'a [TemoinLocal], salon: &str, moi: &str) -> Vec<&'a TemoinLocal> {
    entrees
        .iter()
        .filter(|e| e.salon == salon && e.user_id != moi)
        .collect()
}

/// Un utilisateur ne disparaît que si TOUS ses appareils présents dans la
/// déclaration sont couverts par un témoin encore applicable (`left_ts` au
/// moins aussi récent que l'`origin_server_ts` de leur dernière écriture). Un
/// autre appareil actif, ou une déclaration réécrite après le témoin, le garde
/// affiché. `appareils` : (device_id, origin_server_ts).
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

/// Purge les témoins dont le salon a disparu, dont l'appareil n'est plus
/// déclaré, ou dont la déclaration a été RÉÉCRITE après le témoin. Rend
/// `true` si le cache a changé.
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

/// Décide s'il faut réécrire notre propre déclaration : un témoin porte
/// EXACTEMENT notre clé d'état et son `left_ts` est au moins aussi récent que
/// l'`origin_server_ts` de notre dernière écriture. Rend ce `left_ts` à
/// réparer, ou `None`. `deja` : dernier témoin déjà traité — une seule
/// réécriture par témoin, même si l'état relu n'a pas encore rattrapé la
/// réécriture.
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

/// Rétractation d'un témoin : l'état à réécrire pour rendre une déclaration
/// visible alors que son porteur est bien dans LiveKit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Retractation {
    /// Clé d'état EXACTE visée par le témoin.
    pub state_key: String,
    pub user_id: String,
    pub device_id: String,
    /// `left_ts` du témoin rétracté : sert de version (une seule écriture par
    /// témoin, une nouvelle valeur redéclenche).
    pub left_ts: i64,
}

/// Témoins à rétracter : une déclaration NON périmée dont le porteur est
/// présent dans LiveKit, mais qu'un `com.sion.call.left` encore actif
/// (`left_ts` >= `origin_server_ts`) masque. N'importe quel client GPUI
/// connecté peut le faire ; la décision est pure et l'élection est celle de
/// la publication (`elu`). L'utilisateur local est exclu : sa déclaration est
/// réparée par `reparation_necessaire`, pas rétractée.
///
/// `presentes` : identités LiveKit complètes (`@utilisateur:serveur:APPAREIL`).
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
        // Un autre appareil du même utilisateur ne rend pas visible celui-ci.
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

/// `left_ts` d'un témoin — `None` pour un contenu vide ou déjà rétracté :
/// c'est ce qui rend la rétractation inoffensive pour le moteur.
fn left_ts(temoin: &EtatSalon) -> Option<i64> {
    temoin
        .content
        .get("left_ts")
        .and_then(Value::as_i64)
        .filter(|ts| *ts > 0)
}

/// Vrai si l'état relu porte encore EXACTEMENT le témoin qu'on s'apprêtait à
/// rétracter (même clé, même `left_ts`). Un autre client a pu le rétracter
/// entre-temps : dans ce cas il n'y a plus rien à écrire.
pub(crate) fn temoin_encore_actif(temoin: &EtatSalon, state_key: &str, left_ts: i64) -> bool {
    temoin.state_key == state_key
        && temoin
            .content
            .get("left_ts")
            .and_then(Value::as_i64)
            .is_some_and(|ts| ts == left_ts)
}


/// Identité qui publie immédiatement : le plus petit user id Matrix parmi les
/// identités encore connectées et soi-même, puis le plus petit appareil pour
/// départager deux appareils d'un même utilisateur. Rend `None` seulement si
/// la liste et `moi` sont vides.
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

/// Après les 10 s d'attente : publier si aucun témoin n'existe pour cette clé,
/// ou si celui qui existe est plus ancien que le nôtre.
pub(crate) fn doit_publier(existant: Option<&Value>, left_ts: i64) -> bool {
    match existant
        .and_then(|contenu| contenu.get("left_ts"))
        .and_then(Value::as_i64)
    {
        Some(ts) => left_ts > ts,
        None => true,
    }
}

/// Faut-il publier un témoin (`com.sion.call.left`) contre cette déclaration ?
///
/// Non quand elle porte `com.sion.delayed_leave` : son client a déposé un
/// départ différé MSC4140, le serveur écrira `{}` lui-même — avec un délai de
/// 30 s, mais sans qu'aucun autre participant ait à masquer la déclaration
/// (et sans qu'un client malveillant puisse le faire au nom du serveur). Le
/// cache local, lui, garde son effet immédiat pour l'affichage.
pub(crate) fn doit_temoigner(depart_differe: bool) -> bool {
    !depart_differe
}

/// Ligne unique de journal des écarts entre la liste Matrix et LiveKit :
/// `fantomes` = déclarés sans pair, `hors_matrix` = pairs sans déclaration.
/// `None` quand les deux listes concordent (hors utilisateur local).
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

/// Journalise l'écart sans réécrire la même ligne à chaque rendu.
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
            topic: None,
            icon: None,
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
            created_at: 0,
            last_activity: 0,
            is_dm: false,
            dm_user_id: None,
            dm_avatar_url: None,
            is_soundboard: false,
            is_space: false,
            space_children: vec![],
            common_room_ids: vec![],
            membership: "join".into(),
            board_room_id: None,
            is_transcript: false,
            transcript_parent: None,
            knock_requests: 0,
            invited_by: None,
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
        // Sans marqueur : témoin publié, comme avant.
        assert!(doit_temoigner(false));
        // `com.sion.delayed_leave: true` : le serveur écrira le départ.
        assert!(!doit_temoigner(true));
        // Et la relecture qui évite d'écraser un témoin plus récent reste.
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
        // La génération vocale a changé : la session qui a observé la coupure
        // est finie, plus rien à publier.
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
        // Une déclaration réécrite après le témoin lève l'éviction.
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
        // Reconnexion de B dans le même processus : `created_ts` (membership)
        // inchangé, mais l'`origin_server_ts` de la déclaration est postérieur
        // au témoin. La décision ne doit plus regarder la jonction.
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
        // Témoin antérieur à notre dernière écriture : notre déclaration a
        // déjà repris le dessus.
        assert_eq!(reparation_necessaire(mienne, 200, &temoins, None), None);
        // Témoin sans `left_ts` : ignoré.
        assert_eq!(reparation_necessaire(mienne, 100, &[etat(mienne, None)], None), None);
        // Un nouveau témoin, plus récent, redéclenche une fois.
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
        // Soi-même n'est jamais un écart.
        assert!(ligne_ecart("!s", &["@moi:hs".into()], &[], "@moi:hs").is_none());
    }

    #[test]
    fn deux_pairs_partis_ensemble_signent_une_coupure_locale() {
        let debut = Instant::now();
        // Les deux pairs « tombent » à 60 ms d'intervalle : notre lien au SFU.
        assert!(coupure_locale_signature(&[
            ("@narkow:sionchat.fr:oWMq6gu0cm".into(), debut),
            (
                "@picsou:sionchat.fr:1imSpFDuBW".into(),
                debut + Duration::from_millis(60)
            ),
        ]));
        // Un seul pair : départ réel possible, le témoin reste permis.
        assert!(!coupure_locale_signature(&[(
            "@picsou:sionchat.fr:1imSpFDuBW".into(),
            debut
        )]));
        // Deux pairs mais à 4 s d'intervalle : départs indépendants.
        assert!(!coupure_locale_signature(&[
            ("@a:hs:PC".into(), debut),
            ("@b:hs:PC".into(), debut + Duration::from_secs(4)),
        ]));
        // Le même pair qui retombe deux fois n'est pas deux pairs.
        assert!(!coupure_locale_signature(&[
            ("@a:hs:PC".into(), debut),
            ("@a:hs:PC".into(), debut + Duration::from_secs(1)),
        ]));
    }

    #[test]
    fn un_evenement_de_connexion_local_bloque_le_temoin() {
        let debut = Instant::now();
        // Reconnecting/Reconnected pendant la grâce : jamais de témoin.
        assert!(evenement_local_dans_fenetre(
            Some(debut + Duration::from_secs(20)),
            debut
        ));
        // Jusqu'à 10 s AVANT la coupure : c'est encore notre reconnexion qui
        // explique la disparition des pairs.
        assert!(evenement_local_dans_fenetre(
            Some(debut - Duration::from_secs(5)),
            debut
        ));
        // Plus ancien : un vrai départ peut être témoigné.
        assert!(!evenement_local_dans_fenetre(
            Some(debut - Duration::from_secs(11)),
            debut
        ));
        assert!(!evenement_local_dans_fenetre(None, debut));
        // La décision pure préfère la reconnexion, puis la coupure locale,
        // puis la fin de session.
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
        // Reproduit la séquence du journal (15/11 00:04–00:05) avec les
        // horodatages réels : coupure locale, pairs « partis » ensemble,
        // reprise sans `ParticipantConnected`, puis témoin faux à rétracter.
        let t0 = Instant::now();
        // 00:04:15.692 narkow, 00:04:15.751 picsou : 60 ms d'écart.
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
        // 00:04:46 picsou « repart » seul, mais notre reconnexion est tombée
        // à 00:04:40 : la fenêtre [coupure - 10 s, fin de grâce] la couvre.
        let coupure = t0 + Duration::from_secs(31);
        let reconnexion = t0 + Duration::from_secs(25);
        assert!(evenement_local_dans_fenetre(Some(reconnexion), coupure));
        assert_eq!(
            suite_apres_grace(false, true, true),
            SuiteTemoin::AnnulerCoupureLocale
        );
        // 00:05:31 le témoin publié (left_ts 1794697486164) vise la déclaration
        // courante de picsou (origin_ts 1794695696673) alors qu'il est dans
        // LiveKit : rétractation, pas un second témoin.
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

        // Présent dans LiveKit et témoin actif : rétracter.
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
        // Absent de LiveKit : rien à faire (il est peut-être vraiment parti).
        assert!(retractations_necessaires(
            std::slice::from_ref(&picsou),
            std::slice::from_ref(&temoin_actif),
            &["@picsou:sionchat.fr:TEL".to_owned()],
            "@flamme:sionchat.fr",
        )
        .is_empty());
        // Autre appareil présent : ne rend pas visible celui qui est visé.
        assert!(retractations_necessaires(
            std::slice::from_ref(&picsou),
            std::slice::from_ref(&temoin_actif),
            &[],
            "@flamme:sionchat.fr",
        )
        .is_empty());
        // Témoin plus ancien que la déclaration : elle a déjà repris le dessus.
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
        // Déjà rétracté (contenu vide ou marqueur, sans left_ts) : rien.
        for contenu in [json!({}), json!({ "retracted": true })] {
            assert!(retractations_necessaires(
                std::slice::from_ref(&picsou),
                &[etat_temoin(&cle, "@flamme:sionchat.fr", contenu)],
                &present,
                "@flamme:sionchat.fr",
            )
            .is_empty());
        }
        // Ma propre déclaration est réparée, jamais rétractée.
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
        // Et la relecture qui évite d'écraser une rétractation déjà faite.
        assert!(temoin_encore_actif(&temoin_actif, &cle, 1500));
        assert!(!temoin_encore_actif(&etat_temoin(&cle, "@flamme:sionchat.fr", json!({ "retracted": true })), &cle, 1500));
    }
}
