//! The Matrix side of the voice. Joins the call of a room (token of the media
//! server, membership), keeps it up to date (renewal, mute and deafen), and
//! exchanges the media keys (`rtc.rs`).
//!
//! The media stays with the native LiveKit engine of the application: it
//! receives the address and the token from here, then the keys directly,
//! without going through the interface.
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
use crate::gestion::{http, http_session, ReponseServeur};
use crate::horloge::{maintenant_local, Horloge};
use crate::rtc::{self, Annonce, Appartenance, CleMedia, Distribution, Foyer, GestionCles};
use crate::synchro::evenements_appel;
use crate::{Erreur, Resultat};

/// What the sync passes to the voice session.
#[derive(Clone, Debug)]
pub(crate) enum EvenementRtc {
    /// A sync answer has arrived: the state of the rooms may have changed.
    Synchro,
    /// Decrypted key message (`io.element.call.encryption_keys`); the sender is
    /// the one the encryption guarantees.
    Cle { expediteur: String, appareil: Option<String>, contenu: Value },
}

/// To join the media: where, with which token, and under which identity.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnexionVoix {
    pub salon: String,
    /// `wss://…` of the media server.
    pub url: String,
    pub jeton: String,
    /// Encrypted room: so are the media, with the keys from here.
    pub chiffre: bool,
    /// Our identity on the media server (`@moi:serveur:APPAREIL`).
    pub identite: String,
}

enum Commande {
    Etat { muet: bool, sourd: bool },
    /// Rewrites our membership without touching the keys (self-repair when a
    /// departure witness was published against us).
    Annoncer,
    Republier,
    Quitter(oneshot::Sender<()>),
}

struct Session {
    commandes: mpsc::UnboundedSender<Commande>,
    gestion: Arc<MutexSync<GestionCles>>,
    tache: tokio::task::JoinHandle<()>,
}

pub(crate) struct Voix {
    evenements: broadcast::Sender<EvenementRtc>,
    cles: broadcast::Sender<CleMedia>,
    /// A sync answer has arrived: time to read the state of the room again
    /// (departure witness aimed at our declaration) without waiting for the
    /// next write.
    synchronisations: broadcast::Sender<()>,
    /// MSC4140 announced by the server, read when the session opens. `None`
    /// until `/versions` has answered.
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

    /// Reads `/versions`: does the server announce MSC4140 (delayed departure)?
    /// The result is logged and remembered until the next session.
    pub(crate) async fn detecter_differe(&self, client: &Client) {
        let disponible = sonder_versions(client).await;
        log::info!("[Sion][vocal] MSC4140 disponible={disponible}");
        *self.differe.write().await = Some(disponible);
    }

    /// Forgets the detection: new session, perhaps another server.
    pub(crate) async fn oublier_differe(&self) {
        *self.differe.write().await = None;
    }

    /// MSC4140 for this session: detected when it opened, or now when the probe
    /// has not answered yet.
    async fn differe_disponible(&self, client: &Client) -> bool {
        if let Some(disponible) = *self.differe.read().await {
            return disponible;
        }
        self.detecter_differe(client).await;
        self.differe.read().await.unwrap_or(false)
    }

    /// Channel fed by the sync.
    pub fn evenements(&self) -> broadcast::Sender<EvenementRtc> {
        self.evenements.clone()
    }

    /// "The sync has answered" signal, for the self-repair in the application.
    pub fn synchronisations(&self) -> broadcast::Sender<()> {
        self.synchronisations.clone()
    }

    /// Ends the current session: departure published, task stopped.
    async fn terminer(&self) {
        let Some(session) = self.session.lock().await.take() else { return };
        let (fait, attente) = oneshot::channel();
        if session.commandes.send(Commande::Quitter(fait)).is_ok() {
            // Leaving must not block a closing: 3 s at most.
            let _ = tokio::time::timeout(Duration::from_secs(3), attente).await;
        }
        session.tache.abort();
    }
}

/// The LiveKit service of the room: the one announced by its participants, else
/// that of the server (`.well-known`, `org.matrix.msc4143.rtc_foci`). The
/// LiveKit room bears the name announced in the Matrix room, else its
/// identifier.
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

/// Token of the media server, against an OpenID token of the account
/// (`/sfu/get`, else `/get_token`).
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
        // A passing network failure would deprive someone of voice: three
        // spaced attempts before the next route. An answer of the service, even
        // an error, is final.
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

/// When the sync starts: removes the memberships THIS device left by going away
/// without a word (crash, killed process). Without delayed events on the
/// server, one stays displayed in the call until the expiry (1 h).
///
/// Only those published BEFORE `avant` (server time, start of this process) are
/// orphans. The room list is published right at startup and this cleaning only
/// comes after the invitations (up to 90 s): it must not erase the membership
/// of a call joined in the meantime.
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

/// `GET /_matrix/client/versions`: does the server announce MSC4140? An error
/// (network, old server) means no: the model without it is kept.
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

/// What the session knows about itself.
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
    /// `expires` of our last announcement (ms since `cree`).
    expires: i64,
    /// Date we joined, read from the state once the event has come back.
    cree: Option<i64>,
    membres: Vec<Appartenance>,
    gestion: Arc<MutexSync<GestionCles>>,
    cles: broadcast::Sender<CleMedia>,
    horloge: Arc<Horloge>,
    /// Last publication of our membership.
    annonce_a: tokio::time::Instant,
    /// MSC4140 announced by the server (read when the session opens).
    msc4140: bool,
    /// Delayed departure: left, renewed every 10 s, cancelled when leaving.
    differe: Depot,
}

/// Our membership missing from the state of the room for longer than this after
/// publishing it: it was erased (or never received), so it is published again,
/// as MatrixRTC does. Below this, it may simply not have come back through the
/// sync yet.
const REPUBLIER_APRES: Duration = Duration::from_secs(20);

/// Beyond this, an MSC4140 request is dropped (and tried again later): it must
/// neither freeze the session loop nor delay the membership.
const DELAI_REQUETE_DIFFEREE: Duration = Duration::from_secs(4);

impl Etat {
    async fn annoncer(&mut self) {
        self.annonce_a = tokio::time::Instant::now();
        // Computed again at each announcement, republication included: this is
        // what repairs a membership that expired during a sleep.
        self.expires = rtc::expires_couvrant(self.cree, self.horloge.maintenant_serveur());
        // Like Element Call: the delayed departure is left BEFORE writing the
        // declaration, which then carries the marker.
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

    /// Sends an MSC4140 request to the server (path relative to the
    /// homeserver). Bounded: a slow request must not freeze the session loop or
    /// delay the membership.
    async fn envoyer_differe(&self, requete: &differe::Requete) -> Resultat<ReponseServeur> {
        let url = format!(
            "{}{}",
            self.client.homeserver().as_str().trim_end_matches('/'),
            requete.chemin
        );
        match tokio::time::timeout(
            DELAI_REQUETE_DIFFEREE,
            http_session(&self.client, requete.methode, &url, requete.corps.as_ref()),
        )
        .await
        {
            Ok(reponse) => reponse,
            Err(_) => Err(Erreur::Autre("délai MSC4140 dépassé".into())),
        }
    }

    /// Leaves the delayed departure when there is none (any more): state with
    /// an empty content, same type and same key as our declaration, 30 s delay.
    /// Any error is logged and leaves the model without it intact.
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

    /// Pushes back the deadline of the delayed departure. `false` when it is
    /// gone (404/409): the caller then rewrites its declaration and leaves a
    /// new one.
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
                // The server sent it (we were cut off), lost it, or does not
                // know this form: leave it again.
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
                // The delayed event still runs (30 s): nothing to rewrite,
                // retried in 10 s.
                true
            }
        }
    }

    /// Proper departure: cancels the delayed event (the server will not write
    /// `{}` by itself) before we write the empty content ourselves.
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
                // Unknown form of requests: a single attempt with the other one.
                Issue::FormatInconnu if essai == 0 => format = format.autre(),
                _ => {
                    log::warn!("[Sion][vocal] MSC4140 : annulation refusée — le serveur enverra le départ");
                    return;
                }
            }
        }
    }

    /// Renews the delayed departure; when it is gone (the server sent it during
    /// a cut), rewrites the declaration and leaves a new one.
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
            // Leaving must not delay the closing (3 s at most in
            // `Voix::terminer`): 1.5 s to cancel, then the empty content.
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

    /// Sends a key to its recipients; returns those who got it.
    async fn envoyer(&self, d: &Distribution) -> Distribution {
        let chiffrement = self.client.encryption();
        let mut appareils = Vec::new();
        for cible in &d.cibles {
            let Ok(u) = OwnedUserId::try_from(cible.utilisateur.as_str()) else { continue };
            let a = OwnedDeviceId::from(cible.appareil.as_str());
            let mut appareil = chiffrement.get_device(&u, &a).await.ok().flatten();
            if appareil.is_none() {
                // Brand new device: its keys are not known yet.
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

    /// The participants (may) have changed.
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
                // Give the key time to arrive before encrypting with it.
                let (gestion, cles) = (self.gestion.clone(), self.cles.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(rtc::DELAI_CLE_MS)).await;
                    let m = gestion.lock().unwrap().utiliser(d.index, &d.cle);
                    let _ = cles.send(m);
                });
            }
        }
        // Keys given again at each change of participants.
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

/// Waits for the given duration; without a deadline, never returns (a `select!`
/// without a deadline must not spin).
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
        // Deadline in real time, checked at least every 5 minutes: a monotonic
        // timer alone does not run during a sleep.
        let reste = rtc::validite_restante(etat.cree, etat.expires, etat.horloge.maintenant_serveur());
        let attente = (reste - rtc::MARGE_RENOUVELLEMENT_MS).clamp(0, rtc::VERIFICATION_VALIDITE_MS);
        // Delayed departure (MSC4140): renewed every 10 s while in the call
        // (the event itself runs 30 s). Wakes at least every 10 s: the deadline
        // is evaluated at each turn, even when the wall clock jumped.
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
                    // Same joining date, validity up to one hour from now.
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
    /// Joins the call of a room: token of the media server, membership
    /// published, keys exchanged. The previous session is left.
    pub async fn rejoindre_voix(&self, salon: &str) -> Resultat<ConnexionVoix> {
        Box::pin(self.rejoindre_voix_(salon, None)).await
    }

    /// Like `rejoindre_voix`, without a token of the media server (empty `url`
    /// and `jeton`) and with the given service: to test the membership and the
    /// keys without LiveKit.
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
        // MSC4140: announced by the server? Otherwise the witness does the
        // work.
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
        *self.voix.session.lock().await = Some(Session { commandes, gestion, tache });
        Ok(ConnexionVoix { salon: salon.to_owned(), url, jeton, chiffre, identite })
    }

    /// Leaves the current call (departure published in the state of the room).
    pub async fn quitter_voix(&self) {
        self.voix.terminer().await;
    }

    /// Mute and deafen, announced in the membership (visible from the other
    /// rooms).
    pub async fn etat_voix(&self, muet: bool, sourd: bool) -> bool {
        self.commande_voix(Commande::Etat { muet, sourd }).await
    }

    /// "Nobody hears me": membership published again, key renewed and sent
    /// again to everyone. `false` outside a call.
    pub async fn republier_voix(&self) -> bool {
        self.commande_voix(Commande::Republier).await
    }

    /// Rewrites our membership without touching the keys: the same way as the
    /// periodic renewal (`Etat::annoncer`), to prevail over a departure
    /// witness. `false` outside a call.
    pub async fn annoncer_voix(&self) -> bool {
        self.commande_voix(Commande::Annoncer).await
    }

    /// "A sync answer has arrived" signal: the application then reads the state
    /// of the room again (witness aimed at its own declaration).
    pub fn synchronisations_voix(&self) -> tokio::sync::broadcast::Receiver<()> {
        self.voix.synchronisations.subscribe()
    }

    async fn commande_voix(&self, c: Commande) -> bool {
        self.voix.session.lock().await.as_ref().is_some_and(|s| s.commandes.send(c).is_ok())
    }

    /// The media keys, for the LiveKit engine as they come.
    pub fn cles_voix(&self) -> broadcast::Receiver<CleMedia> {
        self.voix.cles.subscribe()
    }

    /// All the known keys of the current call, for a media engine that has just
    /// started.
    pub async fn cles_voix_connues(&self) -> Vec<CleMedia> {
        match self.voix.session.lock().await.as_ref() {
            Some(s) => s.gestion.lock().unwrap().toutes(),
            None => Vec::new(),
        }
    }
}
