//! Membres, salons, profil, appareils et administration (tranche T4) :
//! l'équivalent de la partie « gestion » de `matrixService.ts`, de
//! `adminService.ts` (par un mandataire : le jeton d'accès ne quitte pas
//! Rust) et de `adminCommandService.ts`.
use std::collections::HashMap;
use std::future::IntoFuture;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState;
use matrix_sdk::ruma::api::client::room::create_room::v3::{Request as CreerSalon, RoomPreset};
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

/// Événement d'état de la version du client (`SION_VERSION_EVENT`).
const EVENEMENT_VERSION: &str = "com.sion.client_version";
/// Attente d'une réponse du robot d'administration (`sendAdminCommand`).
const DELAI_COMMANDE: Duration = Duration::from_secs(15);
/// Les commandes d'administration sont sérialisées : le robot ne met pas
/// d'identifiant de corrélation dans sa réponse, donc deux commandes
/// simultanées dans le même salon ne peuvent pas savoir laquelle est la leur.
/// Une seule à la fois, et chaque réponse est lue après l'ancre du fil.
static COMMANDES_ADMIN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Message du robot arrivé **après** `ancre`, l'identifiant du dernier
/// événement connu avant l'envoi. L'ancienne fenêtre de deux secondes laissait
/// une commande rapprochée (uptime puis mémoire, ou `list-users` en parallèle
/// des statistiques) lire la réponse de la précédente : un compte manquait
/// alors dans « Gérer les permissions » selon l'ordre d'arrivée.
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
        // Ancre évincée du cache : repli sur l'horodatage d'envoi, jamais sur
        // un message antérieur à la commande.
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
        // Une enveloppe HTML vide (<p></p>) n'est pas une réponse : elle ne
        // doit pas masquer le message suivant du robot.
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

/// Un membre rejoint (`getRoomMembers`), avec son niveau (`getMemberPowerLevel`).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MembreSalon {
    pub user_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub power_level: i64,
    /// État de présence Matrix ; aucune valeur si le serveur n'en fournit pas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presence: Option<String>,
}

/// Profil proposé par l'annuaire du serveur, sans information de session.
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

/// Ce que l'interface lit d'un salon pour ses écrans de gestion.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetailsSalon {
    pub membres: Vec<MembreSalon>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adhesions: Option<Vec<crate::fonctions_sion::EtatSalon>>,
    /// Mon niveau (`getUserPowerLevel`) ; `i64::MAX` = infini (créateur).
    pub moi: i64,
    /// Niveau requis pour l'état (`getStatePowerLevel`, 50 par défaut).
    pub niveau_etat: i64,
    /// Niveau requis pour inviter (`getInvitePowerLevel`, 0 par défaut).
    pub niveau_invitation: i64,
    /// Niveau requis pour supprimer le message d'un autre membre.
    pub niveau_suppression: i64,
    /// Puis-je écrire (`canSendMessage`) ?
    pub peut_ecrire: bool,
    /// « public », « invite »…
    pub regle_acces: Option<String>,
    /// Algorithme de `m.room.encryption` ; `None` si le salon n'est pas chiffré.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encryption: Option<String>,
}

/// Un appareil du compte, au format de l'API (`getDevices`).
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

/// Réponse brute du mandataire d'administration.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ReponseServeur {
    pub status: u16,
    pub corps: Value,
}

/// Étapes d'inscription annoncées par le serveur (`getRegistrationFlows`).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EtapesInscription {
    pub flows: Value,
    pub params: Value,
    pub session: String,
    pub disabled: bool,
}

/// Ce que l'écran de connexion montre d'un serveur avant tout compte :
/// joignable ou non, son logiciel s'il le publie, et ses étapes
/// d'inscription.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SondeServeur {
    pub joignable: bool,
    /// « Continuwuity 0.5.0 », lu sur la version de fédération.
    pub logiciel: Option<String>,
    pub etapes: EtapesInscription,
}

/// Niveau d'un utilisateur ; l'infini (créateur, salon v12) devient
/// `i64::MAX`, que la façade rend en `Infinity` comme le JS.
fn en_nombre(niveau: UserPowerLevel) -> i64 {
    match niveau {
        UserPowerLevel::Int(n) => n.into(),
        _ => i64::MAX,
    }
}

/// Niveaux d'un salon lus sur le serveur (`/state/m.room.power_levels`) et
/// non dans le magasin : un rôle changé à l'instant n'y entre qu'au /sync
/// suivant, et la relecture qui suit le geste montrait l'ancien rôle jusqu'à
/// « Actualiser ». Repli sur le magasin si le serveur ne répond pas.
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

/// Adhésion d'un compte lue auprès du serveur (`None` : jamais venu, ou
/// serveur muet), pas dans le magasin que /sync n'a peut-être pas encore mis
/// à jour.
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

/// Première ligne utile d'une réponse du robot, pour dire pourquoi un ajout
/// a échoué.
fn refus_robot(reponse: &str) -> String {
    let ligne = reponse
        .lines()
        .map(|l| l.trim().trim_matches('`').trim())
        .find(|l| !l.is_empty())
        .unwrap_or("ajout refusé par le serveur");
    ligne.chars().take(240).collect()
}

/// Adresse de salon qui ne peut pas exister (`#sion-sonde-<aléa>:serveur`).
fn adresse_sonde(serveur: &str) -> Resultat<String> {
    let mut alea = [0u8; 12];
    getrandom::fill(&mut alea).map_err(|e| Erreur::Autre(format!("aléa indisponible : {e}")))?;
    let suffixe: String = alea.iter().map(|o| format!("{o:02x}")).collect();
    Ok(format!("#sion-sonde-{suffixe}:{serveur}"))
}

/// Segment de chemin d'URL : `#`, `:` et le reste encodés.
fn encoder_segment(segment: &str) -> String {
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

/// Contenu d'un événement d'état, en JSON.
async fn contenu_etat(salon: &Room, type_: StateEventType) -> Option<Value> {
    let brut = salon.get_state_event(type_, "").await.ok().flatten()?;
    let json = match brut {
        RawAnySyncOrStrippedState::Sync(e) => e.json().get().to_owned(),
        RawAnySyncOrStrippedState::Stripped(e) => e.json().get().to_owned(),
    };
    serde_json::from_str::<Value>(&json).ok()?.get("content").cloned()
}

/// Authentification par mot de passe pour une requête UIA, au format du
/// protocole (celui qu'envoie le JS).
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

/// Requête HTTP brute (inscription, mandataire) : JSON en entrée, statut et
/// JSON (ou `null`) en sortie.
pub(crate) async fn http(methode: &str, url: &str, jeton: Option<&str>, corps: Option<&Value>) -> Resultat<ReponseServeur> {
    let methode = matrix_sdk::reqwest::Method::from_bytes(methode.as_bytes()).map_err(|e| Erreur::Autre(e.to_string()))?;
    let mut requete = matrix_sdk::reqwest::Client::new().request(methode, url).header("Content-Type", "application/json");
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

/// Une erreur et ses causes : « error sending request » seul ne dit pas si
/// c'est le DNS, la connexion ou le TLS.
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

/// URL du serveur, découverte comme à la connexion (`.well-known`).
async fn adresse_serveur(serveur: &str) -> Resultat<String> {
    let client = Client::builder().server_name_or_homeserver_url(serveur).build().await?;
    Ok(client.homeserver().to_string().trim_end_matches('/').to_owned())
}

/// Salons rejoints, décrits pour la reconnaissance du salon d'administration.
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

/// Navigation d'administration, distincte des droits d'un espace/salon.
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

/// Date civile UTC depuis un nombre de jours Unix (algorithme de Hinnant).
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

/// Nom d'un salon de session : date UTC seulement, jamais de texte transcrit.
pub(crate) fn nom_salon_transcription(started_at: i64) -> String {
    let seconds = started_at.div_euclid(1_000);
    let (year, month, day) = jour_civil(seconds.div_euclid(86_400));
    let hours = seconds.rem_euclid(86_400) / 3_600;
    let minutes = seconds.rem_euclid(3_600) / 60;
    format!("Transcription — {day:02}/{month:02}/{year} {hours:02}:{minutes:02}")
}

impl CoeurMatrix {
    /// État initial puis événements pertinents, sans lecture des membres à
    /// chaque message, variation vocale ou rendu. Abonnement libéré à la fermeture.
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

/// Aucun statut implicite pour un événement absent, invalide ou inconnu.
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

// Chaque méthode publique rend un futur en boîte (voir `recursion_limit`
// dans lib.rs) ; le travail est dans sa jumelle suffixée `_`.
impl CoeurMatrix {
    async fn client_actif(&self) -> Resultat<Client> {
        self.client().await.ok_or(Erreur::PasDeSession)
    }

    // ── Lecture ──────────────────────────────────────────────────────────────

    /// Recherche par pseudo dans l'annuaire Matrix. Le jeton reste dans le cœur.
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

    /// Personnes déjà côtoyées, à proposer avant toute recherche : les
    /// correspondants de MP d'abord, puis les membres des salons et Espaces
    /// rejoints, les plus souvent croisés en tête. Lu dans le cache local.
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
            // Une grande salle publique ne fait pas des contacts, ni un
            // salon de transcription (soi et le robot).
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

    /// Membres et niveaux d'un salon, pour les écrans de gestion.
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
        // Salon rejoint dont la création n'est pas encore synchronisée : un
        // Espace tout juste créé, que « Gérer l'Espace » ouvre aussitôt.
        if salon.state() == matrix_sdk::RoomState::Joined
            && salon.creators().is_none()
            && !crate::espaces::etat_initial_recu(&salon, Duration::from_secs(15)).await?
        {
            return Err(Erreur::Autre("Ce salon est créé mais sa synchronisation tarde ; réessayez dans quelques instants".into()));
        }
        let client = salon.client();
        let moi = client.user_id().map(|u| u.to_string()).unwrap_or_default();
        let niveaux = administration::niveaux(contenu_etat(&salon, StateEventType::RoomPowerLevels).await.as_ref());
        // Niveau calculé par matrix-sdk : il connaît les créateurs d'un salon
        // en version 12, de niveau infini (le JS donne `Infinity`).
        let calcul = salon.power_levels().await.ok();
        let niveau = |id: &str| match (&calcul, UserId::parse(id)) {
            (Some(p), Ok(uid)) => en_nombre(p.for_user(&uid)),
            _ => niveaux.utilisateurs.get(id).copied().unwrap_or(niveaux.par_defaut),
        };
        let tous = salon.members_no_sync(RoomMemberships::all()).await?;
        let ids: Vec<_> = tous.iter().filter(|m| m.membership() == &MembershipState::Join)
            .map(|m| m.user_id().to_owned()).collect();
        // Lecture du magasin local alimenté par /sync : aucune requête par membre.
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

    /// Administrateurs du serveur (`getServerAdminUserIds`).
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

    /// Nom d'affichage d'un utilisateur (`fetchDisplayName`).
    pub async fn nom_utilisateur(&self, id: &str) -> Resultat<Option<String>> {
        Box::pin(self.nom_utilisateur_(id)).await
    }

    async fn nom_utilisateur_(&self, id: &str) -> Resultat<Option<String>> {
        let client = self.client_actif().await?;
        Ok(client.account().fetch_user_profile_of(&utilisateur(id)?).await.ok().and_then(|p| {
            p.get("displayname").and_then(|v| v.as_str().map(str::to_owned))
        }))
    }

    /// Avatar d'un utilisateur, en URL http (`getAvatarUrl`).
    pub async fn avatar_utilisateur(&self, id: &str) -> Resultat<Option<String>> {
        Box::pin(self.avatar_utilisateur_(id)).await
    }

    async fn avatar_utilisateur_(&self, id: &str) -> Resultat<Option<String>> {
        let client = self.client_actif().await?;
        Ok(client.account().fetch_user_profile_of(&utilisateur(id)?).await.ok().and_then(|p| {
            p.get("avatar_url").and_then(|v| v.as_str().and_then(|u| self.medias().url_avatar(u)))
        }))
    }

    /// Appareils du compte (`getDevices`).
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

    /// Invitation (`inviteUser`) ; l'historique des clés est partagé avec
    /// l'invité (MSC4268), comme `shareHistoricKeys`.
    pub async fn inviter(&self, salon: &str, id: &str) -> Resultat<()> {
        Box::pin(self.inviter_(salon, id)).await
    }

    async fn inviter_(&self, salon: &str, id: &str) -> Resultat<()> {
        let id = utilisateur(id)?;
        let salon = self.salon(salon).await?;
        Box::pin(salon.invite_user_by_id(&id)).await?;
        Ok(())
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

    /// Niveau d'un membre (`setUserPowerLevel`).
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

    /// Avatar du salon (`setRoomAvatar`) : téléversé, puis `m.room.avatar`.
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

    /// Règle d'accès (`setRoomJoinRule`) ; un salon qui DEVIENT public est
    /// ouvert à tous les utilisateurs du serveur, comme à sa création.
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

    /// Adresse canonique du salon (`m.room.canonical_alias`), avec son entrée
    /// d'annuaire : `PUT /directory/room/{alias}` puis l'état. `None` retire
    /// les deux ; un alias déjà absent n'est pas une erreur.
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

    /// Création d'un salon (`createChannel`) : mêmes état initial et niveaux
    /// que le JS ; public, il est ouvert à tous les utilisateurs du serveur.
    pub async fn creer_salon(&self, nom: &str, vocal: bool, publique: bool, chiffre: bool) -> Resultat<String> {
        Box::pin(self.creer_salon_dans(nom, vocal, publique, chiffre, None, false)).await
    }

    pub async fn creer_salon_dans(&self, nom: &str, vocal: bool, publique: bool, chiffre: bool, espace: Option<&str>, bibliotheque: bool) -> Resultat<String> {
        let client = self.client_actif().await?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_string();
        // Les administrateurs du serveur sont administrateurs du salon dès sa
        // création : atomique, contrairement à un changement après coup.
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
        // L'Espace sera lié avant d'inviter ses membres côté interface.
        if publique && espace.is_none() { Box::pin(self.ouvrir_a_tous(&id)).await; }
        Ok(id)
    }

    /// Requête pure de création d'un salon de session de transcription
    /// (plan 3.2). Le `creation_content` part en JSON brut : le type typé
    /// `CreationContent` perdrait la clé non standard `com.sion.transcript`.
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
        // L'override remplace l'objet `events` au lieu de le fusionner
        // (Continuwuity 26.9.1) : les 100 des états sensibles sont explicites.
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

    /// Crée le salon de session lié à `parent`, attend qu'il soit chiffré puis
    /// pose la règle push `dont_notify` (plan 3.2 / 4.1). Aucun texte transcrit
    /// n'entre dans `name`, `topic` ni `creation_content`.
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
        // Aucun segment ne doit partir avant que le chiffrement soit visible :
        // sinon les premiers partiraient en clair dans un salon cru chiffré.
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

    /// Vrai si le compte courant est membre effectif (`join`) du salon.
    pub async fn est_membre(&self, salon: &str) -> Resultat<bool> {
        Ok(self.salon(salon).await?.state() == matrix_sdk::RoomState::Joined)
    }

    /// MP avec un utilisateur (`createOrGetDMRoom`) : réutilise un MP
    /// existant (m.direct, sinon tout salon « en forme de MP » avec lui), en
    /// réinvitant le correspondant s'il en était parti ; sinon en crée un.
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
        // 2. Tout salon rejoint qui le contient et n'a que nous deux de vivants.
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
        // 3. Nouveau MP (sans chiffrement imposé, comme le JS).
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
            if let Err(e) = Box::pin(salon.invite_user_by_id(cible)).await {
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

    // ── Profil et compte ─────────────────────────────────────────────────────

    pub async fn changer_nom(&self, nom: &str) -> Resultat<()> {
        Box::pin(self.changer_nom_(nom)).await
    }

    async fn changer_nom_(&self, nom: &str) -> Resultat<()> {
        let client = self.client_actif().await?;
        Box::pin(client.account().set_display_name(Some(nom))).await?;
        Ok(())
    }

    /// Avatar du compte (`setAvatar`) ; rend son URL http.
    pub async fn changer_avatar(&self, octets: Vec<u8>, mime: &str) -> Resultat<Option<String>> {
        Box::pin(self.changer_avatar_(octets, mime)).await
    }

    async fn changer_avatar_(&self, octets: Vec<u8>, mime: &str) -> Resultat<Option<String>> {
        let client = self.client_actif().await?;
        let type_: mime::Mime = mime.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM);
        let mxc = Box::pin(client.account().upload_avatar(&type_, octets)).await?;
        Ok(self.medias().url_avatar(mxc.as_str()))
    }

    /// Changement de mot de passe (`changePassword`), authentifié par
    /// l'ancien ; reprend la session UIA si le serveur en ouvre une.
    pub async fn changer_mot_de_passe(&self, ancien: &str, nouveau: &str) -> Resultat<()> {
        Box::pin(self.changer_mot_de_passe_(ancien, nouveau)).await
    }

    async fn changer_mot_de_passe_(&self, ancien: &str, nouveau: &str) -> Resultat<()> {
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

    /// Suppression d'un appareil du compte (`deleteDevice`), par mot de passe.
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

    /// Compte suspendu (`checkSuspended`) ? Le JS tentait d'écrire la partie
    /// locale comme nom d'affichage — et l'écrivait vraiment ; ici on réécrit
    /// le nom ACTUEL : même verdict (403 `M_USER_SUSPENDED`), rien ne change.
    pub async fn est_suspendu(&self) -> Resultat<bool> {
        Box::pin(self.est_suspendu_()).await
    }

    /// Depuis Continuwuity 26.11, un compte suspendu peut changer son nom :
    /// l'ancienne sonde (réécrire le nom) le disait validé. Rejoindre est
    /// refusé avant toute autre vérification (`M_USER_SUSPENDED`) : la sonde
    /// vise une adresse de salon de ce serveur qui n'existe pas, et ne
    /// change rien quand le compte est validé (`M_NOT_FOUND`).
    async fn est_suspendu_(&self) -> Resultat<bool> {
        let client = self.client_actif().await?;
        let moi = client.user_id().ok_or(Erreur::PasDeSession)?.to_owned();
        let sonde = adresse_sonde(moi.server_name().as_str())?;
        let chemin = format!("/_matrix/client/v3/join/{}", encoder_segment(&sonde));
        let base = client.homeserver().to_string();
        let jeton = client.access_token().ok_or(Erreur::PasDeSession)?;
        let r = http("POST", &format!("{}{chemin}", base.trim_end_matches('/')), Some(jeton.as_str()), Some(&json!({}))).await?;
        Ok(r.corps.get("errcode").and_then(Value::as_str) == Some("M_USER_SUSPENDED"))
    }

    // ── Inscription (sans session) ───────────────────────────────────────────

    /// Étapes d'inscription du serveur (`getRegistrationFlows`).
    pub async fn etapes_inscription(serveur: &str) -> EtapesInscription {
        let ferme = EtapesInscription { flows: json!([]), params: json!({}), session: String::new(), disabled: true };
        let Ok(base) = adresse_serveur(serveur).await else { return ferme };
        let Ok(r) = http("POST", &format!("{base}/_matrix/client/v3/register"), None, Some(&json!({ "kind": "user" }))).await else {
            return ferme;
        };
        administration_etapes(r)
    }

    /// Sonde un serveur pour l'écran de connexion : `/versions` dit s'il
    /// répond, la version de fédération nomme son logiciel, et les étapes
    /// d'inscription disent s'il accepte de nouveaux comptes.
    pub async fn sonder_serveur(serveur: &str) -> SondeServeur {
        let ferme = || EtapesInscription { flows: json!([]), params: json!({}), session: String::new(), disabled: true };
        let injoignable = SondeServeur { joignable: false, logiciel: None, etapes: ferme() };
        let Ok(base) = adresse_serveur(serveur).await else { return injoignable };
        match http("GET", &format!("{base}/_matrix/client/versions"), None, None).await {
            Ok(r) if r.status == 200 => {}
            _ => return injoignable,
        }
        let logiciel = match http("GET", &format!("{base}/_matrix/federation/v1/version"), None, None).await {
            Ok(r) if r.status == 200 => logiciel_serveur(&r.corps),
            _ => None,
        };
        let etapes = match http("POST", &format!("{base}/_matrix/client/v3/register"), None, Some(&json!({ "kind": "user" }))).await {
            Ok(r) => administration_etapes(r),
            Err(_) => ferme(),
        };
        SondeServeur { joignable: true, logiciel, etapes }
    }

    /// Validité d'un token d'inscription avant de créer le compte
    /// (`m.login.registration_token/validity`). Une erreur veut dire « pas
    /// vérifiable ici » : l'inscription tranchera.
    pub async fn jeton_inscription_valide(serveur: &str, jeton: &str) -> Resultat<bool> {
        let base = adresse_serveur(serveur).await?;
        let url = matrix_sdk::reqwest::Url::parse_with_params(
            &format!("{base}/_matrix/client/v1/register/m.login.registration_token/validity"),
            &[("token", jeton)],
        )
        .map_err(|e| Erreur::Autre(e.to_string()))?;
        let r = http("GET", url.as_str(), None, None).await?;
        match (r.status, r.corps.get("valid").and_then(Value::as_bool)) {
            (200, Some(valide)) => Ok(valide),
            _ => Err(Erreur::Autre(format!(
                "{} {}",
                r.corps.get("errcode").and_then(Value::as_str).unwrap_or("M_UNKNOWN"),
                r.corps.get("error").and_then(Value::as_str).unwrap_or("vérification indisponible")
            ))),
        }
    }

    /// Inscription (`registerUser`) puis connexion comme nouvel appareil. Le
    /// JS se connectait une seconde fois après avoir créé une session à
    /// l'inscription, laissant un appareil orphelin : ici l'inscription ne
    /// crée pas de session (`inhibit_login`).
    pub async fn inscrire(
        &self,
        serveur: &str,
        identifiant: &str,
        mot_de_passe: &str,
        jeton: Option<&str>,
        captcha: Option<&str>,
    ) -> Resultat<()> {
        let base = adresse_serveur(serveur).await?;
        let identifiant = nom_inscription(identifiant);
        // Continuwuity consomme le token avant de vérifier le nom : un nom pris
        // ou mal formé brûlerait l'invitation sans créer de compte. Le nom est
        // donc vérifié d'abord, sans token (`/register/available`).
        let disponible = matrix_sdk::reqwest::Url::parse_with_params(
            &format!("{base}/_matrix/client/v3/register/available"),
            &[("username", identifiant.as_str())],
        )
        .map_err(|e| Erreur::Autre(e.to_string()))?;
        if let Ok(r) = http("GET", disponible.as_str(), None, None).await {
            nom_disponible(&r)?;
        }
        let url = format!("{base}/_matrix/client/v3/register");
        let corps = |auth: Option<Value>| {
            let mut c = json!({ "username": identifiant, "password": mot_de_passe, "inhibit_login": true });
            if let Some(a) = auth {
                c["auth"] = a;
            }
            c
        };
        let etape = |auth: Option<Value>| {
            let url = url.clone();
            let c = corps(auth);
            async move { issue_etape(&http("POST", &url, None, Some(&c)).await?) }
        };
        let mut session = etape(None).await?;
        if let (Some(s), Some(j)) = (session.clone(), jeton) {
            // Refusé, le token ne passe pas à l'étape suivante : l'étape
            // « dummy » masquerait la cause (« No flows include the supplied
            // stage »).
            session = etape(Some(json!({ "type": "m.login.registration_token", "token": j.trim(), "session": s })))
                .await
                .map_err(|e| match e {
                    Erreur::Autre(texte) if texte.starts_with("M_FORBIDDEN") => {
                        Erreur::Autre(format!("M_INVALID_TOKEN {}", texte.trim_start_matches("M_FORBIDDEN").trim()))
                    }
                    autre => autre,
                })?;
        }
        if let (Some(s), Some(c)) = (session.clone(), captcha) {
            session = etape(Some(json!({ "type": "m.login.recaptcha", "response": c, "session": s }))).await?;
        }
        if let Some(s) = session {
            if etape(Some(json!({ "type": "m.login.dummy", "session": s }))).await?.is_some() {
                return Err(Erreur::Autre("inscription incomplète : étapes inattendues".into()));
            }
        }
        self.connecter(serveur, &identifiant, mot_de_passe).await
    }

    // ── Administration du serveur ────────────────────────────────────────────

    /// Mandataire de `adminService.ts` : l'API de Continuwuity et la
    /// suspension MSC4323, authentifiées par le jeton qui reste ici.
    pub async fn requete_admin(&self, methode: &str, chemin: &str, corps: Option<Value>, authentifiee: bool) -> Resultat<ReponseServeur> {
        Box::pin(self.requete_admin_(methode, chemin, corps, authentifiee)).await
    }

    async fn requete_admin_(&self, methode: &str, chemin: &str, corps: Option<Value>, authentifiee: bool) -> Resultat<ReponseServeur> {
        if !administration::chemin_admin_autorise(chemin) {
            return Err(Erreur::Autre(format!("chemin refusé par le mandataire : {chemin}")));
        }
        let client = self.client_actif().await?;
        let base = client.homeserver().to_string();
        let jeton = if authentifiee { client.access_token() } else { None };
        http(methode, &format!("{}{chemin}", base.trim_end_matches('/')), jeton.as_deref(), corps.as_ref()).await
    }

    /// Salon d'administration (`findAdminRoom`).
    pub async fn salon_admin(&self) -> Resultat<Option<String>> {
        Box::pin(self.salon_admin_()).await
    }

    async fn salon_admin_(&self) -> Resultat<Option<String>> {
        let client = self.client_actif().await?;
        let serveur = client.user_id().ok_or(Erreur::PasDeSession)?.server_name().to_string();
        let liste = candidats(&client).await;
        Ok(administration::salon_admin(&vue(&liste), &serveur).map(str::to_owned))
    }

    /// Fait entrer un compte de ce serveur dans un salon par le robot
    /// (`force-join-room`). Depuis Continuwuity 26.11, le robot rejoint selon
    /// les règles du salon : un salon qui n'est pas public demande d'abord une
    /// invitation, envoyée ici. La réponse du robot est un texte où un refus
    /// ressemble à un succès : l'adhésion est relue auprès du serveur.
    pub async fn forcer_entree(&self, cible: &str, salon: &str) -> Resultat<()> {
        Box::pin(self.forcer_entree_(cible, salon)).await
    }

    async fn forcer_entree_(&self, cible: &str, salon: &str) -> Resultat<()> {
        let id = utilisateur(cible)?;
        let room = self.salon(salon).await?;
        let avant = adhesion_serveur(&room, &id).await;
        if avant == Some(MembershipState::Join) {
            return Ok(());
        }
        if room.join_rule() != Some(JoinRule::Public) && avant != Some(MembershipState::Invite) {
            if let Err(e) = Box::pin(room.invite_user_by_id(&id)).await {
                log::warn!("[Sion][admin] invitation de {cible} dans {salon} impossible : {e}");
            }
        }
        let reponse = Box::pin(self.commande_admin(&format!("!admin users force-join-room {cible} {salon}"))).await?;
        match adhesion_serveur(&room, &id).await {
            Some(MembershipState::Join) => Ok(()),
            _ => Err(Erreur::Autre(refus_robot(&reponse))),
        }
    }

    /// Commande au robot d'administration (`sendAdminCommand`) : envoyée
    /// dans le salon d'administration, la réponse du robot est attendue dans
    /// le fil.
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
        // Ancre : dernier événement du fil avant l'envoi. Seul ce qui arrive
        // ensuite peut être la réponse à cette commande.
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

    /// Utilisateurs humains du serveur (`getServerUserIds`) : par le robot
    /// (`list-users`), sinon par les salons partagés ; sans moi ni robots.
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

    /// Ouvre un salon public à tous les utilisateurs du serveur
    /// (`fanOutPublicInvites`) : ajout forcé par le robot, sinon invitation.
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
                if let Err(e) = Box::pin(salon.invite_user_by_id(&u)).await {
                    log::warn!("[Sion][matrix] invitation de {cible} impossible : {e}");
                }
            }
        }
        log::info!("[Sion][matrix] salon ouvert à tous : {ajoutes} ajout(s) forcé(s) sur {}", cibles.len());
    }
}

/// Réponse de `POST /register` sans authentification → étapes
/// (`getRegistrationFlows`) : 403 = inscription fermée, 401 = étapes,
/// 200 = serveur ouvert (une étape factice).
/// « Continuwuity 0.5.0 » depuis `{"server": {"name", "version"}}`.
fn logiciel_serveur(corps: &Value) -> Option<String> {
    let nom = corps["server"]["name"].as_str().map(str::trim).filter(|n| !n.is_empty())?;
    Some(match corps["server"]["version"].as_str().map(str::trim).filter(|v| !v.is_empty()) {
        Some(version) => format!("{nom} {version}"),
        None => nom.to_owned(),
    })
}

/// Partie locale demandée à l'inscription : « @Léa:serveur » → « léa »,
/// « Narkow » → « narkow ». Les claviers de téléphone mettent une majuscule
/// au début, que le serveur refuse (M_INVALID_USERNAME).
fn nom_inscription(identifiant: &str) -> String {
    identifiant.trim().trim_start_matches('@').split(':').next().unwrap_or_default().to_lowercase()
}

/// Réponse de `/register/available` : un refus explicite (nom pris, mal formé,
/// réservé) arrête l'inscription avant le token ; un serveur qui ne connaît
/// pas la route laisse l'inscription trancher.
fn nom_disponible(r: &ReponseServeur) -> Resultat<()> {
    match r.corps.get("errcode").and_then(Value::as_str) {
        Some(code @ ("M_USER_IN_USE" | "M_INVALID_USERNAME" | "M_EXCLUSIVE" | "M_FORBIDDEN")) => Err(Erreur::Autre(format!(
            "{code} {}",
            r.corps.get("error").and_then(Value::as_str).unwrap_or("nom refusé")
        ))),
        _ => Ok(()),
    }
}

/// Une étape d'inscription : 200 = compte créé, 401 + session sans erreur =
/// étape suivante. Un 401 qui porte `errcode` est une étape refusée (spec,
/// User-Interactive Authentication) ; le reste est une erreur.
fn issue_etape(r: &ReponseServeur) -> Resultat<Option<String>> {
    let errcode = r.corps.get("errcode").and_then(Value::as_str);
    match (r.status, r.corps.get("session").and_then(Value::as_str), errcode) {
        (200, _, _) => Ok(None),
        (401, Some(session), None) => Ok(Some(session.to_owned())),
        _ => Err(Erreur::Autre(format!(
            "{} {}",
            errcode.unwrap_or("M_UNKNOWN"),
            r.corps.get("error").and_then(Value::as_str).unwrap_or("inscription refusée")
        ))),
    }
}

fn administration_etapes(r: ReponseServeur) -> EtapesInscription {
    let ferme = EtapesInscription { flows: json!([]), params: json!({}), session: String::new(), disabled: true };
    if r.status == 403 {
        return ferme;
    }
    if r.status == 401 || r.corps.get("flows").is_some() {
        return EtapesInscription {
            flows: r.corps.get("flows").cloned().unwrap_or(json!([])),
            params: r.corps.get("params").cloned().unwrap_or(json!({})),
            session: r.corps.get("session").and_then(Value::as_str).unwrap_or("").to_owned(),
            disabled: false,
        };
    }
    if (200..300).contains(&r.status) {
        return EtapesInscription { flows: json!([{ "stages": ["m.login.dummy"] }]), params: json!({}), session: String::new(), disabled: false };
    }
    ferme
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: &str, expeditrice: &str, ts: i64, texte: &str) -> Value {
        json!({
            "type": "m.room.message", "event_id": id, "sender": expeditrice,
            "origin_server_ts": ts, "content": { "msgtype": "m.text", "body": texte }
        })
    }

    #[test]
    fn logiciel_du_serveur_depuis_la_version_de_federation() {
        assert_eq!(
            logiciel_serveur(&json!({ "server": { "name": "Continuwuity", "version": "0.5.0" } })).as_deref(),
            Some("Continuwuity 0.5.0")
        );
        assert_eq!(logiciel_serveur(&json!({ "server": { "name": "Synapse" } })).as_deref(), Some("Synapse"));
        assert_eq!(logiciel_serveur(&json!({ "server": {} })), None);
        assert_eq!(logiciel_serveur(&Value::Null), None);
    }

    /// Le robot répond en HTML : `formatted_body` fait foi, sinon `body`.
    fn reponse_html(id: &str, robot: &str, ts: i64, texte: &str) -> Value {
        json!({
            "type": "m.room.message", "event_id": id, "sender": robot,
            "origin_server_ts": ts,
            "content": { "msgtype": "m.text", "body": texte, "formatted_body": format!("<p>{texte}</p>") }
        })
    }

    /// Deux commandes rapprochées : la réponse de la première (avant l'ancre)
    /// ne doit jamais être prise pour celle de la seconde, quel que soit
    /// l'ordre d'arrivée des autres événements du fil.
    #[test]
    fn la_reponse_du_robot_est_lue_apres_l_ancre_et_jamais_avant() {
        let robot = "@conduit:hs";
        let ancree = message("$cmd1", "@moi:hs", 1_000, "!admin server uptime");
        let reponse_uptime = reponse_html("$r1", robot, 1_100, "Uptime: 2 days");
        let commande = message("$ancre", "@autre:hs", 2_000, "bruit");
        let reponse_liste = reponse_html("$r2", robot, 2_100, "Found 1 local user account(s): @flammemob:hs");
        // Ordre d'arrivée 1 : tout est déjà dans le cache.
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
        // Ordre d'arrivée 2 : la réponse de la commande précédente arrive
        // après l'ancre (latence réseau) — elle ne compte pas pour autant.
        assert_eq!(
            reponse_robot(&[commande.clone(), reponse_liste.clone()], Some("$ancre"), robot, 2_000)
                .as_deref(),
            Some("<p>Found 1 local user account(s): @flammemob:hs</p>")
        );
        // Ordre d'arrivée 3 : rien après l'ancre encore, même si une réponse
        // antérieure est très récente.
        assert_eq!(
            reponse_robot(&[reponse_uptime, commande.clone()], Some("$ancre"), robot, 2_000),
            None
        );
        // Une réponse vide ne masque pas la vraie.
        let vide = reponse_html("$vide", robot, 2_050, "");
        assert_eq!(
            reponse_robot(&[commande, vide, reponse_liste], Some("$ancre"), robot, 2_000).as_deref(),
            Some("<p>Found 1 local user account(s): @flammemob:hs</p>")
        );
    }

    /// Ancre évincée du cache : repli sur l'horodatage, jamais sur un message
    /// antérieur à l'envoi.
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
    fn etapes_d_inscription_comme_le_js() {
        let r = |status, corps| administration_etapes(ReponseServeur { status, corps });
        assert!(r(403, json!({ "errcode": "M_FORBIDDEN" })).disabled);
        let e = r(401, json!({ "flows": [{ "stages": ["m.login.registration_token"] }], "session": "s1", "params": {} }));
        assert_eq!((e.disabled, e.session.as_str(), e.flows[0]["stages"][0].as_str()), (false, "s1", Some("m.login.registration_token")));
        assert_eq!(r(200, json!({})).flows, json!([{ "stages": ["m.login.dummy"] }]));
        assert!(r(500, Value::Null).disabled);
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
        // Aucun texte transcrit ne doit fuiter dans le nom ou le sujet.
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

    fn reponse(status: u16, corps: Value) -> ReponseServeur {
        ReponseServeur { status, corps }
    }

    #[test]
    fn le_nom_d_inscription_est_en_minuscules_sans_serveur() {
        assert_eq!(nom_inscription(" Narkowmob "), "narkowmob");
        assert_eq!(nom_inscription("@Lea:sionchat.fr"), "lea");
    }

    #[test]
    fn un_nom_refuse_arrete_l_inscription_avant_le_token() {
        assert!(nom_disponible(&reponse(200, json!({ "available": true }))).is_ok());
        for code in ["M_USER_IN_USE", "M_INVALID_USERNAME", "M_EXCLUSIVE"] {
            let refus = nom_disponible(&reponse(400, json!({ "errcode": code, "error": "non" })));
            assert!(matches!(refus, Err(Erreur::Autre(ref t)) if t.starts_with(code)), "{code}");
        }
        // Route inconnue ou limite de débit : l'inscription tranchera.
        assert!(nom_disponible(&reponse(404, json!({ "errcode": "M_UNRECOGNIZED" }))).is_ok());
        assert!(nom_disponible(&reponse(429, json!({ "errcode": "M_LIMIT_EXCEEDED" }))).is_ok());
    }

    #[test]
    fn une_etape_refusee_n_ouvre_pas_l_etape_suivante() {
        assert_eq!(issue_etape(&reponse(200, json!({}))).ok(), Some(None));
        let suite = json!({ "flows": [{ "stages": ["m.login.registration_token"] }], "session": "s" });
        assert_eq!(issue_etape(&reponse(401, suite)).ok(), Some(Some("s".to_owned())));
        // Token déjà servi : 401 avec session ET errcode.
        let refus = json!({ "errcode": "M_FORBIDDEN", "error": "Invalid registration token", "session": "s", "flows": [] });
        assert!(matches!(issue_etape(&reponse(401, refus)), Err(Erreur::Autre(t)) if t == "M_FORBIDDEN Invalid registration token"));
        assert!(issue_etape(&reponse(403, json!({ "errcode": "M_FORBIDDEN" }))).is_err());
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
