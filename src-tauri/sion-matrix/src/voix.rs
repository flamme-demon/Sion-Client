//! La voix côté Matrix (étape 3) : ce que `MatrixRTCSession` faisait pour le
//! moteur JS. Rejoindre l'appel d'un salon — jeton du serveur média,
//! appartenance —, la tenir à jour (renouvellement, mute et sourdine), et
//! échanger les clés des médias (`rtc.rs`).
//!
//! Le média reste au moteur LiveKit natif de l'appli : il reçoit d'ici
//! l'adresse et le jeton, puis les clés directement, sans passer par
//! l'interface.
use std::sync::{Arc, Mutex as MutexSync};
use std::time::Duration;

use matrix_sdk_crypto::CollectStrategy;
use matrix_sdk::ruma::events::AnyToDeviceEventContent;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{OwnedDeviceId, OwnedUserId};
use matrix_sdk::{Client, Room, RoomMemberships};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc, oneshot, Mutex};

use crate::coeur::CoeurMatrix;
use crate::differe::{self, Depot, Issue};
use crate::gestion::{http, ReponseServeur};
use crate::horloge::{maintenant_local, Horloge};
use crate::rtc::{self, Annonce, Appartenance, CleMedia, Distribution, Foyer, GestionCles};
use crate::synchro::evenements_appel;
use crate::{Erreur, Resultat};

/// Ce que la synchro transmet à la session vocale.
#[derive(Clone, Debug)]
pub(crate) enum EvenementRtc {
    /// Une réponse de synchro est arrivée : l'état des salons a pu changer.
    Synchro,
    /// Envoi de clé déchiffré (`io.element.call.encryption_keys`) ;
    /// l'expéditeur est celui que garantit le chiffrement.
    Cle { expediteur: String, appareil: Option<String>, contenu: Value },
}

/// Pour rejoindre le média : où, avec quel jeton, et sous quelle identité.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnexionVoix {
    pub salon: String,
    /// `wss://…` du serveur média.
    pub url: String,
    pub jeton: String,
    /// Salon chiffré : les médias le sont aussi, avec les clés d'ici.
    pub chiffre: bool,
    /// Notre identité sur le serveur média (`@moi:serveur:APPAREIL`).
    pub identite: String,
}

enum Commande {
    Etat { muet: bool, sourd: bool },
    /// Réécrit notre appartenance sans toucher aux clés (auto-réparation
    /// quand un témoin de départ a été publié contre nous).
    Annoncer,
    Republier,
    Quitter(oneshot::Sender<()>),
}

struct Session {
    salon: String,
    commandes: mpsc::UnboundedSender<Commande>,
    gestion: Arc<MutexSync<GestionCles>>,
    tache: tokio::task::JoinHandle<()>,
}

pub(crate) struct Voix {
    evenements: broadcast::Sender<EvenementRtc>,
    cles: broadcast::Sender<CleMedia>,
    /// Une réponse de synchro est arrivée : de quoi relire l'état du salon
    /// (témoin de départ visant notre déclaration) sans attendre la
    /// prochaine écriture.
    synchronisations: broadcast::Sender<()>,
    /// MSC4140 annoncé par le serveur, relu à l'ouverture de session.
    /// `None` tant que `/versions` n'a pas répondu.
    differe: tokio::sync::RwLock<Option<bool>>,
    session: Mutex<Option<Session>>,
}

impl Voix {
    pub fn nouvelle() -> Arc<Self> {
        Arc::new(Self {
            evenements: broadcast::Sender::new(256),
            cles: broadcast::Sender::new(256),
            synchronisations: broadcast::Sender::new(64),
            differe: tokio::sync::RwLock::new(None),
            session: Mutex::new(None),
        })
    }

    /// Relit `/versions` : le serveur annonce-t-il MSC4140 (départ différé) ?
    /// Le résultat est journalisé et mémorisé jusqu'à la session suivante.
    pub(crate) async fn detecter_differe(&self, client: &Client) {
        let disponible = sonder_versions(client).await;
        log::info!("[Sion][vocal] MSC4140 disponible={disponible}");
        *self.differe.write().await = Some(disponible);
    }

    /// Oublie la détection : nouvelle session, peut-être un autre serveur.
    pub(crate) async fn oublier_differe(&self) {
        *self.differe.write().await = None;
    }

    /// MSC4140 pour cette session : détecté à l'ouverture, ou maintenant si
    /// la sonde n'a pas encore répondu.
    async fn differe_disponible(&self, client: &Client) -> bool {
        if let Some(disponible) = *self.differe.read().await {
            return disponible;
        }
        self.detecter_differe(client).await;
        self.differe.read().await.unwrap_or(false)
    }

    /// Canal que la synchro alimente.
    pub fn evenements(&self) -> broadcast::Sender<EvenementRtc> {
        self.evenements.clone()
    }

    /// Signal « la synchro a répondu », pour l'auto-réparation côté appli.
    pub fn synchronisations(&self) -> broadcast::Sender<()> {
        self.synchronisations.clone()
    }

    /// Termine la session en cours : départ publié, tâche arrêtée.
    async fn terminer(&self) {
        let Some(session) = self.session.lock().await.take() else { return };
        let (fait, attente) = oneshot::channel();
        if session.commandes.send(Commande::Quitter(fait)).is_ok() {
            // Le départ ne doit pas bloquer une fermeture : 3 s au plus.
            let _ = tokio::time::timeout(Duration::from_secs(3), attente).await;
        }
        session.tache.abort();
    }
}

/// Le service LiveKit du salon (`getMatrixRTCToken`) : celui qu'annoncent
/// les participants du salon, sinon celui du
/// serveur (`.well-known`, `org.matrix.msc4143.rtc_foci`). La salle porte
/// le nom annoncé dans le salon, sinon l'identifiant du salon.
async fn trouver_foyer(client: &Client, salon: &Room) -> Resultat<Foyer> {
    let id = salon.room_id().to_string();
    for ev in evenements_appel(salon).await? {
        if let Some((service, alias)) = rtc::foyer_annonce(&ev.contenu) {
            return Ok(Foyer { service: rtc::service_nu(&service).to_owned(), alias: alias.unwrap_or(id) });
        }
    }
    let serveur = client.homeserver().to_string();
    let connu = http("GET", &format!("{}/.well-known/matrix/client", serveur.trim_end_matches('/')), None, None).await?;
    let service = connu.corps["org.matrix.msc4143.rtc_foci"]
        .as_array()
        .and_then(|foci| {
            foci.iter().find_map(|f| {
                (f["type"] == "livekit").then(|| f["livekit_service_url"].as_str()).flatten().filter(|s| !s.is_empty())
            })
        })
        .ok_or_else(|| Erreur::Autre("aucun service LiveKit connu pour ce salon".into()))?;
    Ok(Foyer { service: rtc::service_nu(service).to_owned(), alias: id })
}

/// Jeton du serveur média, contre un jeton OpenID du compte (`/sfu/get`,
/// sinon `/get_token`, comme le moteur JS).
async fn jeton_media(client: &Client, foyer: &Foyer) -> Resultat<(String, String)> {
    let openid = client.account().request_openid_token().await?;
    let jeton_openid = json!({
        "access_token": openid.access_token,
        "token_type": serde_json::to_value(&openid.token_type)?,
        "matrix_server_name": openid.matrix_server_name.to_string(),
        "expires_in": openid.expires_in.as_secs(),
    });
    let appareil = client.device_id().map(|d| d.to_string()).unwrap_or_default();
    let service = foyer.service.trim_end_matches('/');
    let corps = json!({ "room": foyer.alias, "openid_token": jeton_openid, "device_id": appareil });
    for chemin in ["/sfu/get", "/get_token"] {
        // Un raté réseau passager (constaté le 27/09 : « error sending
        // request ») privait de voix : trois essais, espacés, avant de passer
        // à la route suivante. Une réponse du service, même en erreur, est
        // définitive.
        for essai in 1..=3u64 {
            match http("POST", &format!("{service}{chemin}"), None, Some(&corps)).await {
                Ok(r) if (200..300).contains(&r.status) => {
                    if let Some(jwt) = r.corps.get("jwt").and_then(Value::as_str) {
                        return Ok((rtc::adresse_media_reponse(service, r.corps["url"].as_str()), jwt.to_owned()));
                    }
                    log::warn!("[Sion][voix] {service}{chemin} : réponse sans jeton");
                    break;
                }
                Ok(r) if r.status >= 500 && essai < 3 => {
                    log::warn!("[Sion][voix] {service}{chemin} : HTTP {} (essai {essai}/3)", r.status);
                }
                Ok(r) => {
                    log::warn!("[Sion][voix] {service}{chemin} : HTTP {}", r.status);
                    break;
                }
                Err(e) => log::warn!("[Sion][voix] {service}{chemin} : {e} (essai {essai}/3)"),
            }
            if essai < 3 {
                tokio::time::sleep(Duration::from_millis(700 * essai)).await;
            }
        }
    }
    Err(Erreur::Autre("le service LiveKit n'a délivré aucun jeton".into()))
}

/// Au démarrage de la synchro : retire les appartenances que CET appareil a
/// laissées en partant sans le dire (plantage, processus tué). Le serveur n'a
/// pas les événements différés qui s'en chargent d'habitude : sans cela, on
/// reste affiché dans l'appel jusqu'à l'expiration (1 h).
///
/// Seules celles publiées AVANT `avant` (heure du serveur, démarrage de ce
/// processus) sont orphelines. La liste des salons est publiée dès le
/// démarrage et ce ménage ne passe qu'après les invitations (jusqu'à 90 s) :
/// il effaçait l'appartenance d'un appel rejoint entre-temps — entendu, mais
/// absent de la liste pendant une heure (picsou, 30/09).
pub(crate) async fn liberer_appartenances_orphelines(client: &Client, salons: &[Room], avant: i64) {
    let (Some(moi), Some(appareil)) = (client.user_id(), client.device_id()) else { return };
    let (moi, appareil) = (moi.as_str(), appareil.as_str());
    for salon in salons {
        let Ok(evenements) = evenements_appel(salon).await else { continue };
        for ev in evenements {
            let a_nous = ev.expediteur == moi && ev.contenu.get("device_id").and_then(Value::as_str) == Some(appareil);
            if !a_nous || !crate::appels::a_contenu_appel(&ev) || ev.ts >= avant {
                continue;
            }
            match salon.send_state_event_raw("org.matrix.msc3401.call.member", &ev.cle_etat, json!({})).await {
                Ok(_) => log::info!("[Sion][voix] appartenance orpheline retirée de {}", salon.room_id()),
                Err(e) => log::warn!("[Sion][voix] appartenance orpheline dans {} : {e}", salon.room_id()),
            }
        }
    }
}

fn aleatoire() -> [u8; 16] {
    let mut cle = [0u8; 16];
    getrandom::fill(&mut cle).expect("générateur aléatoire du système");
    cle
}

/// `GET /_matrix/client/versions` : le serveur annonce-t-il MSC4140 ? Une
/// erreur (réseau, serveur ancien) vaut « non » : on garde le modèle actuel.
async fn sonder_versions(client: &Client) -> bool {
    let url = format!("{}/_matrix/client/versions", client.homeserver().as_str().trim_end_matches('/'));
    match http("GET", &url, None, None).await {
        Ok(r) if (200..300).contains(&r.status) => differe::disponible(&r.corps),
        Ok(r) => {
            log::warn!("[Sion][vocal] MSC4140 : /versions a répondu HTTP {}", r.status);
            false
        }
        Err(e) => {
            log::warn!("[Sion][vocal] MSC4140 : /versions injoignable ({e})");
            false
        }
    }
}

/// Ce que la session sait d'elle-même.
struct Etat {
    client: Client,
    salon: Room,
    moi: String,
    appareil: String,
    cle_etat: String,
    foyer: Foyer,
    chiffre: bool,
    muet: bool,
    sourd: bool,
    /// `expires` de notre dernière annonce (ms depuis `cree`).
    expires: i64,
    /// Date de notre jonction, lue dans l'état une fois l'événement revenu.
    cree: Option<i64>,
    membres: Vec<Appartenance>,
    gestion: Arc<MutexSync<GestionCles>>,
    cles: broadcast::Sender<CleMedia>,
    horloge: Arc<Horloge>,
    /// Dernière publication de notre appartenance.
    annonce_a: tokio::time::Instant,
    /// MSC4140 annoncé par le serveur (relu à l'ouverture de session).
    msc4140: bool,
    /// Départ différé : dépôt, relance toutes les 10 s, annulation au départ.
    differe: Depot,
}

/// Notre appartenance absente de l'état du salon plus longtemps que cela
/// après l'avoir publiée : elle a été effacée (ou jamais reçue) — republiée,
/// comme le fait MatrixRTC. En deçà, elle peut simplement ne pas être encore
/// revenue par la synchro.
const REPUBLIER_APRES: Duration = Duration::from_secs(20);

/// Au-delà, une requête MSC4140 est abandonnée (nouvel essai plus tard) : elle
/// ne doit ni geler la boucle de session ni retarder l'appartenance.
const DELAI_REQUETE_DIFFEREE: Duration = Duration::from_secs(4);

impl Etat {
    async fn annoncer(&mut self) {
        self.annonce_a = tokio::time::Instant::now();
        // Recalculée à chaque annonce, republication comprise : c'est elle
        // qui remet d'aplomb une appartenance périmée par une veille.
        self.expires = rtc::expires_couvrant(self.cree, self.horloge.maintenant_serveur());
        // Comme Element Call : le départ différé est déposé AVANT l'écriture
        // de la déclaration, qui porte alors le marqueur.
        if self.msc4140 {
            self.assurer_differe().await;
        }
        let contenu = rtc::contenu_appartenance(&Annonce {
            moi: &self.moi,
            appareil: &self.appareil,
            foyer: &self.foyer,
            expires: self.expires,
            cree: self.cree,
            muet: self.muet,
            sourd: self.sourd,
            depart_differe: self.differe.marqueur(),
        });
        if let Err(e) = self.salon.send_state_event_raw("org.matrix.msc3401.call.member", &self.cle_etat, contenu).await {
            log::warn!("[Sion][voix] appartenance non publiée : {e}");
        }
    }

    /// Envoie une requête MSC4140 au serveur (chemin relatif à l'homeserver).
    /// Bornée : une requête qui traîne ne doit pas geler la boucle de session
    /// (ni retarder la publication de l'appartenance).
    async fn envoyer_differe(&self, requete: &differe::Requete) -> Resultat<ReponseServeur> {
        let url = format!(
            "{}{}",
            self.client.homeserver().as_str().trim_end_matches('/'),
            requete.chemin
        );
        match tokio::time::timeout(
            DELAI_REQUETE_DIFFEREE,
            http(requete.methode, &url, self.client.access_token().as_deref(), requete.corps.as_ref()),
        )
        .await
        {
            Ok(reponse) => reponse,
            Err(_) => Err(Erreur::Autre("délai MSC4140 dépassé".into())),
        }
    }

    /// Dépose le départ différé s'il n'y en a pas (ou plus) : état de contenu
    /// vide, même type et même clé que notre déclaration, 30 s de délai.
    /// Toute erreur est journalisée et laisse le modèle actuel intact.
    async fn assurer_differe(&mut self) {
        let maintenant = maintenant_local();
        if self.differe.besoin(maintenant) != differe::Besoin::Deposer {
            return;
        }
        let txn = self.differe.txn_suivante(maintenant);
        let requete = differe::requete_depot(
            self.differe.format(),
            self.salon.room_id().as_str(),
            "org.matrix.msc3401.call.member",
            &self.cle_etat,
            &txn,
            differe::DELAI_MS,
        );
        match self.envoyer_differe(&requete).await {
            Ok(reponse) => {
                let issue = differe::classer(reponse.status, &reponse.corps);
                if issue == Issue::Reussi {
                    match reponse.corps.get("delay_id").and_then(Value::as_str) {
                        Some(delay_id) => {
                            self.differe.depot_reussi(maintenant, delay_id.to_owned());
                            log::info!(
                                "[Sion][vocal] départ différé déposé ({} s, relance {} s) dans {}",
                                differe::DELAI_MS / 1000,
                                differe::RELANCE_MS / 1000,
                                self.salon.room_id()
                            );
                        }
                        None => {
                            self.differe.depot_rate(maintenant, Issue::Temporaire);
                            log::warn!("[Sion][vocal] MSC4140 : dépôt sans delay_id — nouvel essai plus tard");
                        }
                    }
                } else {
                    self.differe.depot_rate(maintenant, issue);
                    if issue == Issue::Temporaire {
                        log::warn!(
                            "[Sion][vocal] MSC4140 : dépôt refusé (HTTP {}), nouvel essai plus tard",
                            reponse.status
                        );
                    } else {
                        log::warn!(
                            "[Sion][vocal] MSC4140 : dépôt refusé (HTTP {}) — repli sur le modèle actuel",
                            reponse.status
                        );
                    }
                }
            }
            Err(e) => {
                self.differe.depot_rate(maintenant, Issue::Temporaire);
                log::warn!("[Sion][vocal] MSC4140 : dépôt impossible ({e}), nouvel essai plus tard");
            }
        }
    }

    /// Repousse l'échéance du départ différé. `false` quand il n'existe plus
    /// (404/409) : l'appelant réécrit alors sa déclaration et en redépose un.
    async fn relancer_differe(&mut self) -> bool {
        let Some(delay_id) = self.differe.delay_id().map(str::to_owned) else { return false };
        let maintenant = maintenant_local();
        let requete = differe::requete_gestion(self.differe.format(), &delay_id, differe::ACTION_RELANCE);
        let issue = match self.envoyer_differe(&requete).await {
            Ok(reponse) => differe::classer(reponse.status, &reponse.corps),
            Err(e) => {
                log::warn!("[Sion][vocal] MSC4140 : relance impossible ({e})");
                Issue::Temporaire
            }
        };
        match issue {
            Issue::Reussi => {
                self.differe.relance_reussie(maintenant);
                true
            }
            Issue::Perdu | Issue::FormatInconnu => {
                // Le serveur l'a envoyé (nous étions coupés), l'a perdu, ou ne
                // connaît pas cette forme : redéposer.
                log::info!("[Sion][vocal] MSC4140 : différé perdu ou inconnu — redéposé");
                self.differe.perdu(maintenant);
                false
            }
            Issue::Definitif => {
                log::warn!("[Sion][vocal] MSC4140 : relance refusée — repli sur le modèle actuel");
                self.differe.perdu(maintenant);
                self.differe.depot_rate(maintenant, Issue::Definitif);
                false
            }
            Issue::Temporaire => {
                self.differe.relance_rate(maintenant);
                // Le différé court toujours (30 s) : rien à réécrire, on
                // réessaiera dans 10 s.
                true
            }
        }
    }

    /// Départ propre : annule le différé (le serveur n'écrira pas `{}` tout
    /// seul) avant que nous écrivions nous-mêmes le contenu vide.
    async fn annuler_differe(&mut self) {
        let Some(delay_id) = self.differe.annuler() else { return };
        let mut format = self.differe.format();
        for essai in 0..2 {
            let requete = differe::requete_gestion(format, &delay_id, differe::ACTION_ANNULATION);
            let issue = match self.envoyer_differe(&requete).await {
                Ok(reponse) => differe::classer(reponse.status, &reponse.corps),
                Err(e) => {
                    log::warn!("[Sion][vocal] MSC4140 : annulation impossible ({e})");
                    return;
                }
            };
            match issue {
                Issue::Reussi | Issue::Perdu => {
                    if issue == Issue::Reussi {
                        log::info!("[Sion][vocal] départ différé annulé");
                    }
                    return;
                }
                // Forme de requêtes inconnue : une seule tentative avec l'autre.
                Issue::FormatInconnu if essai == 0 => format = format.autre(),
                _ => {
                    log::warn!("[Sion][vocal] MSC4140 : annulation refusée — le serveur enverra le départ");
                    return;
                }
            }
        }
    }

    /// Relance le départ différé ; s'il a disparu (le serveur l'a envoyé
    /// pendant une coupure), réécrit la déclaration et en dépose un neuf.
    async fn entretenir_differe(&mut self) {
        if !self.msc4140 {
            return;
        }
        match self.differe.besoin(maintenant_local()) {
            differe::Besoin::Rien => {}
            differe::Besoin::Deposer => self.annoncer().await,
            differe::Besoin::Relancer => {
                if !self.relancer_differe().await {
                    self.annoncer().await;
                }
            }
        }
    }

    async fn partir(&mut self) {
        if self.msc4140 {
            // Le départ ne doit pas retarder la fermeture (3 s au plus dans
            // `Voix::terminer`) : 1,5 s pour annuler, puis le contenu vide.
            let _ = tokio::time::timeout(Duration::from_millis(1_500), self.annuler_differe()).await;
        }
        if let Err(e) = self.salon.send_state_event_raw("org.matrix.msc3401.call.member", &self.cle_etat, json!({})).await {
            log::warn!("[Sion][voix] départ non publié : {e}");
        }
    }

    async fn lire_membres(&self) -> Vec<Appartenance> {
        let evenements = evenements_appel(&self.salon).await.unwrap_or_default();
        let joints: std::collections::HashSet<String> = match self.salon.members_no_sync(RoomMemberships::JOIN).await {
            Ok(m) => m.iter().map(|m| m.user_id().to_string()).collect(),
            Err(_) => return self.membres.clone(),
        };
        rtc::appartenances(&evenements, |u| joints.contains(u), self.horloge.maintenant_serveur())
    }

    fn remettre(&self, m: CleMedia) {
        let _ = self.cles.send(m);
    }

    /// Envoie une clé à ses destinataires ; renvoie ceux qui l'ont eue.
    async fn envoyer(&self, d: &Distribution) -> Distribution {
        let chiffrement = self.client.encryption();
        let mut appareils = Vec::new();
        for cible in &d.cibles {
            let Ok(u) = OwnedUserId::try_from(cible.utilisateur.as_str()) else { continue };
            let a = OwnedDeviceId::from(cible.appareil.as_str());
            let mut appareil = chiffrement.get_device(&u, &a).await.ok().flatten();
            if appareil.is_none() {
                // Appareil tout neuf : ses clés ne sont pas encore connues.
                let _ = chiffrement.request_user_identity(&u).await;
                appareil = chiffrement.get_device(&u, &a).await.ok().flatten();
            }
            match appareil {
                Some(x) => appareils.push(x),
                None => log::warn!("[Sion][voix] appareil {u} {a} inconnu : clé non envoyée"),
            }
        }
        let contenu = rtc::contenu_cle(self.salon.room_id().as_str(), &self.moi, &self.appareil, d.index, &d.cle, maintenant_local());
        let brut: Raw<AnyToDeviceEventContent> = match serde_json::value::to_raw_value(&contenu) {
            Ok(r) => Raw::from_json(r),
            Err(_) => return Distribution { cibles: Vec::new(), ..d.clone() },
        };
        let references: Vec<_> = appareils.iter().collect();
        let echecs = match chiffrement.encrypt_and_send_raw_to_device(references, rtc::TYPE_CLES, brut, CollectStrategy::AllDevices).await {
            Ok(e) => e,
            Err(e) => {
                log::warn!("[Sion][voix] clé {} non envoyée : {e}", d.index);
                return Distribution { cibles: Vec::new(), ..d.clone() };
            }
        };
        let recues: Vec<_> = d
            .cibles
            .iter()
            .filter(|c| {
                appareils.iter().any(|x| x.user_id().as_str() == c.utilisateur && x.device_id().as_str() == c.appareil)
                    && !echecs.iter().any(|(u, a)| u.as_str() == c.utilisateur && a.as_str() == c.appareil)
            })
            .cloned()
            .collect();
        log::info!("[Sion][voix] clé {} envoyée à {}/{} appareil(s)", d.index, recues.len(), d.cibles.len());
        Distribution { cibles: recues, ..d.clone() }
    }

    /// Les participants ont (peut-être) changé.
    async fn suivre_membres(&mut self, force: bool) {
        let membres = self.lire_membres().await;
        let present = membres.iter().any(|m| m.utilisateur == self.moi && m.appareil == self.appareil);
        if !present && self.annonce_a.elapsed() >= REPUBLIER_APRES {
            log::warn!("[Sion][voix] notre appartenance a disparu de l'état de {} : republiée", self.salon.room_id());
            self.annoncer().await;
        }
        if self.cree.is_none() {
            self.cree = membres.iter().find(|m| m.utilisateur == self.moi && m.appareil == self.appareil).map(|m| m.cree);
        }
        if !force && membres == self.membres {
            return;
        }
        self.membres = membres;
        if !self.chiffre {
            return;
        }
        let (premiere, envoi, liberees) = {
            let mut g = self.gestion.lock().unwrap();
            let (premiere, envoi) = g.planifier(&self.membres, maintenant_local(), &mut aleatoire);
            (premiere, envoi, g.liberer(&self.membres))
        };
        if let Some(m) = premiere {
            log::info!("[Sion][voix] première clé {} créée", m.index);
            self.remettre(m);
        }
        for m in liberees {
            self.remettre(m);
        }
        if let Some(d) = envoi {
            let recue = if d.cibles.is_empty() { d.clone() } else { self.envoyer(&d).await };
            self.gestion.lock().unwrap().distribuee(&recue);
            if d.nouvelle {
                // Laisser à la clé le temps d'arriver avant de chiffrer avec.
                let (gestion, cles) = (self.gestion.clone(), self.cles.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(rtc::DELAI_CLE_MS)).await;
                    let m = gestion.lock().unwrap().utiliser(d.index, &d.cle);
                    let _ = cles.send(m);
                });
            }
        }
        // Comme `reemitEncryptionKeys` à chaque changement de participants.
        let toutes = self.gestion.lock().unwrap().toutes();
        for m in toutes {
            self.remettre(m);
        }
    }

    fn recevoir(&self, expediteur: &str, appareil: Option<&str>, contenu: &Value) {
        if !self.chiffre {
            return;
        }
        let Some(cle) = rtc::lire_cle(expediteur, contenu, self.salon.room_id().as_str()) else { return };
        if appareil.is_some_and(|a| a != cle.appareil) {
            log::warn!("[Sion][voix] clé de {expediteur} : appareil déclaré {} ≠ appareil réel, ignorée", cle.appareil);
            return;
        }
        let index = cle.index;
        let media = self.gestion.lock().unwrap().recevoir(cle, maintenant_local(), &self.membres);
        match media {
            Some(m) => {
                log::info!("[Sion][voix] clé {index} reçue de {}", m.identite);
                self.remettre(m);
            }
            None => log::info!("[Sion][voix] clé {index} de {expediteur} mise de côté (appartenance pas encore vue)"),
        }
    }
}

/// Attend la durée donnée ; sans échéance, ne rend jamais la main (un
/// `select!` sans échéance ne doit pas tourner en boucle).
async fn attendre(delai: Option<Duration>) {
    match delai {
        Some(delai) => tokio::time::sleep(delai).await,
        None => std::future::pending().await,
    }
}

async fn session(mut etat: Etat, mut commandes: mpsc::UnboundedReceiver<Commande>, mut evenements: broadcast::Receiver<EvenementRtc>) {
    etat.annoncer().await;
    etat.suivre_membres(true).await;
    loop {
        // Échéance en temps réel, vérifiée au moins toutes les 5 minutes :
        // une minuterie monotone seule ne court pas pendant une veille.
        let reste = rtc::validite_restante(etat.cree, etat.expires, etat.horloge.maintenant_serveur());
        let attente = (reste - rtc::MARGE_RENOUVELLEMENT_MS).clamp(0, rtc::VERIFICATION_VALIDITE_MS);
        // Départ différé MSC4140 : relance toutes les 10 s tant qu'on est
        // dans l'appel (le différé, lui, court 30 s). Réveil au plus toutes
        // les 10 s : l'échéance est réévaluée à chaque tour, même si
        // l'horloge murale a sauté.
        let relance = if etat.msc4140 {
            etat.differe
                .attente(maintenant_local())
                .map(|ms| Duration::from_millis(ms.clamp(0, differe::RELANCE_MS) as u64))
        } else {
            None
        };
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(attente as u64)) => {
                let reste = rtc::validite_restante(etat.cree, etat.expires, etat.horloge.maintenant_serveur());
                if reste <= rtc::MARGE_RENOUVELLEMENT_MS {
                    // Comme `updateExpiryOnJoinedEvent` : même date de
                    // jonction, validité jusqu'à une heure après maintenant.
                    etat.annoncer().await;
                }
            }
            _ = attendre(relance) => {
                etat.entretenir_differe().await;
            }
            commande = commandes.recv() => match commande {
                Some(Commande::Etat { muet, sourd }) => {
                    etat.muet = muet;
                    etat.sourd = sourd;
                    etat.annoncer().await;
                }
                Some(Commande::Annoncer) => etat.annoncer().await,
                Some(Commande::Republier) => {
                    etat.annoncer().await;
                    etat.gestion.lock().unwrap().tout_repartager();
                    etat.suivre_membres(true).await;
                }
                Some(Commande::Quitter(fait)) => {
                    etat.partir().await;
                    let _ = fait.send(());
                    return;
                }
                None => return,
            },
            ev = evenements.recv() => match ev {
                Ok(EvenementRtc::Synchro) | Err(broadcast::error::RecvError::Lagged(_)) => etat.suivre_membres(false).await,
                Ok(EvenementRtc::Cle { expediteur, appareil, contenu }) => etat.recevoir(&expediteur, appareil.as_deref(), &contenu),
                Err(broadcast::error::RecvError::Closed) => return,
            },
        }
    }
}

impl CoeurMatrix {
    /// Rejoint l'appel d'un salon : jeton du serveur média, appartenance
    /// publiée, clés échangées. La session précédente est quittée.
    pub async fn rejoindre_voix(&self, salon: &str) -> Resultat<ConnexionVoix> {
        Box::pin(self.rejoindre_voix_(salon, None)).await
    }

    /// Comme `rejoindre_voix`, sans jeton du serveur média (`url` et `jeton`
    /// vides) et avec le service donné : pour éprouver l'appartenance et les
    /// clés sans LiveKit.
    pub async fn rejoindre_appel_seul(&self, salon: &str, service: &str) -> Resultat<ConnexionVoix> {
        Box::pin(self.rejoindre_voix_(salon, Some(service))).await
    }

    async fn rejoindre_voix_(&self, salon: &str, service_impose: Option<&str>) -> Resultat<ConnexionVoix> {
        self.voix.terminer().await;
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let room = self.salon(salon).await?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_string();
        let appareil = client.device_id().ok_or(Erreur::PasDeSession)?.to_string();
        let (foyer, url, jeton) = match service_impose {
            Some(service) => (Foyer { service: service.to_owned(), alias: salon.to_owned() }, String::new(), String::new()),
            None => {
                let foyer = trouver_foyer(&client, &room).await?;
                let (url, jeton) = jeton_media(&client, &foyer).await?;
                (foyer, url, jeton)
            }
        };
        let chiffre = room.latest_encryption_state().await?.is_encrypted();
        let version = room.version().map(|v| v.to_string()).unwrap_or_default();
        let gestion = Arc::new(MutexSync::new(GestionCles::nouveau(&moi, &appareil)));
        let identite = rtc::identite(&moi, &appareil);
        // MSC4140 : annoncé par le serveur ? Sinon, modèle actuel (témoin).
        let msc4140 = self.voix.differe_disponible(&client).await;
        log::info!(
            "[Sion][voix] appel de {salon} rejoint ({} ; {}{})",
            foyer.service,
            if chiffre { "chiffré" } else { "en clair" },
            if msc4140 { " ; départ différé MSC4140" } else { "" }
        );
        let etat = Etat {
            cle_etat: rtc::cle_etat(&moi, &appareil, &version),
            client,
            salon: room,
            moi,
            appareil,
            foyer,
            chiffre,
            muet: false,
            sourd: false,
            expires: rtc::EXPIRATION_MS,
            cree: None,
            membres: Vec::new(),
            gestion: gestion.clone(),
            cles: self.voix.cles.clone(),
            horloge: self.horloge.clone(),
            annonce_a: tokio::time::Instant::now(),
            msc4140,
            differe: Depot::nouveau(),
        };
        let (commandes, reception) = mpsc::unbounded_channel();
        let tache = tokio::spawn(session(etat, reception, self.voix.evenements.subscribe()));
        *self.voix.session.lock().await = Some(Session { salon: salon.to_owned(), commandes, gestion, tache });
        Ok(ConnexionVoix { salon: salon.to_owned(), url, jeton, chiffre, identite })
    }

    /// Quitte l'appel en cours (départ publié dans l'état du salon).
    pub async fn quitter_voix(&self) {
        self.voix.terminer().await;
    }

    /// Salon de l'appel en cours.
    pub async fn salon_voix(&self) -> Option<String> {
        self.voix.session.lock().await.as_ref().map(|s| s.salon.clone())
    }

    /// Mute et sourdine, annoncés dans l'appartenance (visibles depuis les
    /// autres salons, voir `buildCallMemberContent`).
    pub async fn etat_voix(&self, muet: bool, sourd: bool) -> bool {
        self.commande_voix(Commande::Etat { muet, sourd }).await
    }

    /// « On ne m'entend pas » : appartenance republiée, clé renouvelée et
    /// renvoyée à tous. `false` hors appel.
    pub async fn republier_voix(&self) -> bool {
        self.commande_voix(Commande::Republier).await
    }

    /// Réécrit notre appartenance sans toucher aux clés : le même chemin que
    /// le renouvellement périodique (`Etat::annoncer`), pour reprendre le
    /// dessus après un témoin de départ. `false` hors appel.
    pub async fn annoncer_voix(&self) -> bool {
        self.commande_voix(Commande::Annoncer).await
    }

    /// Signal « une réponse de synchro est arrivée » : l'appli y relit l'état
    /// du salon (témoin visant sa propre déclaration).
    pub fn synchronisations_voix(&self) -> tokio::sync::broadcast::Receiver<()> {
        self.voix.synchronisations.subscribe()
    }

    async fn commande_voix(&self, c: Commande) -> bool {
        self.voix.session.lock().await.as_ref().is_some_and(|s| s.commandes.send(c).is_ok())
    }

    /// Les clés des médias, à remettre au moteur LiveKit à mesure.
    pub fn cles_voix(&self) -> broadcast::Receiver<CleMedia> {
        self.voix.cles.subscribe()
    }

    /// Toutes les clés connues de l'appel en cours, pour un moteur média
    /// qui vient de démarrer.
    pub async fn cles_voix_connues(&self) -> Vec<CleMedia> {
        match self.voix.session.lock().await.as_ref() {
            Some(s) => s.gestion.lock().unwrap().toutes(),
            None => Vec::new(),
        }
    }
}
