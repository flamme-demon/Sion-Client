//! Members, rooms, profile, devices and administration. Administration goes
//! through a proxy: the access token does not leave Rust.
use std::collections::HashMap;
use std::future::IntoFuture;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState;
use matrix_sdk::ruma::api::client::room::create_room::v3::{Request as CreerSalon, RoomPreset};
use matrix_sdk::ruma::api::client::membership::{get_member_events, invite_user};
use matrix_sdk::ruma::api::client::room::Visibility;
use matrix_sdk::ruma::api::client::uiaa::AuthData;
use matrix_sdk::ruma::events::presence::PresenceEvent;
use matrix_sdk::ruma::events::room::join_rules::JoinRule;
use matrix_sdk::ruma::events::room::member::{MembershipState, RoomMemberEventContent};
use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
use matrix_sdk::ruma::events::room::power_levels::{
    RoomPowerLevels, RoomPowerLevelsEventContent, UserPowerLevel,
};
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::presence::PresenceState;
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{Int, OwnedDeviceId, OwnedUserId, RoomAliasId, RoomId, UserId};
use matrix_sdk::{Client, Room, RoomMemberships};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::watch;
use tokio::sync::broadcast::error::RecvError;

use crate::administration::{self, CandidatAdmin};
use crate::coeur::CoeurMatrix;
use crate::{membres, Erreur, Resultat};

/// State event of the client version.
const EVENEMENT_VERSION: &str = "com.sion.client_version";
/// Wait for an answer of the administration bot.
const DELAI_COMMANDE: Duration = Duration::from_secs(15);
/// Administration commands run one at a time: the bot puts no correlation
/// identifier in its answer, so two simultaneous commands in the same room
/// could not tell which one is theirs. Each answer is read after the anchor of
/// the thread.
static COMMANDES_ADMIN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Message of the bot that arrived **after** `ancre`, the identifier of the
/// last known event before sending. A time window alone lets a command read the
/// answer of the previous one when they are close together.
pub(crate) fn reponse_robot(
    evenements: &[Value],
    ancre: Option<&str>,
    robot: &str,
    envoye: i64,
) -> Option<String> {
    let debut = match ancre.and_then(|id| {
        evenements
            .iter()
            .position(|e| e.get("event_id").and_then(Value::as_str) == Some(id))
    }) {
        Some(position) => position + 1,
        // Anchor evicted from the cache: falls back to the time of sending,
        // never to a message older than the command.
        None if ancre.is_some() => evenements
            .iter()
            .position(|e| {
                e.get("origin_server_ts")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    >= envoye
            })
            .unwrap_or(evenements.len()),
        None => 0,
    };
    evenements[debut..].iter().find_map(|evenement| {
        if evenement.get("type").and_then(Value::as_str) != Some("m.room.message")
            || evenement.get("sender").and_then(Value::as_str) != Some(robot)
        {
            return None;
        }
        let contenu = evenement.get("content")?;
        let texte = contenu
            .get("formatted_body")
            .or_else(|| contenu.get("body"))
            .and_then(Value::as_str)?;
        // An empty HTML envelope (<p></p>) is not an answer: it must not hide
        // the next message of the bot.
        let mut vide = true;
        let mut dans_balise = false;
        for caractere in texte.chars() {
            match caractere {
                '<' => dans_balise = true,
                '>' => dans_balise = false,
                c if !dans_balise && !c.is_whitespace() => {
                    vide = false;
                    break;
                }
                _ => {}
            }
        }
        (!vide).then(|| texte.to_owned())
    })
}

/// A joined member, with their power level.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MembreSalon {
    pub user_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub power_level: i64,
    /// Matrix presence state; no value when the server provides none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presence: Option<String>,
}

/// Profile offered by the directory of the server, without session information.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UtilisateurAnnuaire {
    pub user_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultatAnnuaire {
    pub utilisateurs: Vec<UtilisateurAnnuaire>,
    pub limite: bool,
}

/// What the interface reads of a room for its management screens.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetailsSalon {
    pub membres: Vec<MembreSalon>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adhesions: Option<Vec<crate::fonctions_sion::EtatSalon>>,
    /// Level of this account; `i64::MAX` = infinite (creator).
    pub moi: i64,
    /// Level required for the state (50 by default).
    pub niveau_etat: i64,
    /// Level required to invite (0 by default).
    pub niveau_invitation: i64,
    /// Level required to delete someone else's message.
    pub niveau_suppression: i64,
    /// Can this account write?
    pub peut_ecrire: bool,
    /// « public », « invite »…
    pub regle_acces: Option<String>,
    /// Algorithm of `m.room.encryption`; `None` when the room is not encrypted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encryption: Option<String>,
}

/// A device of the account, in the format of the API.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Appareil {
    pub device_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen_ts: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen_ip: Option<String>,
}

/// Raw answer of the administration proxy.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReponseServeur {
    pub status: u16,
    pub corps: Value,
}

/// Level of an account; infinity (creator, v12 room) becomes `i64::MAX`, which
/// the front turns into `Infinity`.
fn en_nombre(niveau: UserPowerLevel) -> i64 {
    match niveau {
        UserPowerLevel::Int(n) => n.into(),
        _ => i64::MAX,
    }
}

/// Power levels of a room read from the server (`/state/m.room.power_levels`)
/// and not from the store: a role changed just now only enters it at the next
/// /sync, and the reading that follows showed the old role. Falls back to the
/// store when the server does not answer.
async fn niveaux_du_serveur(room: &Room) -> Resultat<RoomPowerLevels> {
    let requete = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::RoomPowerLevels,
        String::new(),
    );
    let contenu = Box::pin(room.client().send(requete).into_future())
        .await
        .ok()
        .and_then(|r| r.into_content().deserialize_as_unchecked::<RoomPowerLevelsEventContent>().ok());
    if let (Some(contenu), Some(createurs)) = (contenu, room.creators()) {
        let regles = room.clone_info().room_version_rules_or_default();
        return Ok(RoomPowerLevels::new(contenu.into(), &regles.authorization, createurs));
    }
    Ok(room.power_levels().await.map_err(matrix_sdk::Error::from)?)
}

/// Is the account invited or already a member, according to the server? The
/// list of those present always answers 200: asking for the state of an account
/// that never came returned a 404, logged as an ERROR by the SDK at each
/// admission.
async fn presence_serveur(room: &Room, id: &UserId) -> Option<MembershipState> {
    let mut requete = get_member_events::v3::Request::new(room.room_id().to_owned());
    requete.not_membership = Some(MembershipState::Leave);
    let reponse = Box::pin(room.client().send(requete).into_future()).await.ok()?;
    reponse.chunk.iter().find_map(|brut| {
        let evenement = brut.deserialize_as_unchecked::<Value>().ok()?;
        adhesion_dans(&evenement, id.as_str())
    })
}

/// Membership carried by an `m.room.member`, when it concerns this account.
fn adhesion_dans(evenement: &Value, id: &str) -> Option<MembershipState> {
    (evenement["state_key"] == id)
        .then(|| evenement["content"]["membership"].as_str().map(MembershipState::from))
        .flatten()
}

/// Invites an account. The SDK first shares the keys of the history; from an
/// unverified device this sharing fails and the invitation was not sent. It
/// then goes without the history.
async fn inviter_membre(room: &Room, id: &UserId) -> Resultat<()> {
    let Err(e) = Box::pin(room.invite_user_by_id(id)).await else { return Ok(()) };
    // A refusal of the server (permissions, already a member) stays a refusal.
    if e.as_client_api_error().is_some() {
        return Err(e.into());
    }
    log::warn!("[Sion][matrix] historique non partagé avec {id} ({e}) : invitation simple");
    let requete = invite_user::v3::Request::new(
        room.room_id().to_owned(),
        invite_user::v3::InvitationRecipient::UserId(invite_user::v3::InviteUserId::new(id.to_owned())),
    );
    Box::pin(room.client().send(requete).into_future()).await.map_err(matrix_sdk::Error::from)?;
    Ok(())
}

/// Membership of an account read from the server (`None`: never came, or silent
/// server), not from the store, which /sync may not have updated yet.
async fn adhesion_serveur(room: &Room, id: &UserId) -> Option<MembershipState> {
    let requete = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::RoomMember,
        id.to_string(),
    );
    Box::pin(room.client().send(requete).into_future())
        .await
        .ok()?
        .into_content()
        .deserialize_as_unchecked::<RoomMemberEventContent>()
        .ok()
        .map(|contenu| contenu.membership)
}

/// First useful line of an answer of the bot, to say why an addition failed.
fn refus_robot(reponse: &str) -> String {
    let ligne = reponse
        .lines()
        .map(|l| l.trim().trim_matches('`').trim())
        .find(|l| !l.is_empty())
        .unwrap_or("ajout refusé par le serveur");
    ligne.chars().take(240).collect()
}

/// Room address that cannot exist (`#sion-sonde-<aléa>:serveur`).
fn adresse_sonde(serveur: &str) -> Resultat<String> {
    let mut alea = [0u8; 12];
    getrandom::fill(&mut alea).map_err(|e| Erreur::Autre(format!("aléa indisponible : {e}")))?;
    let suffixe: String = alea.iter().map(|o| format!("{o:02x}")).collect();
    Ok(format!("#sion-sonde-{suffixe}:{serveur}"))
}

/// Segment of a URL path: `#`, `:` and the rest encoded.
pub(crate) fn encoder_segment(segment: &str) -> String {
    let mut url = matrix_sdk::reqwest::Url::parse("https://sion.invalid/").expect("URL fixe");
    url.path_segments_mut().expect("URL fixe").push(segment);
    url.path().trim_start_matches('/').to_owned()
}

fn utilisateur(id: &str) -> Resultat<OwnedUserId> {
    UserId::parse(id).map_err(|e| Erreur::Autre(format!("identifiant invalide {id} : {e}")))
}

fn maintenant_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn brut<T>(valeur: Value) -> Resultat<Raw<T>> {
    Ok(Raw::from_json_string(valeur.to_string())?)
}

/// Content of a state event, in JSON.
async fn contenu_etat(salon: &Room, type_: StateEventType) -> Option<Value> {
    let brut = salon.get_state_event(type_, "").await.ok().flatten()?;
    let json = match brut {
        RawAnySyncOrStrippedState::Sync(e) => e.json().get().to_owned(),
        RawAnySyncOrStrippedState::Stripped(e) => e.json().get().to_owned(),
    };
    serde_json::from_str::<Value>(&json).ok()?.get("content").cloned()
}

/// Password authentication for a UIA request, in the format of the protocol.
fn auth_mot_de_passe(moi: &str, mot_de_passe: &str, session: Option<&str>) -> Resultat<AuthData> {
    let mut auth = json!({
        "type": "m.login.password",
        "identifier": { "type": "m.id.user", "user": moi },
        "password": mot_de_passe,
    });
    if let Some(s) = session {
        auth["session"] = s.into();
    }
    Ok(serde_json::from_value(auth)?)
}

/// HTTP client of the raw requests. Building one reads all the certificates of
/// the system again: it is built once. No connection is kept between two
/// requests, since one that a change of network has cut would hold the next ones
/// until their delay. A server that no longer answers gives an error instead of
/// blocking the action for ever.
pub(crate) fn client_http() -> &'static matrix_sdk::reqwest::Client {
    static CLIENT: std::sync::OnceLock<matrix_sdk::reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        matrix_sdk::reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            .pool_max_idle_per_host(0)
            .build()
            .unwrap_or_default()
    })
}

/// Raw HTTP request (registration, proxy): JSON in, status and JSON (or `null`)
/// out.
pub(crate) async fn http(methode: &str, url: &str, jeton: Option<&str>, corps: Option<&Value>) -> Resultat<ReponseServeur> {
    let methode = matrix_sdk::reqwest::Method::from_bytes(methode.as_bytes()).map_err(|e| Erreur::Autre(e.to_string()))?;
    let mut requete = client_http().request(methode, url).header("Content-Type", "application/json");
    if let Some(jeton) = jeton {
        requete = requete.bearer_auth(jeton);
    }
    if let Some(corps) = corps {
        requete = requete.body(corps.to_string());
    }
    let reponse = requete.send().await.map_err(|e| Erreur::Autre(avec_causes(&e)))?;
    let status = reponse.status().as_u16();
    let octets = reponse.bytes().await.map_err(|e| Erreur::Autre(e.to_string()))?;
    Ok(ReponseServeur { status, corps: serde_json::from_slice(&octets).unwrap_or(Value::Null) })
}

/// Raw HTTP request with the token of the session. An OAuth token only lasts a
/// few minutes: once expired, it is renewed and the request is sent again once,
/// as the SDK does for its own.
pub(crate) async fn http_session(client: &Client, methode: &str, url: &str, corps: Option<&Value>) -> Resultat<ReponseServeur> {
    let reponse = http(methode, url, client.access_token().as_deref(), corps).await?;
    let expire = reponse.status == 401 && reponse.corps["errcode"] == "M_UNKNOWN_TOKEN";
    if !expire || client.oauth().client_id().is_none() {
        return Ok(reponse);
    }
    client.refresh_access_token().await.map_err(|e| Erreur::Autre(e.to_string()))?;
    http(methode, url, client.access_token().as_deref(), corps).await
}

/// An error and its causes: "error sending request" alone does not tell DNS,
/// connection and TLS apart.
fn avec_causes(e: &dyn std::error::Error) -> String {
    let mut texte = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        texte.push_str(" : ");
        texte.push_str(&c.to_string());
        cause = c.source();
    }
    texte
}

/// URL of the server, discovered as when signing in (`.well-known`).
pub(crate) async fn adresse_serveur(serveur: &str) -> Resultat<String> {
    let client = Client::builder().server_name_or_homeserver_url(serveur).build().await?;
    Ok(client.homeserver().to_string().trim_end_matches('/').to_owned())
}

/// Joined rooms, described to recognise the administration room.
async fn candidats(client: &Client) -> Vec<(String, String, String, Vec<String>)> {
    let mut liste = Vec::new();
    for salon in client.joined_rooms() {
        let membres: Vec<String> = salon
            .members_no_sync(RoomMemberships::JOIN)
            .await
            .unwrap_or_default()
            .iter()
            .map(|m| m.user_id().to_string())
            .collect();
        let nom = salon.cached_display_name().map(|n| n.to_string()).unwrap_or_default();
        let alias = salon.canonical_alias().map(|a| a.to_string()).unwrap_or_default();
        liste.push((salon.room_id().to_string(), nom, alias, membres));
    }
    liste
}

fn vue(liste: &[(String, String, String, Vec<String>)]) -> Vec<CandidatAdmin<'_>> {
    liste.iter().map(|(id, nom, alias, membres)| CandidatAdmin { id, nom, alias, membres }).collect()
}

/// Administration navigation, distinct from the rights on a space or room.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NavigationAdministration {
    pub utilisateur: String,
    pub appareil: String,
    pub salon: Option<String>,
    pub administrateur: bool,
}

async fn navigation_administration(client: &Client) -> Resultat<NavigationAdministration> {
    let utilisateur = client.user_id().ok_or(Erreur::PasDeSession)?;
    let serveur = utilisateur.server_name().as_str();
    let liste = candidats(client).await;
    let candidats = vue(&liste);
    let salon = administration::salon_admin(&candidats, serveur).map(str::to_owned);
    let niveaux =
        if let Some(id) = administration::salon_admin_pour_les_niveaux(&candidats, serveur) {
            match client.get_room(
                RoomId::parse(id)
                    .map_err(|e| Erreur::Autre(e.to_string()))?
                    .as_ref(),
            ) {
                Some(room) => contenu_etat(&room, StateEventType::RoomPowerLevels)
                    .await
                    .unwrap_or(Value::Null),
                None => Value::Null,
            }
        } else {
            Value::Null
        };
    Ok(NavigationAdministration {
        utilisateur: utilisateur.to_string(),
        appareil: client
            .device_id()
            .map(ToString::to_string)
            .unwrap_or_default(),
        salon,
        administrateur: administration::admins_du_serveur(&niveaux, serveur)
            .iter()
            .any(|id| id == utilisateur.as_str()),
    })
}

struct AbonnementAdministration {
    client: Client,
    handler: Option<matrix_sdk::event_handler::EventHandlerHandle>,
}

fn actualise_navigation_admin(
    event: &matrix_sdk::ruma::events::AnySyncStateEvent,
    utilisateur: &str,
    robot: &str,
) -> bool {
    use matrix_sdk::ruma::events::AnySyncStateEvent;
    match event {
        AnySyncStateEvent::RoomMember(membre) => {
            membre.state_key().as_str() == utilisateur || membre.state_key().as_str() == robot
        }
        AnySyncStateEvent::RoomPowerLevels(_)
        | AnySyncStateEvent::RoomName(_)
        | AnySyncStateEvent::RoomCanonicalAlias(_) => true,
        _ => false,
    }
}
impl Drop for AbonnementAdministration {
    fn drop(&mut self) {
        if let Some(handler) = self.handler.take() {
            self.client.remove_event_handler(handler);
        }
    }
}

/// UTC calendar date from a number of Unix days (Hinnant's algorithm).
fn jour_civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Name of a transcript session room: UTC date only, never any transcribed
/// text.
pub(crate) fn nom_salon_transcription(started_at: i64) -> String {
    let seconds = started_at.div_euclid(1_000);
    let (year, month, day) = jour_civil(seconds.div_euclid(86_400));
    let hours = seconds.rem_euclid(86_400) / 3_600;
    let minutes = seconds.rem_euclid(3_600) / 60;
    format!("Transcription — {day:02}/{month:02}/{year} {hours:02}:{minutes:02}")
}

impl CoeurMatrix {
    /// Initial state, then relevant events, without reading the members at each
    /// message, voice change or render. The subscription is released when closed.
    pub async fn observer_administration(
        &self,
    ) -> Resultat<watch::Receiver<Option<NavigationAdministration>>> {
        use matrix_sdk::ruma::events::AnySyncStateEvent;
        let client = self.client_actif().await?;
        let mut observateurs = self.observateurs.lock().unwrap();
        let observateurs = observateurs.as_mut().ok_or(Erreur::PasDeSession)?;
        let (signal, mut changements) = watch::channel(());
        let utilisateur = client.user_id().ok_or(Erreur::PasDeSession)?.to_string();
        let robot = administration::robot(
            client
                .user_id()
                .ok_or(Erreur::PasDeSession)?
                .server_name()
                .as_str(),
        );
        let handler = client.add_event_handler(move |event: AnySyncStateEvent| {
            let signal = signal.clone();
            let utilisateur = utilisateur.clone();
            let robot = robot.clone();
            async move {
                if actualise_navigation_admin(&event, &utilisateur, &robot) {
                    signal.send_replace(());
                }
            }
        });
        let abonnement = AbonnementAdministration {
            client: client.clone(),
            handler: Some(handler),
        };
        let (publication, reception) = watch::channel(None);
        let tache = tokio::spawn(async move {
            let _abonnement = abonnement;
            loop {
                let prochaine = navigation_administration(&client).await.ok();
                publication.send_if_modified(|precedente| {
                    if *precedente == prochaine {
                        false
                    } else {
                        *precedente = prochaine;
                        true
                    }
                });
                tokio::select! {
                    _ = publication.closed() => break,
                    change = changements.changed() => {
                        if change.is_err() { break; }
                        tokio::time::sleep(Duration::from_millis(180)).await;
                        changements.borrow_and_update();
                    },
                }
            }
        });
        observateurs.retain(|tache| !tache.is_finished());
        observateurs.push(tache);
        Ok(reception)
    }
}

/// No implied status for a missing, invalid or unknown event.
fn presences_connues(evenements: Vec<Raw<PresenceEvent>>) -> HashMap<String, String> {
    evenements.into_iter().filter_map(|brut| {
        let ev = brut.deserialize().ok()?;
        let statut = match ev.content.presence {
            PresenceState::Online => "online",
            PresenceState::Unavailable => "unavailable",
            PresenceState::Offline => "offline",
            _ => return None,
        };
        Some((ev.sender.to_string(), statut.to_owned()))
    }).collect()
}

// Each public method returns a boxed future (see `recursion_limit` in lib.rs);
// the work is in its twin with the `_` suffix.
impl CoeurMatrix {
    async fn client_actif(&self) -> Resultat<Client> {
        self.client().await.ok_or(Erreur::PasDeSession)
    }

    // ── Lecture ──────────────────────────────────────────────────────────────

    /// Search by name in the Matrix directory. The token stays in the core.
    pub async fn rechercher_utilisateurs(&self, terme: &str) -> Resultat<ResultatAnnuaire> {
        Box::pin(self.rechercher_utilisateurs_(terme)).await
    }

    async fn rechercher_utilisateurs_(&self, terme: &str) -> Resultat<ResultatAnnuaire> {
        let terme = terme.trim();
        if terme.is_empty() {
            return Ok(ResultatAnnuaire { utilisateurs: Vec::new(), limite: false });
        }
        if terme.chars().count() > 255 {
            return Err(Erreur::Autre("Recherche trop longue".into()));
        }
        let client = self.client_actif().await?;
        let reponse = client.search_users(terme, 50).await.map_err(matrix_sdk::Error::from)?;
        let limite = reponse.limited || reponse.results.len() > 50;
        let utilisateurs = reponse.results.into_iter().take(50).map(|u| UtilisateurAnnuaire {
            display_name: u.display_name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| u.user_id.localpart().to_owned()),
            avatar_url: u.avatar_url.and_then(|url| self.medias().url_avatar(url.as_str())),
            user_id: u.user_id.to_string(),
        }).collect();
        Ok(ResultatAnnuaire { utilisateurs, limite })
    }

    /// People already met, offered before any search: direct message contacts
    /// first, then the members of the joined rooms and spaces, most often met
    /// first. Read from the local cache.
    pub async fn contacts_connus(&self) -> Resultat<Vec<UtilisateurAnnuaire>> {
        Box::pin(self.contacts_connus_()).await
    }

    async fn contacts_connus_(&self) -> Resultat<Vec<UtilisateurAnnuaire>> {
        struct Contact {
            mp: bool,
            salons: usize,
            nom: Option<String>,
            avatar: Option<String>,
        }
        let client = self.client_actif().await?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_owned();
        let robot = administration::robot(moi.server_name().as_str());
        let mut connus: HashMap<OwnedUserId, Contact> = HashMap::new();
        for salon in client.joined_rooms() {
            // A large public room does not make contacts, nor does a transcript
            // room (oneself and the bot).
            let transcription = salon
                .room_type()
                .is_some_and(|genre| genre.to_string() == crate::salons::TYPE_SALON_TRANSCRIPTION);
            if transcription || salon.joined_members_count() > 500 {
                continue;
            }
            let mp = salon.is_direct().await.unwrap_or(false);
            for membre in salon.members_no_sync(RoomMemberships::JOIN).await? {
                if membre.user_id() == moi || membre.user_id().as_str() == robot {
                    continue;
                }
                let contact = connus.entry(membre.user_id().to_owned()).or_insert(Contact {
                    mp: false,
                    salons: 0,
                    nom: None,
                    avatar: None,
                });
                contact.mp |= mp;
                contact.salons += 1;
                if contact.nom.is_none() {
                    contact.nom = membre.display_name().map(str::trim).filter(|nom| !nom.is_empty()).map(str::to_owned);
                }
                if contact.avatar.is_none() {
                    contact.avatar = membre.avatar_url().and_then(|url| self.medias().url_avatar(url.as_str()));
                }
            }
        }
        let mut liste: Vec<_> = connus
            .into_iter()
            .map(|(id, contact)| {
                let nom = contact.nom.unwrap_or_else(|| id.localpart().to_owned());
                (contact.mp, contact.salons, nom.to_lowercase(), UtilisateurAnnuaire {
                    display_name: nom,
                    avatar_url: contact.avatar,
                    user_id: id.to_string(),
                })
            })
            .collect();
        liste.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then_with(|| a.2.cmp(&b.2)));
        Ok(liste.into_iter().take(200).map(|(_, _, _, contact)| contact).collect())
    }

    /// Members and power levels of a room, for the management screens.
    pub async fn details_salon(&self, salon: &str) -> Resultat<DetailsSalon> {
        Box::pin(self.details_salon_(salon)).await
    }

    pub async fn details_salon_complet(&self, salon: &str) -> Resultat<DetailsSalon> {
        let mut details = self.details_salon(salon).await?;
        let room = self.salon(salon).await?;
        // Read an authoritative snapshot, including changes acknowledged before /sync.
        let requete = matrix_sdk::ruma::api::client::membership::get_member_events::v3::Request::new(room.room_id().to_owned());
        let reponse = Box::pin(room.client().send(requete).into_future()).await.map_err(matrix_sdk::Error::from)?;
        let pouvoirs = Box::pin(niveaux_du_serveur(&room)).await?;
        let adhesions: Vec<_> = reponse.chunk.into_iter().filter_map(|e| {
            let v: Value = serde_json::from_str(e.json().get()).ok()?;
            Some(crate::fonctions_sion::EtatSalon {
                state_key: v.get("state_key")?.as_str()?.to_owned(),
                content: v.get("content")?.clone(),
                sender: v.get("sender").and_then(Value::as_str).map(str::to_owned),
            })
        }).collect();
        details.membres = adhesions.iter().filter(|e| e.content.get("membership").and_then(Value::as_str) == Some("join"))
            .map(|e| MembreSalon {
                user_id: e.state_key.clone(),
                display_name: e.content.get("displayname").and_then(Value::as_str).filter(|s| !s.trim().is_empty()).unwrap_or(&e.state_key).to_owned(),
                avatar_url: None,
                presence: None,
                power_level: UserId::parse(&e.state_key).map(|id| en_nombre(pouvoirs.for_user(&id))).unwrap_or(0),
            }).collect();
        details.adhesions = Some(adhesions);
        Ok(details)
    }

    async fn details_salon_(&self, salon: &str) -> Resultat<DetailsSalon> {
        let salon = self.salon(salon).await?;
        // Joined room whose creation is not synchronised yet: a space just
        // created, which "Manage the space" opens at once.
        if salon.state() == matrix_sdk::RoomState::Joined
            && salon.creators().is_none()
            && !crate::espaces::etat_initial_recu(&salon, Duration::from_secs(15)).await?
        {
            return Err(Erreur::Autre("Ce salon est créé mais sa synchronisation tarde ; réessayez dans quelques instants".into()));
        }
        let client = salon.client();
        let moi = client.user_id().map(|u| u.to_string()).unwrap_or_default();
        let niveaux = administration::niveaux(contenu_etat(&salon, StateEventType::RoomPowerLevels).await.as_ref());
        // Level computed by matrix-sdk: it knows the creators of a version 12
        // room, whose level is infinite.
        let calcul = salon.power_levels().await.ok();
        let niveau = |id: &str| match (&calcul, UserId::parse(id)) {
            (Some(p), Ok(uid)) => en_nombre(p.for_user(&uid)),
            _ => niveaux.utilisateurs.get(id).copied().unwrap_or(niveaux.par_defaut),
        };
        let tous = salon.members_no_sync(RoomMemberships::all()).await?;
        let ids: Vec<_> = tous.iter().filter(|m| m.membership() == &MembershipState::Join)
            .map(|m| m.user_id().to_owned()).collect();
        // Reads the local store fed by /sync: no request per member.
        let presences = presences_connues(client.state_store().get_presence_events(&ids).await.unwrap_or_default());
        let mut noms = membres::noms_du_salon(&tous);
        let membres = tous
            .iter()
            .filter(|m| m.membership() == &MembershipState::Join)
            .map(|m| {
                let id = m.user_id().to_string();
                MembreSalon {
                    display_name: noms.remove(&id).unwrap_or_else(|| id.clone()),
                    avatar_url: m.avatar_url().and_then(|u| self.medias().url_avatar(u.as_str())),
                    power_level: niveau(&id),
                    presence: presences.get(&id).cloned(),
                    user_id: id,
                }
            })
            .collect();
        let regle = contenu_etat(&salon, StateEventType::RoomJoinRules).await;
        let encryption = contenu_etat(&salon, StateEventType::RoomEncryption)
            .await
            .and_then(|contenu| {
                contenu
                    .get("algorithm")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
        Ok(DetailsSalon {
            membres,
            adhesions: None,
            moi: niveau(&moi),
            niveau_etat: niveaux.etat,
            niveau_invitation: niveaux.invitation,
            niveau_suppression: niveaux.suppression,
            peut_ecrire: niveau(&moi) >= niveaux.message,
            regle_acces: regle.and_then(|r| r.get("join_rule").and_then(Value::as_str).map(str::to_owned)),
            encryption,
        })
    }

    /// Administrators of the server.
    pub async fn admins_serveur(&self) -> Resultat<Vec<String>> {
        Box::pin(self.admins_serveur_()).await
    }

    async fn admins_serveur_(&self) -> Resultat<Vec<String>> {
        let client = self.client_actif().await?;
        let serveur = client.user_id().ok_or(Erreur::PasDeSession)?.server_name().to_string();
        let liste = candidats(&client).await;
        let Some(id) = administration::salon_admin_pour_les_niveaux(&vue(&liste), &serveur) else {
            return Ok(Vec::new());
        };
        let salon = self.salon(id).await?;
        let niveaux = contenu_etat(&salon, StateEventType::RoomPowerLevels).await.unwrap_or(Value::Null);
        Ok(administration::admins_du_serveur(&niveaux, &serveur))
    }

    /// Display name of an account.
    pub async fn nom_utilisateur(&self, id: &str) -> Resultat<Option<String>> {
        Box::pin(self.nom_utilisateur_(id)).await
    }

    async fn nom_utilisateur_(&self, id: &str) -> Resultat<Option<String>> {
        let client = self.client_actif().await?;
        Ok(client.account().fetch_user_profile_of(&utilisateur(id)?).await.ok().and_then(|p| {
            p.get("displayname").and_then(|v| v.as_str().map(str::to_owned))
        }))
    }

    /// Avatar of an account, as an http URL.
    pub async fn avatar_utilisateur(&self, id: &str) -> Resultat<Option<String>> {
        Box::pin(self.avatar_utilisateur_(id)).await
    }

    async fn avatar_utilisateur_(&self, id: &str) -> Resultat<Option<String>> {
        let client = self.client_actif().await?;
        Ok(client.account().fetch_user_profile_of(&utilisateur(id)?).await.ok().and_then(|p| {
            p.get("avatar_url").and_then(|v| v.as_str().and_then(|u| self.medias().url_avatar(u)))
        }))
    }

    /// Devices of the account.
    pub async fn appareils(&self) -> Resultat<Vec<Appareil>> {
        Box::pin(self.appareils_()).await
    }

    async fn appareils_(&self) -> Resultat<Vec<Appareil>> {
        let client = self.client_actif().await?;
        let reponse = client.devices().await.map_err(matrix_sdk::Error::from)?;
        Ok(reponse
            .devices
            .into_iter()
            .map(|d| Appareil {
                device_id: d.device_id.to_string(),
                display_name: d.display_name,
                last_seen_ts: d.last_seen_ts.map(|t| u64::from(t.0)),
                last_seen_ip: d.last_seen_ip,
            })
            .collect())
    }

    // ── Membres ──────────────────────────────────────────────────────────────

    /// Invitation; the history of the keys is shared with the invited person
    /// (MSC4268).
    pub async fn inviter(&self, salon: &str, id: &str) -> Resultat<()> {
        Box::pin(self.inviter_(salon, id)).await
    }

    async fn inviter_(&self, salon: &str, id: &str) -> Resultat<()> {
        let id = utilisateur(id)?;
        let salon = self.salon(salon).await?;
        inviter_membre(&salon, &id).await
    }

    pub async fn expulser(&self, salon: &str, id: &str, raison: Option<&str>) -> Resultat<()> {
        Box::pin(self.expulser_(salon, id, raison)).await
    }

    async fn expulser_(&self, salon: &str, id: &str, raison: Option<&str>) -> Resultat<()> {
        let id = utilisateur(id)?;
        let salon = self.salon(salon).await?;
        Box::pin(salon.kick_user(&id, raison)).await?;
        Ok(())
    }

    pub async fn bannir(&self, salon: &str, id: &str, raison: Option<&str>) -> Resultat<()> {
        Box::pin(self.bannir_(salon, id, raison)).await
    }

    async fn bannir_(&self, salon: &str, id: &str, raison: Option<&str>) -> Resultat<()> {
        let id = utilisateur(id)?;
        let salon = self.salon(salon).await?;
        Box::pin(salon.ban_user(&id, raison)).await?;
        Ok(())
    }

    pub async fn debannir(&self, salon: &str, id: &str) -> Resultat<()> {
        let id = utilisateur(id)?;
        let salon = self.salon(salon).await?;
        Box::pin(salon.unban_user(&id, None)).await?;
        Ok(())
    }

    /// Power level of a member.
    pub async fn changer_niveau(&self, salon: &str, id: &str, niveau: i64) -> Resultat<()> {
        Box::pin(self.changer_niveau_(salon, id, niveau)).await
    }

    async fn changer_niveau_(&self, salon: &str, id: &str, niveau: i64) -> Resultat<()> {
        let id = utilisateur(id)?;
        let niveau = Int::new(niveau).ok_or_else(|| Erreur::Autre(format!("niveau invalide : {niveau}")))?;
        let salon = self.salon(salon).await?;
        Box::pin(salon.update_power_levels(vec![(&id, niveau)])).await?;
        Ok(())
    }

    // ── Salons ───────────────────────────────────────────────────────────────

    pub async fn rejoindre(&self, salon: &str) -> Resultat<()> {
        Box::pin(self.rejoindre_(salon)).await
    }

    async fn rejoindre_(&self, salon: &str) -> Resultat<()> {
        let client = self.client_actif().await?;
        let id = RoomId::parse(salon).map_err(|e| Erreur::Autre(e.to_string()))?;
        Box::pin(client.join_room_by_id(&id)).await?;
        Ok(())
    }

    pub async fn quitter(&self, salon: &str) -> Resultat<()> {
        Box::pin(self.quitter_(salon)).await
    }

    async fn quitter_(&self, salon: &str) -> Resultat<()> {
        let salon = self.salon(salon).await?;
        Box::pin(salon.leave()).await?;
        Ok(())
    }

    pub async fn renommer_salon(&self, salon: &str, nom: &str) -> Resultat<()> {
        Box::pin(self.renommer_salon_(salon, nom)).await
    }

    async fn renommer_salon_(&self, salon: &str, nom: &str) -> Resultat<()> {
        let salon = self.salon(salon).await?;
        Box::pin(salon.set_name(nom.to_owned())).await?;
        Ok(())
    }

    pub async fn changer_sujet(&self, salon: &str, sujet: &str) -> Resultat<()> {
        Box::pin(self.changer_sujet_(salon, sujet)).await
    }

    async fn changer_sujet_(&self, salon: &str, sujet: &str) -> Resultat<()> {
        let salon = self.salon(salon).await?;
        Box::pin(salon.set_room_topic(sujet)).await?;
        Ok(())
    }

    /// Avatar of the room: uploaded, then `m.room.avatar`.
    pub async fn changer_avatar_salon(&self, salon: &str, octets: Vec<u8>, mime: &str) -> Resultat<()> {
        Box::pin(self.changer_avatar_salon_(salon, octets, mime)).await
    }

    async fn changer_avatar_salon_(&self, salon: &str, octets: Vec<u8>, mime: &str) -> Resultat<()> {
        let salon = self.salon(salon).await?;
        let type_: mime::Mime = mime.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let reponse = Box::pin(salon.client().media().upload(&type_, octets, None).into_future()).await?;
        Box::pin(salon.send_state_event_raw("m.room.avatar", "", json!({ "url": reponse.content_uri })).into_future()).await?;
        Ok(())
    }

    /// Join rule; a room that BECOMES public is opened to all the accounts of
    /// the server, as when it is created.
    pub async fn changer_regle_acces(&self, salon: &str, publique: bool) -> Resultat<()> {
        Box::pin(self.changer_regle_acces_(salon, publique)).await
    }

    async fn changer_regle_acces_(&self, salon: &str, publique: bool) -> Resultat<()> {
        let id = salon.to_owned();
        let salon = self.salon(salon).await?;
        let devient_publique = publique && salon.join_rule() != Some(JoinRule::Public);
        let regle = if publique { "public" } else { "invite" };
        Box::pin(salon.send_state_event_raw("m.room.join_rules", "", json!({ "join_rule": regle })).into_future()).await?;
        if devient_publique {
            Box::pin(self.ouvrir_a_tous(&id)).await;
        }
        Ok(())
    }

    /// Canonical address of the room (`m.room.canonical_alias`), with its
    /// directory entry: `PUT /directory/room/{alias}`, then the state. `None`
    /// removes both; an alias already missing is not an error.
    pub async fn publier_alias_salon(&self, salon: &str, alias: Option<&str>) -> Resultat<()> {
        Box::pin(self.publier_alias_salon_(salon, alias)).await
    }

    async fn publier_alias_salon_(&self, salon: &str, alias: Option<&str>) -> Resultat<()> {
        let client = self.client_actif().await?;
        let room_id = RoomId::parse(salon).map_err(|e| Erreur::Autre(e.to_string()))?;
        match alias {
            Some(alias) => {
                let alias_id =
                    RoomAliasId::parse(alias).map_err(|e| Erreur::Autre(e.to_string()))?;
                client
                    .create_room_alias(&alias_id, &room_id)
                    .await
                    .map_err(matrix_sdk::Error::from)?;
                let salon = self.salon(salon).await?;
                Box::pin(salon.send_state_event_raw(
                    "m.room.canonical_alias",
                    "",
                    json!({ "alias": alias }),
                ).into_future())
                .await?;
            }
            None => {
                let actuel = self
                    .etats(salon, "m.room.canonical_alias")
                    .await?
                    .into_iter()
                    .find(|etat| etat.state_key.is_empty())
                    .and_then(|etat| etat.content["alias"].as_str().map(str::to_owned));
                if let Some(actuel) = actuel {
                    if let Ok(alias_id) = RoomAliasId::parse(&actuel) {
                        if let Err(error) = client.remove_room_alias(&alias_id).await {
                            if !error.to_string().contains("M_NOT_FOUND") {
                                return Err(matrix_sdk::Error::from(error).into());
                            }
                        }
                    }
                }
                let salon = self.salon(salon).await?;
                Box::pin(salon.send_state_event_raw("m.room.canonical_alias", "", json!({})).into_future())
                    .await?;
            }
        }
        Ok(())
    }

    /// Creates a room; when public, it is opened to all the accounts of the
    /// server.
    pub async fn creer_salon(&self, nom: &str, vocal: bool, publique: bool, chiffre: bool) -> Resultat<String> {
        Box::pin(self.creer_salon_dans(nom, vocal, publique, chiffre, None, false)).await
    }

    pub async fn creer_salon_dans(&self, nom: &str, vocal: bool, publique: bool, chiffre: bool, espace: Option<&str>, bibliotheque: bool) -> Resultat<String> {
        let client = self.client_actif().await?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_string();
        // Server administrators are administrators of the room from its
        // creation: atomic, unlike a later change.
        let mut utilisateurs = serde_json::Map::new();
        utilisateurs.insert(moi, 100.into());
        if let Some(espace) = espace {
            self.verifier_gestion_espace(espace).await?;
            for membre in self.details_salon(espace).await?.membres {
                if membre.power_level >= 50 { utilisateurs.insert(membre.user_id, membre.power_level.min(100).into()); }
            }
        } else {
            for admin in self.admins_serveur().await.unwrap_or_default() { utilisateurs.insert(admin, 100.into()); }
        }
        let mut etat = vec![
            json!({ "type": "m.room.join_rules", "state_key": "", "content": { "join_rule": if publique && espace.is_some() { "restricted" } else if publique { "public" } else { "invite" }, "allow": espace.filter(|_| publique).map(|id| vec![json!({"type":"m.room_membership", "room_id":id})]).unwrap_or_default() } }),
            json!({ "type": "m.room.history_visibility", "state_key": "", "content": { "history_visibility": "shared" } }),
        ];
        if bibliotheque {
            etat.push(json!({ "type": "m.room.type", "state_key": "", "content": { "type": "com.sion.board" } }));
        }
        if let Some(espace) = espace {
            let via = client.user_id().ok_or(Erreur::PasDeSession)?.server_name().to_string();
            etat.push(json!({"type":"m.space.parent", "state_key":espace, "content":{"via":[via],"canonical":true}}));
        }
        if vocal {
            etat.push(json!({ "type": "m.room.type", "state_key": "", "content": { "type": "m.voice_channel" } }));
            etat.push(json!({ "type": "m.room.topic", "state_key": "", "content": { "topic": "voice" } }));
        }
        if chiffre {
            etat.insert(0, json!({ "type": "m.room.encryption", "state_key": "", "content": { "algorithm": "m.megolm.v1.aes-sha2" } }));
        }
        let mut requete = CreerSalon::new();
        requete.name = Some(nom.to_owned());
        requete.preset = Some(if publique { RoomPreset::PublicChat } else { RoomPreset::PrivateChat });
        requete.initial_state = etat.into_iter().map(brut).collect::<Resultat<_>>()?;
        requete.power_level_content_override = Some(brut(json!({
            "users": utilisateurs, "events_default": if bibliotheque { 50 } else { 0 },
            "state_default": 50, "invite": 50,
            "events": { "org.matrix.msc3401.call.member": 0, EVENEMENT_VERSION: 0, "com.sion.call.left": 0 },
        }))?);
        let salon = Box::pin(client.create_room(requete)).await?;
        let id = salon.room_id().to_string();
        // The interface links the space before inviting its members.
        if publique && espace.is_none() { Box::pin(self.ouvrir_a_tous(&id)).await; }
        Ok(id)
    }

    /// Pure request that creates a transcript session room. `creation_content`
    /// goes as raw JSON: the typed `CreationContent` would lose the
    /// non-standard key `com.sion.transcript`.
    pub(crate) fn requete_salon_transcription(
        parent: &str,
        session: &str,
        started_by: &str,
        started_at: i64,
    ) -> Resultat<CreerSalon> {
        let mut requete = CreerSalon::new();
        requete.name = Some(nom_salon_transcription(started_at));
        requete.topic = Some("Session de transcription d'un appel vocal".into());
        requete.preset = Some(RoomPreset::PrivateChat);
        requete.visibility = Visibility::Private;
        requete.creation_content = Some(brut(json!({
            "type": "com.sion.transcript",
            "com.sion.transcript": {
                "v": 1, "parent": parent, "session": session,
                "started_by": started_by, "started_at": started_at
            }
        }))?);
        let etat = vec![
            json!({ "type": "m.room.encryption", "state_key": "", "content": { "algorithm": "m.megolm.v1.aes-sha2" } }),
            json!({ "type": "m.room.history_visibility", "state_key": "", "content": { "history_visibility": "joined" } }),
            json!({ "type": "m.room.join_rules", "state_key": "", "content": { "join_rule": "invite" } }),
            json!({ "type": "m.room.guest_access", "state_key": "", "content": { "guest_access": "forbidden" } }),
            json!({ "type": "com.sion.transcript.parent", "state_key": "", "content": { "parent": parent, "session": session, "v": 1 } }),
        ];
        requete.initial_state = etat.into_iter().map(brut).collect::<Resultat<_>>()?;
        // The override replaces the `events` object instead of merging it
        // (Continuwuity 26.9.1): the 100 of the sensitive states are explicit.
        requete.power_level_content_override = Some(brut(json!({
            "users": { started_by: 100 },
            "users_default": 0, "events_default": 0, "state_default": 50,
            "invite": 0, "kick": 50, "ban": 50, "redact": 50,
            "events": {
                "com.sion.transcript": 0,
                "com.sion.transcript.summary": 0,
                "com.sion.transcript.session": 0,
                "com.sion.transcript.parent": 100,
                "m.room.encryption": 100,
                "m.room.history_visibility": 100,
                "m.room.join_rules": 100,
                "m.room.guest_access": 100,
                "m.room.power_levels": 100,
                "m.room.server_acl": 100,
                "m.room.tombstone": 100,
                "m.room.canonical_alias": 100
            }
        }))?);
        Ok(requete)
    }

    /// Creates the session room linked to `parent`, waits until it is
    /// encrypted, then sets the push rule `dont_notify`. No transcribed text
    /// goes into `name`, `topic` or `creation_content`.
    pub async fn creer_salon_transcription(
        &self,
        parent: &str,
        session: &str,
        started_at: i64,
    ) -> Resultat<String> {
        let client = self.client_actif().await?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_string();
        let requete =
            Self::requete_salon_transcription(parent, session, &moi, started_at)?;
        let salon = Box::pin(client.create_room(requete)).await?;
        let id = salon.room_id().to_string();
        // No segment may be sent before the encryption is visible: the first
        // ones would go in clear in a room believed to be encrypted.
        let mut chiffre = false;
        for _ in 0..50 {
            if Box::pin(salon.latest_encryption_state())
                .await
                .map(|etat| etat.is_encrypted())
                .unwrap_or(false)
            {
                chiffre = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if !chiffre {
            return Err(Erreur::Autre(
                "salon de transcription non chiffré après création".into(),
            ));
        }
        if let Err(error) = self
            .definir_regle_push(
                "global",
                "room",
                &id,
                json!({ "actions": ["dont_notify"] }),
            )
            .await
        {
            log::warn!("[Sion][matrix] règle push du salon de transcription non posée : {error}");
        }
        Ok(id)
    }

    /// True when the current account is an effective member (`join`) of the
    /// room.
    pub async fn est_membre(&self, salon: &str) -> Resultat<bool> {
        Ok(self.salon(salon).await?.state() == matrix_sdk::RoomState::Joined)
    }

    /// Direct room with an account: reuses an existing one (m.direct, else any
    /// room shaped like one), inviting the other person again when they had
    /// left; otherwise creates one.
    pub async fn mp_avec(&self, id: &str) -> Resultat<String> {
        Box::pin(self.mp_avec_(id)).await
    }

    async fn mp_avec_(&self, id: &str) -> Resultat<String> {
        let cible = utilisateur(id)?;
        let client = self.client_actif().await?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_owned();

        // 1. m.direct
        for salon in client.get_dm_rooms(&cible) {
            if salon.state() == matrix_sdk::RoomState::Joined {
                return self.reutiliser_mp(&salon, &cible).await;
            }
        }
        // 2. Any joined room that holds them and has only the two of us alive.
        for salon in client.joined_rooms() {
            let tous = salon.members_no_sync(RoomMemberships::all()).await.unwrap_or_default();
            if !tous.iter().any(|m| m.user_id() == cible) {
                continue;
            }
            let vivants: Vec<_> = tous
                .iter()
                .filter(|m| matches!(m.membership(), MembershipState::Join | MembershipState::Invite))
                .collect();
            if vivants.len() > 2 {
                continue;
            }
            if vivants.iter().any(|m| m.user_id() != moi && m.user_id() != cible) {
                continue;
            }
            return self.reutiliser_mp(&salon, &cible).await;
        }
        // 3. New direct room (encryption not imposed).
        let mut requete = CreerSalon::new();
        requete.is_direct = true;
        requete.invite = vec![cible.clone()];
        requete.preset = Some(RoomPreset::TrustedPrivateChat);
        let salon = Box::pin(client.create_room(requete)).await?;
        if let Err(e) = Box::pin(salon.set_is_direct(true)).await {
            log::warn!("[Sion][matrix] m.direct non mis à jour : {e}");
        }
        Ok(salon.room_id().to_string())
    }

    async fn reutiliser_mp(&self, salon: &Room, cible: &UserId) -> Resultat<String> {
        let present = salon
            .get_member_no_sync(cible)
            .await
            .ok()
            .flatten()
            .is_some_and(|m| matches!(m.membership(), MembershipState::Join | MembershipState::Invite));
        if !present {
            if let Err(e) = inviter_membre(salon, cible).await {
                log::warn!("[Sion][matrix] réinvitation de {cible} impossible : {e}");
            }
        }
        if !salon.is_direct().await.unwrap_or(false) {
            if let Err(e) = Box::pin(salon.set_is_direct(true)).await {
                log::warn!("[Sion][matrix] m.direct non réparé : {e}");
            }
        }
        Ok(salon.room_id().to_string())
    }

    // --- Profile and account ---

    pub async fn changer_nom(&self, nom: &str) -> Resultat<()> {
        Box::pin(self.changer_nom_(nom)).await
    }

    async fn changer_nom_(&self, nom: &str) -> Resultat<()> {
        let client = self.client_actif().await?;
        Box::pin(client.account().set_display_name(Some(nom))).await?;
        Ok(())
    }

    /// Avatar of the account; returns its http URL.
    pub async fn changer_avatar(&self, octets: Vec<u8>, mime: &str) -> Resultat<Option<String>> {
        Box::pin(self.changer_avatar_(octets, mime)).await
    }

    async fn changer_avatar_(&self, octets: Vec<u8>, mime: &str) -> Resultat<Option<String>> {
        let client = self.client_actif().await?;
        let type_: mime::Mime = mime.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let mxc = Box::pin(client.account().upload_avatar(&type_, octets)).await?;
        Ok(self.medias().url_avatar(mxc.as_str()))
    }

    /// Password change, authenticated by the old one; resumes the UIA session
    /// when the server opens one.
    pub async fn changer_mot_de_passe(&self, ancien: &str, nouveau: &str) -> Resultat<()> {
        Box::pin(self.changer_mot_de_passe_(ancien, nouveau)).await
    }

    async fn changer_mot_de_passe_(&self, ancien: &str, nouveau: &str) -> Resultat<()> {
        if nouveau.chars().count() < crate::entree::LONGUEUR_MOT_DE_PASSE {
            return Err(Erreur::Autre("M_PASSWORD_TOO_SHORT mot de passe trop court".into()));
        }
        let client = self.client_actif().await?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_string();
        let premier = Box::pin(client.account().change_password(nouveau, Some(auth_mot_de_passe(&moi, ancien, None)?))).await;
        match premier {
            Ok(_) => Ok(()),
            Err(e) => {
                let Some(session) = e.as_uiaa_response().and_then(|i| i.session.clone()) else { return Err(e.into()) };
                let auth = auth_mot_de_passe(&moi, ancien, Some(&session))?;
                Box::pin(client.account().change_password(nouveau, Some(auth))).await?;
                Ok(())
            }
        }
    }

    /// Deletes a device of the account, with the password.
    pub async fn supprimer_appareil(&self, appareil: &str, mot_de_passe: &str) -> Resultat<()> {
        Box::pin(self.supprimer_appareil_(appareil, mot_de_passe)).await
    }

    async fn supprimer_appareil_(&self, appareil: &str, mot_de_passe: &str) -> Resultat<()> {
        let client = self.client_actif().await?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_string();
        let ids = [OwnedDeviceId::from(appareil)];
        let session = match Box::pin(client.delete_devices(&ids, None)).await {
            Ok(_) => return Ok(()),
            Err(e) => e.as_uiaa_response().and_then(|i| i.session.clone()),
        };
        let auth = auth_mot_de_passe(&moi, mot_de_passe, session.as_deref())?;
        Box::pin(client.delete_devices(&ids, Some(auth))).await.map_err(matrix_sdk::Error::from)?;
        Ok(())
    }

    /// Is the account suspended?
    pub async fn est_suspendu(&self) -> Resultat<bool> {
        Box::pin(self.est_suspendu_()).await
    }

    /// Since Continuwuity 26.11, a suspended account can change its name, so
    /// rewriting the name proves nothing. Joining is refused before any other
    /// check (`M_USER_SUSPENDED`): the probe targets a room address of this
    /// server that does not exist, and changes nothing when the account is
    /// approved (`M_NOT_FOUND`).
    async fn est_suspendu_(&self) -> Resultat<bool> {
        let client = self.client_actif().await?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_owned();
        let sonde = adresse_sonde(moi.server_name().as_str())?;
        let chemin = format!("/_matrix/client/v3/join/{}", encoder_segment(&sonde));
        let base = client.homeserver().to_string();
        let r = http_session(&client, "POST", &format!("{}{chemin}", base.trim_end_matches('/')), Some(&json!({}))).await?;
        Ok(r.corps.get("errcode").and_then(Value::as_str) == Some("M_USER_SUSPENDED"))
    }

    // --- Server administration ---

    /// Administration proxy: the Continuwuity API and the MSC4323 suspension,
    /// authenticated by the token, which stays here.
    pub async fn requete_admin(&self, methode: &str, chemin: &str, corps: Option<Value>, authentifiee: bool) -> Resultat<ReponseServeur> {
        Box::pin(self.requete_admin_(methode, chemin, corps, authentifiee)).await
    }

    async fn requete_admin_(&self, methode: &str, chemin: &str, corps: Option<Value>, authentifiee: bool) -> Resultat<ReponseServeur> {
        if !administration::chemin_admin_autorise(chemin) {
            return Err(Erreur::Autre(format!("chemin refusé par le mandataire : {chemin}")));
        }
        let client = self.client_actif().await?;
        let base = client.homeserver().to_string();
        let url = format!("{}{chemin}", base.trim_end_matches('/'));
        if authentifiee {
            http_session(&client, methode, &url, corps.as_ref()).await
        } else {
            http(methode, &url, None, corps.as_ref()).await
        }
    }

    /// Administration room.
    pub async fn salon_admin(&self) -> Resultat<Option<String>> {
        Box::pin(self.salon_admin_()).await
    }

    async fn salon_admin_(&self) -> Resultat<Option<String>> {
        let client = self.client_actif().await?;
        let serveur = client.user_id().ok_or(Erreur::PasDeSession)?.server_name().to_string();
        let liste = candidats(&client).await;
        Ok(administration::salon_admin(&vue(&liste), &serveur).map(str::to_owned))
    }

    /// Brings an account of this server into a room through the bot
    /// (`force-join-room`). Since Continuwuity 26.11 the bot follows the rules
    /// of the room: one that is not public first asks for an invitation, sent
    /// here. The answer of the bot is a text in which a refusal looks like a
    /// success: the membership is read again from the server.
    pub async fn forcer_entree(&self, cible: &str, salon: &str) -> Resultat<()> {
        Box::pin(self.forcer_entree_(cible, salon)).await
    }

    async fn forcer_entree_(&self, cible: &str, salon: &str) -> Resultat<()> {
        let id = utilisateur(cible)?;
        let room = self.salon(salon).await?;
        let avant = presence_serveur(&room, &id).await;
        if avant == Some(MembershipState::Join) {
            return Ok(());
        }
        if room.join_rule() != Some(JoinRule::Public) && avant != Some(MembershipState::Invite) {
            if let Err(e) = inviter_membre(&room, &id).await {
                log::warn!("[Sion][admin] invitation de {cible} dans {salon} impossible : {e}");
            }
        }
        let reponse = Box::pin(self.commande_admin(&format!("!admin users force-join-room {cible} {salon}"))).await?;
        match adhesion_serveur(&room, &id).await {
            Some(MembershipState::Join) => Ok(()),
            _ => Err(Erreur::Autre(refus_robot(&reponse))),
        }
    }

    /// Tells an account it has just been approved, like a poke: a message in
    /// its private conversation with the administrator. It is added there
    /// directly, since the server pushes nothing to the phone for a plain
    /// invitation.
    pub async fn annoncer_validation(&self, cible: &str, texte: &str) -> Resultat<()> {
        Box::pin(self.annoncer_validation_(cible, texte)).await
    }

    async fn annoncer_validation_(&self, cible: &str, texte: &str) -> Resultat<()> {
        let mp = self.mp_avec(cible).await?;
        self.forcer_entree(cible, &mp).await?;
        let salon = self.salon(&mp).await?;
        Box::pin(salon.send_raw("m.room.message", crate::envoi::validation(texte)).into_future()).await?;
        Ok(())
    }

    /// Command to the administration bot: sent in the administration room, its
    /// answer is awaited in the thread.
    pub async fn commande_admin(&self, commande: &str) -> Resultat<String> {
        Box::pin(self.commande_admin_(commande)).await
    }

    async fn commande_admin_(&self, commande: &str) -> Resultat<String> {
        let _une_a_la_fois = COMMANDES_ADMIN.lock().await;
        let client = self.client_actif().await?;
        let serveur = client.user_id().ok_or(Erreur::PasDeSession)?.server_name().to_string();
        let id = self.salon_admin().await?.ok_or_else(|| Erreur::Autre("Admin room not found".into()))?;
        let salon = self.salon(&id).await?;
        let robot = administration::robot(&serveur);
        let (cache, _poignees) = crate::fil::cache_du_salon(&salon).await?;
        let (_, mut abonnement) = cache.subscribe().await.map_err(|e| Erreur::Autre(e.to_string()))?;
        // Anchor: last event of the thread before sending. Only what arrives
        // afterwards can be the answer to this command.
        let ancre = cache.events().await.unwrap_or_default().iter().rev().find_map(|ev| {
            serde_json::from_str::<Value>(ev.raw().json().get())
                .ok()
                .and_then(|json| json.get("event_id").and_then(Value::as_str).map(str::to_owned))
        });
        let envoi = maintenant_ms();
        Box::pin(salon.send_raw("m.room.message", json!({ "msgtype": "m.text", "body": commande })).into_future()).await?;
        let reponse = async {
            loop {
                let evenements: Vec<Value> = cache
                    .events()
                    .await
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|ev| serde_json::from_str::<Value>(ev.raw().json().get()).ok())
                    .collect();
                if let Some(texte) = reponse_robot(&evenements, ancre.as_deref(), &robot, envoi) {
                    return Some(texte);
                }
                match abonnement.recv().await {
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return None,
                }
            }
        };
        tokio::time::timeout(DELAI_COMMANDE, reponse)
            .await
            .ok()
            .flatten()
            .ok_or_else(|| Erreur::Autre("Admin command timeout".into()))
    }

    /// Human accounts of the server: through the bot (`list-users`), else
    /// through the shared rooms; without this account or the bots.
    pub(crate) async fn utilisateurs_du_serveur(&self, client: &Client) -> Vec<String> {
        let Some(moi) = client.user_id() else { return Vec::new() };
        let suffixe = format!(":{}", moi.server_name());
        let garder = |id: &str| id != moi.as_str() && id.ends_with(&suffixe) && !administration::est_robot(id, false);
        let mut ids: Vec<String> = match Box::pin(self.commande_admin("!admin users list-users")).await {
            Ok(reponse) => administration::liste_utilisateurs(&reponse),
            Err(e) => {
                log::warn!("[Sion][matrix] list-users impossible ({e}) : repli sur les salons partagés");
                let mut vus = Vec::new();
                for salon in client.joined_rooms() {
                    for m in salon.members_no_sync(RoomMemberships::JOIN).await.unwrap_or_default() {
                        vus.push(m.user_id().to_string());
                    }
                }
                vus
            }
        };
        ids.retain(|id| garder(id));
        ids.sort();
        ids.dedup();
        ids
    }

    /// Opens a public room to all the accounts of the server: forced addition
    /// by the bot, else invitation.
    async fn ouvrir_a_tous(&self, id: &str) {
        let Ok(client) = self.client_actif().await else { return };
        let Ok(salon) = self.salon(id).await else { return };
        let deja: Vec<String> = salon
            .members_no_sync(RoomMemberships::JOIN)
            .await
            .unwrap_or_default()
            .iter()
            .map(|m| m.user_id().to_string())
            .collect();
        let cibles: Vec<String> = self.utilisateurs_du_serveur(&client).await.into_iter().filter(|u| !deja.contains(u)).collect();
        let mut repli = false;
        let mut ajoutes = 0;
        for cible in &cibles {
            if !repli {
                match Box::pin(self.commande_admin(&format!("!admin users force-join-room {cible} {id}"))).await {
                    Ok(_) => {
                        ajoutes += 1;
                        continue;
                    }
                    Err(e) => {
                        repli = true;
                        log::warn!("[Sion][matrix] ajout forcé impossible ({e}) : repli sur l'invitation");
                    }
                }
            }
            if let Ok(u) = utilisateur(cible) {
                if let Err(e) = inviter_membre(&salon, &u).await {
                    log::warn!("[Sion][matrix] invitation de {cible} impossible : {e}");
                }
            }
        }
        log::info!("[Sion][matrix] salon ouvert à tous : {ajoutes} ajout(s) forcé(s) sur {}", cibles.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adhesion_lue_pour_le_bon_compte_seulement() {
        let ev = json!({ "state_key": "@lea:hs", "content": { "membership": "invite" } });
        assert_eq!(adhesion_dans(&ev, "@lea:hs"), Some(MembershipState::Invite));
        assert_eq!(adhesion_dans(&ev, "@leo:hs"), None);
        assert_eq!(adhesion_dans(&json!({ "state_key": "@lea:hs", "content": {} }), "@lea:hs"), None);
    }

    fn message(id: &str, expeditrice: &str, ts: i64, texte: &str) -> Value {
        json!({
            "type": "m.room.message", "event_id": id, "sender": expeditrice,
            "origin_server_ts": ts, "content": { "msgtype": "m.text", "body": texte }
        })
    }

    /// The bot answers in HTML: `formatted_body` decides, else `body`.
    fn reponse_html(id: &str, robot: &str, ts: i64, texte: &str) -> Value {
        json!({
            "type": "m.room.message", "event_id": id, "sender": robot,
            "origin_server_ts": ts,
            "content": { "msgtype": "m.text", "body": texte, "formatted_body": format!("<p>{texte}</p>") }
        })
    }

    /// Two commands close together: the answer of the first one (before the
    /// anchor) must never be taken for that of the second, whatever the order
    /// of the other events of the thread.
    #[test]
    fn la_reponse_du_robot_est_lue_apres_l_ancre_et_jamais_avant() {
        let robot = "@conduit:hs";
        let ancree = message("$cmd1", "@moi:hs", 1_000, "!admin server uptime");
        let reponse_uptime = reponse_html("$r1", robot, 1_100, "Uptime: 2 days");
        let commande = message("$ancre", "@autre:hs", 2_000, "bruit");
        let reponse_liste = reponse_html("$r2", robot, 2_100, "Found 1 local user account(s): @flammemob:hs");
        // Order 1: everything is already in the cache.
        assert_eq!(
            reponse_robot(
                &[ancree.clone(), reponse_uptime.clone(), commande.clone(), reponse_liste.clone()],
                Some("$ancre"),
                robot,
                2_000
            )
            .as_deref(),
            Some("<p>Found 1 local user account(s): @flammemob:hs</p>")
        );
        // Order 2: the answer of the previous command arrives after the anchor
        // (network latency) and still does not count.
        assert_eq!(
            reponse_robot(&[commande.clone(), reponse_liste.clone()], Some("$ancre"), robot, 2_000)
                .as_deref(),
            Some("<p>Found 1 local user account(s): @flammemob:hs</p>")
        );
        // Order 3: nothing after the anchor yet, even when an earlier answer is
        // very recent.
        assert_eq!(
            reponse_robot(&[reponse_uptime, commande.clone()], Some("$ancre"), robot, 2_000),
            None
        );
        // An empty answer does not hide the real one.
        let vide = reponse_html("$vide", robot, 2_050, "");
        assert_eq!(
            reponse_robot(&[commande, vide, reponse_liste], Some("$ancre"), robot, 2_000).as_deref(),
            Some("<p>Found 1 local user account(s): @flammemob:hs</p>")
        );
    }

    /// Anchor evicted from the cache: falls back to the time, never to a
    /// message older than the command.
    #[test]
    fn une_ancre_absente_replie_sur_l_horodatage_d_envoi() {
        let robot = "@conduit:hs";
        let ancienne = reponse_html("$ancienne", robot, 900, "Uptime: 1 day");
        let recente = reponse_html("$recente", robot, 1_500, "Token revoked successfully.");
        assert_eq!(
            reponse_robot(&[ancienne.clone(), recente.clone()], Some("$disparue"), robot, 1_400)
                .as_deref(),
            Some("<p>Token revoked successfully.</p>")
        );
        assert_eq!(
            reponse_robot(&[ancienne, recente], None, robot, 0).as_deref(),
            Some("<p>Uptime: 1 day</p>")
        );
    }

    #[test]
    fn les_profils_des_autres_membres_ne_relisent_pas_toute_l_administration() {
        let membre = |user: &str| serde_json::from_value::<matrix_sdk::ruma::events::AnySyncStateEvent>(json!({
            "type":"m.room.member","event_id":"$fixture","sender":"@a:hs","origin_server_ts":1,"state_key":user,"content":{"membership":"join"}
        })).unwrap();
        assert!(actualise_navigation_admin(&membre("@moi:hs"),"@moi:hs","@conduit:hs"));
        assert!(actualise_navigation_admin(&membre("@conduit:hs"),"@moi:hs","@conduit:hs"));
        assert!(!actualise_navigation_admin(&membre("@autre:hs"),"@moi:hs","@conduit:hs"));
        let niveaux = serde_json::from_value::<matrix_sdk::ruma::events::AnySyncStateEvent>(json!({
            "type":"m.room.power_levels","event_id":"$powers","sender":"@a:hs","origin_server_ts":1,"state_key":"","content":{"users":{"@moi:hs":100}}
        })).unwrap();
        assert!(actualise_navigation_admin(&niveaux,"@moi:hs","@conduit:hs"));
    }

    #[tokio::test]
    async fn annuaire_vide_sans_requete_et_recherche_authentifiee() {
        let dossier = tempfile::tempdir().unwrap();
        let coeur = CoeurMatrix::nouveau(dossier.path().into(), "Annuaire (test)", std::sync::Arc::new(crate::CoffreMemoire::default()));
        let vide = coeur.rechercher_utilisateurs("  ").await.unwrap();
        assert!(vide.utilisateurs.is_empty());
        assert!(!vide.limite);
        assert!(matches!(coeur.rechercher_utilisateurs("Alice").await, Err(Erreur::PasDeSession)));
        assert!(matches!(coeur.contacts_connus().await, Err(Erreur::PasDeSession)));
    }

    #[test]
    fn presence_matrix_sans_deduire_offline_des_absences() {
        let evenement = |id: &str, statut: &str| brut::<PresenceEvent>(json!({
            "type": "m.presence", "sender": id, "content": { "presence": statut }
        })).unwrap();
        let carte = presences_connues(vec![
            evenement("@a:hs", "online"), evenement("@b:hs", "unavailable"),
            evenement("@c:hs", "offline"), evenement("@d:hs", "inconnu"),
            brut(json!({ "type": "m.presence", "content": {} })).unwrap(),
        ]);
        assert_eq!(carte.get("@a:hs").map(String::as_str), Some("online"));
        assert_eq!(carte.get("@b:hs").map(String::as_str), Some("unavailable"));
        assert_eq!(carte.get("@c:hs").map(String::as_str), Some("offline"));
        assert!(!carte.contains_key("@d:hs"));
        assert!(!carte.contains_key("@absent:hs"));
        assert!(presences_connues(Vec::new()).is_empty());
    }

    #[test]
    fn le_nom_de_session_ne_contient_que_la_date() {
        assert_eq!(nom_salon_transcription(0), "Transcription — 01/01/1970 00:00");
        assert_eq!(
            nom_salon_transcription(1_763_812_320_000),
            "Transcription — 22/11/2025 11:52"
        );
    }

    #[test]
    fn la_requete_de_session_porte_le_type_et_tous_les_pouvoirs() {
        let requete = CoeurMatrix::requete_salon_transcription(
            "!vocal:hs",
            "s1",
            "@alice:hs",
            1_763_812_320_000,
        )
        .expect("requête");
        assert_eq!(requete.preset, Some(RoomPreset::PrivateChat));
        assert_eq!(requete.visibility, Visibility::Private);
        let raw = |valeur: &Raw<_>| -> Value {
            serde_json::from_str(valeur.json().get()).expect("json brut")
        };
        let creation = raw(
            requete
                .creation_content
                .as_ref()
                .expect("creation_content"),
        );
        assert_eq!(creation["type"], "com.sion.transcript");
        assert_eq!(
            creation["com.sion.transcript"],
            json!({
                "v": 1, "parent": "!vocal:hs", "session": "s1",
                "started_by": "@alice:hs", "started_at": 1_763_812_320_000i64
            })
        );
        let etats: Vec<Value> = requete
            .initial_state
            .iter()
            .map(|etat| serde_json::from_str(etat.json().get()).expect("état"))
            .collect();
        assert_eq!(etats.len(), 5, "{etats:?}");
        let par_type = |type_: &str| {
            etats
                .iter()
                .find(|etat| etat["type"] == type_)
                .unwrap_or_else(|| panic!("état {type_} absent : {etats:?}"))
        };
        assert_eq!(
            par_type("m.room.encryption")["content"]["algorithm"],
            "m.megolm.v1.aes-sha2"
        );
        assert_eq!(
            par_type("m.room.history_visibility")["content"]["history_visibility"],
            "joined"
        );
        assert_eq!(par_type("m.room.join_rules")["content"]["join_rule"], "invite");
        assert_eq!(
            par_type("m.room.guest_access")["content"]["guest_access"],
            "forbidden"
        );
        assert_eq!(
            par_type("com.sion.transcript.parent")["content"],
            json!({ "parent": "!vocal:hs", "session": "s1", "v": 1 })
        );
    }

    #[test]
    fn l_override_des_pouvoirs_explicite_les_etats_sensibles() {
        let requete = CoeurMatrix::requete_salon_transcription(
            "!vocal:hs",
            "s1",
            "@alice:hs",
            1_000,
        )
        .expect("requête");
        let pouvoirs: Value = serde_json::from_str(
            requete
                .power_level_content_override
                .as_ref()
                .expect("override")
                .json()
                .get(),
        )
        .expect("json brut");
        assert_eq!(pouvoirs["users"]["@alice:hs"], 100);
        assert_eq!(pouvoirs["users_default"], 0);
        assert_eq!(pouvoirs["events_default"], 0);
        assert_eq!(pouvoirs["state_default"], 50);
        assert_eq!(pouvoirs["invite"], 0);
        for type_ in [
            "m.room.encryption", "m.room.history_visibility", "m.room.join_rules",
            "m.room.guest_access", "m.room.power_levels", "m.room.server_acl",
            "m.room.tombstone", "m.room.canonical_alias", "com.sion.transcript.parent",
        ] {
            assert_eq!(pouvoirs["events"][type_], 100, "{type_}");
        }
        for type_ in [
            "com.sion.transcript", "com.sion.transcript.summary",
            "com.sion.transcript.session",
        ] {
            assert_eq!(pouvoirs["events"][type_], 0, "{type_}");
        }
        // No transcribed text may leak into the name or the topic.
        let nom = requete.name.as_deref().unwrap_or_default().to_lowercase();
        let sujet = requete.topic.as_deref().unwrap_or_default().to_lowercase();
        for interdit in ["segment", "bonjour", "salut"] {
            assert!(!nom.contains(interdit) && !sujet.contains(interdit));
        }
    }

    #[test]
    fn auth_par_mot_de_passe_au_format_du_protocole() {
        let a = auth_mot_de_passe("@a:hs", "secret", Some("s1")).unwrap();
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["type"], "m.login.password");
        assert_eq!(v["identifier"], json!({ "type": "m.id.user", "user": "@a:hs" }));
        assert_eq!(v["session"], "s1");
    }

    #[test]
    fn la_sonde_de_suspension_vise_une_adresse_encodee_de_ce_serveur() {
        let a = adresse_sonde("sionchat.fr").unwrap();
        let b = adresse_sonde("sionchat.fr").unwrap();
        assert!(a.starts_with("#sion-sonde-") && a.ends_with(":sionchat.fr"));
        assert_ne!(a, b, "jamais deux fois la même adresse");
        let segment = encoder_segment(&a);
        assert!(segment.starts_with("%23sion-sonde-"), "{segment}");
        assert!(!segment.contains('#') && !segment.contains('/'));
    }

    #[test]
    fn un_refus_du_robot_garde_sa_premiere_ligne_utile() {
        assert_eq!(
            refus_robot("\n```\nCommand failed with error:\nYou are not invited\n```"),
            "Command failed with error:"
        );
        assert_eq!(refus_robot("   "), "ajout refusé par le serveur");
        assert_eq!(refus_robot(&"x".repeat(500)).chars().count(), 240);
    }

}
