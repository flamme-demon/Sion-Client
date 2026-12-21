//! Boucle de synchronisation et publication de la liste des salons.
//!
//! Synchro CLASSIQUE (`/v3/sync`, état complet) et non glissante : la liste
//! de salons d'Element X (matrix-sdk-ui) ne demande qu'une liste d'états figée
//! dans son code, sans `m.room.type` — le marqueur des salons vocaux de Sion.
//! Un salon vocal dont on aurait changé le sujet y deviendrait un salon texte.
//! Voir docs/plan-matrix-rust-sdk.md, T1.
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use matrix_sdk::config::SyncSettings;
use matrix_sdk::deserialized_responses::{ProcessedToDeviceEvent, RawAnySyncOrStrippedState, SyncOrStrippedState};
use matrix_sdk::room::MessagesOptions;
use matrix_sdk::ruma::api::client::membership::joined_rooms;
use matrix_sdk::ruma::events::room::member::MembershipState;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::{uint, OwnedRoomId, UserId};
use matrix_sdk::{Client, Room, RoomDisplayName, RoomMemberships};
use serde_json::Value;
use tokio::sync::{broadcast, watch};

use crate::appels::{self, EvenementAppel, EvenementTemoin};
use crate::fil::Fils;
use crate::horloge::Horloge;
use crate::medias::Medias;
use crate::salons::{self, EntreesSalon, Salon};
use crate::session::FICHIER_ACTIVITE;
use crate::voix::EvenementRtc;
use crate::EtatConnexion;

/// Réglages de synchro : 20 événements par salon, comme le
/// `initialSyncLimit: 20` du moteur JS — les deux moteurs voient alors la
/// même fenêtre (et l'outil de parité compare ce qui est comparable).
pub(crate) fn reglages(attente: Duration) -> SyncSettings {
    use matrix_sdk::ruma::api::client::filter::FilterDefinition;
    let mut filtre = FilterDefinition::default();
    filtre.room.timeline.limit = Some(uint!(20));
    SyncSettings::default().timeout(attente).filter(filtre.into())
}

/// Ce que la boucle publie.
#[derive(Clone)]
pub(crate) struct Publication {
    pub salons: watch::Sender<Vec<Salon>>,
    pub etat: watch::Sender<EtatConnexion>,
    pub horloge: Arc<Horloge>,
    pub fils: Fils,
    /// Vers la session vocale : synchros et clés d'appel reçues.
    pub rtc: broadcast::Sender<EvenementRtc>,
    /// Signal « une synchro est arrivée », pour relire l'état d'appel côté
    /// application (auto-réparation après un témoin de départ).
    pub synchronisations: broadcast::Sender<()>,
    /// Salons dont une adhésion ou les niveaux ont changé dans la synchro :
    /// l'interface relit alors ses listes de membres, sinon un nouveau venu
    /// ou un nouveau rôle n'y apparaissait qu'au changement de salon.
    pub membres: broadcast::Sender<String>,
}

/// Les types d'état qui changent une liste de membres : une adhésion (arrivée,
/// départ, nouveau pseudo ou avatar) ou un rôle.
fn change_les_membres(type_: Result<Option<String>, serde_json::Error>) -> bool {
    matches!(type_.ok().flatten().as_deref(), Some("m.room.member" | "m.room.power_levels"))
}

/// Salons rejoints dont la réponse de synchro touche aux membres, dans
/// l'état comme dans le fil.
fn salons_aux_membres_changes(reponse: &matrix_sdk::sync::SyncResponse) -> Vec<String> {
    reponse
        .rooms
        .joined
        .iter()
        .filter(|(_, maj)| {
            let (matrix_sdk::sync::State::Before(etats) | matrix_sdk::sync::State::After(etats)) = &maj.state;
            etats.iter().any(|e| change_les_membres(e.get_field("type")))
                || maj.timeline.events.iter().any(|e| change_les_membres(e.raw().get_field("type")))
        })
        .map(|(salon, _)| salon.to_string())
        .collect()
}

/// Salons rejoints selon le magasin local, moins les fantômes.
fn rejoints(client: &Client, fantomes: &HashSet<OwnedRoomId>) -> Vec<Room> {
    client.joined_rooms().into_iter().filter(|s| !fantomes.contains(s.room_id())).collect()
}

/// Salons que le magasin croit rejoints mais que le serveur ne compte plus
/// (`/joined_rooms`) : quittés PUIS oubliés depuis un autre appareil pendant
/// que celui-ci était éteint — le serveur ne renvoie jamais un salon oublié
/// dans la synchro, cet appareil ne l'apprenait donc jamais (vu le 27/09 : deux
/// salons de test restés affichés). On tente de le quitter (matrix-sdk le
/// marque alors quitté pour de bon) ; sinon, il est seulement écarté. En cas
/// d'échec de la requête, l'ensemble précédent est gardé.
async fn chercher_fantomes(client: &Client, precedents: HashSet<OwnedRoomId>) -> HashSet<OwnedRoomId> {
    let Ok(reponse) = client.send(joined_rooms::v3::Request::new()).await else { return precedents };
    let serveur: HashSet<OwnedRoomId> = reponse.joined_rooms.into_iter().collect();
    let mut fantomes = HashSet::new();
    for salon in client.joined_rooms() {
        if serveur.contains(salon.room_id()) {
            continue;
        }
        match salon.leave().await {
            Ok(()) => log::info!("[Sion][matrix] salon fantôme {} marqué quitté", salon.room_id()),
            Err(e) => {
                log::info!("[Sion][matrix] salon fantôme {} écarté ({e})", salon.room_id());
                fantomes.insert(salon.room_id().to_owned());
            }
        }
    }
    fantomes
}

/// Un fil suivi par salon rejoint ; un salon quitté cesse d'être suivi. Les
/// tâches vivent dans un `JoinSet` : elles s'arrêtent avec la boucle.
fn suivre_les_salons(
    client: &Client,
    fantomes: &HashSet<OwnedRoomId>,
    fils: &Fils,
    taches: &mut tokio::task::JoinSet<()>,
    suivis: &mut HashMap<OwnedRoomId, tokio::task::AbortHandle>,
) {
    let rejoints_ids: HashSet<OwnedRoomId> = rejoints(client, fantomes).iter().map(|s| s.room_id().to_owned()).collect();
    suivis.retain(|id, tache| {
        let garde = rejoints_ids.contains(id);
        if !garde {
            tache.abort();
            fils.oublier(id.as_str());
        }
        garde
    });
    for salon in rejoints(client, fantomes) {
        if !suivis.contains_key(salon.room_id()) {
            let id = salon.room_id().to_owned();
            suivis.insert(id, taches.spawn(fils.clone().suivre(salon)));
        }
    }
}

// ── Dernière activité par salon, gardée d'un lancement à l'autre ─────────────
//
// La synchro reprend là où elle s'était arrêtée : un salon calme ne renvoie
// aucun événement, et son activité tomberait à 0 à chaque lancement.

struct Activites {
    chemin: PathBuf,
    carte: HashMap<String, i64>,
}

impl Activites {
    fn charger(chemin: PathBuf) -> Self {
        let carte = std::fs::read(&chemin).ok().and_then(|o| serde_json::from_slice(&o).ok()).unwrap_or_default();
        Self { chemin, carte }
    }

    fn noter(&mut self, salon: &str, ts: i64) -> bool {
        let actuel = self.carte.entry(salon.to_owned()).or_insert(0);
        if ts > *actuel {
            *actuel = ts;
            true
        } else {
            false
        }
    }

    fn get(&self, salon: &str) -> i64 {
        self.carte.get(salon).copied().unwrap_or(0)
    }

    fn enregistrer(&self) {
        if let Ok(o) = serde_json::to_vec(&self.carte) {
            let _ = std::fs::write(&self.chemin, o);
        }
    }
}

// ── Lecture d'un salon matrix-sdk ─────────────────────────────────────────────

fn json_etat(brut: &RawAnySyncOrStrippedState) -> Option<Value> {
    let texte = match brut {
        RawAnySyncOrStrippedState::Sync(r) => r.json().get(),
        RawAnySyncOrStrippedState::Stripped(r) => r.json().get(),
    };
    serde_json::from_str(texte).ok()
}

/// Les appartenances à l'appel du salon (`call.member`), par clé d'état.
pub(crate) async fn evenements_appel(salon: &Room) -> matrix_sdk::Result<Vec<EvenementAppel>> {
    let mut liste: Vec<EvenementAppel> = salon
        .get_state_events(StateEventType::CallMember)
        .await?
        .iter()
        .filter_map(json_etat)
        .map(|v| EvenementAppel {
            expediteur: chaine(v.get("sender")),
            cle_etat: chaine(v.get("state_key")),
            ts: v.get("origin_server_ts").and_then(Value::as_i64).unwrap_or(0),
            contenu: v.get("content").cloned().unwrap_or(Value::Null),
        })
        .collect();
    liste.sort_by(|a, b| a.cle_etat.cmp(&b.cle_etat));
    Ok(liste)
}

/// Les témoins de départ (`com.sion.call.left`) du salon, par clé d'état.
pub(crate) async fn evenements_temoin(salon: &Room) -> matrix_sdk::Result<Vec<EvenementTemoin>> {
    let mut liste: Vec<EvenementTemoin> = salon
        .get_state_events(StateEventType::from(appels::TYPE_TEMOIN_APPEL))
        .await?
        .iter()
        .filter_map(json_etat)
        .map(|v| EvenementTemoin {
            expediteur: chaine(v.get("sender")),
            cle_etat: chaine(v.get("state_key")),
            contenu: v.get("content").cloned().unwrap_or(Value::Null),
            // Absent : 0, et le témoin ne masque rien.
            ts: v.get("origin_server_ts").and_then(Value::as_i64).unwrap_or(0),
        })
        .collect();
    liste.sort_by(|a, b| a.cle_etat.cmp(&b.cle_etat));
    Ok(liste)
}

/// Ne garde que les témoins dont l'auteur est encore membre rejoint : un
/// compte parti ne peut plus masquer les déclarations des autres. Seuls les
/// envoyeurs sont hydratés, pas les milliers de spectateurs d'un grand salon.
async fn temoins_de_membres(salon: &Room, temoins: Vec<EvenementTemoin>) -> Vec<EvenementTemoin> {
    let mut envoyeurs: HashSet<String> = temoins.iter().map(|t| t.expediteur.clone()).filter(|e| !e.is_empty()).collect();
    let mut membres = HashSet::new();
    for expediteur in envoyeurs.drain() {
        let Ok(id) = UserId::parse(&expediteur) else { continue };
        if let Ok(Some(membre)) = salon.get_member_no_sync(&id).await {
            if *membre.membership() == MembershipState::Join {
                membres.insert(expediteur);
            }
        }
    }
    temoins.into_iter().filter(|t| membres.contains(&t.expediteur)).collect()
}

async fn etat_unique(salon: &Room, type_: StateEventType) -> Option<Value> {
    salon.get_state_event(type_, "").await.ok().flatten().as_ref().and_then(json_etat)
}

fn chaine(v: Option<&Value>) -> String {
    v.and_then(Value::as_str).unwrap_or("").to_owned()
}

async fn lire(salon: &Room, moi: &str, medias: &Medias, activite: i64, horloge: &Horloge) -> matrix_sdk::Result<EntreesSalon> {
    let nom = match salon.display_name().await {
        Ok(RoomDisplayName::Empty) | Err(_) => String::new(),
        Ok(n) => n.to_string(),
    };
    let creation = etat_unique(salon, StateEventType::RoomCreate).await;
    let type_personnalise = etat_unique(salon, StateEventType::from("m.room.type")).await;
    // Salon de session de transcription : le parent vient de la clé non
    // standard de `m.room.create`, sinon de l'état de repli.
    let mut transcript_parent = creation
        .as_ref()
        .and_then(|v| v.get("content"))
        .and_then(salons::est_salon_transcription);
    if transcript_parent.as_deref() == Some("") {
        transcript_parent = etat_unique(salon, StateEventType::from("com.sion.transcript.parent"))
            .await
            .and_then(|v| v.pointer("/content/parent").and_then(Value::as_str).map(str::to_owned));
    }

    let membres_appel = evenements_appel(salon).await?;
    for ev in &membres_appel {
        horloge.noter_horodatage(ev.ts);
    }
    // Un témoin d'un compte parti ne vaut rien : on ne garde que les membres.
    let temoins = temoins_de_membres(salon, evenements_temoin(salon).await.unwrap_or_default()).await;

    // Membership is only needed for the two-person/orphan-DM heuristic.
    // Large public rooms must not hydrate/decrypt every member on each sync.
    let (membres_joints, membres_historiques) = if salon.joined_members_count() <= 2 {
        let client = salon.client();
        let store = client.state_store();
        let joints = store.get_user_ids(salon.room_id(), RoomMemberships::JOIN).await?;
        let actifs: HashSet<_> = store.get_user_ids(salon.room_id(), RoomMemberships::JOIN | RoomMemberships::INVITE).await?.into_iter().collect();
        let tous = store.get_user_ids(salon.room_id(), RoomMemberships::all()).await?;
        (joints.into_iter().map(|id| id.to_string()).collect(),
         tous.into_iter().map(|id| { let actif = actifs.contains(&id); (id.to_string(), actif) }).collect())
    } else { (Vec::new(), Vec::new()) };
    // Resolve profiles only for people in the call, not thousands of viewers.
    let mut profils = HashMap::new();
    for personne in crate::appels::participants(&membres_appel, &temoins, horloge.maintenant_serveur(), |_| true, |_| (None, None)) {
        let Ok(id) = matrix_sdk::ruma::UserId::parse(&personne.id) else { continue };
        if let Some(membre) = salon.get_member_no_sync(&id).await? {
            let avatar = membre.avatar_url().and_then(|u| medias.url_avatar(u.as_str()));
            profils.insert(personne.id, (Some(membre.name().to_owned()), avatar));
        }
    }
    let enfants = salon.get_state_events(StateEventType::from("m.space.child")).await.unwrap_or_default();
    // Demandes d'accès : lues dans le magasin local, et comptées seulement
    // si je peux y répondre (droit d'inviter).
    let demandes_acces = if salon.state() == matrix_sdk::RoomState::Joined {
        let demandes = salon.client().state_store().get_user_ids(salon.room_id(), RoomMemberships::KNOCK).await?;
        let peut_inviter = !demandes.is_empty()
            && match UserId::parse(moi) {
                Ok(id) => salon.power_levels().await.is_ok_and(|niveaux| niveaux.user_can_invite(&id)),
                Err(_) => false,
            };
        if peut_inviter { demandes.len() as u32 } else { 0 }
    } else {
        0
    };
    // Invitation : son auteur (nom affiché s'il est connu dans l'état
    // transmis avec l'invitation, sinon son identifiant).
    let invite_par = if salon.state() == matrix_sdk::RoomState::Invited {
        salon.invite_details().await.ok().map(|details| {
            details
                .inviter
                .map(|membre| membre.name().to_owned())
                .unwrap_or_else(|| details.inviter_id.to_string())
        })
    } else {
        None
    };
    Ok(EntreesSalon {
        id: salon.room_id().to_string(),
        nom,
        sujet: salon.topic(),
        icone: salon.avatar_url().and_then(|m| medias.url_avatar(m.as_str())),
        type_creation: chaine(creation.as_ref().and_then(|v| v.pointer("/content/type"))),
        enfants_espace: enfants.iter().filter_map(json_etat)
            .filter(|v| v.pointer("/content/via").and_then(Value::as_array).is_some_and(|a| !a.is_empty()))
            .filter_map(|v| v.get("state_key").and_then(Value::as_str).map(str::to_owned)).collect(),
        adhesion: if salon.state() == matrix_sdk::RoomState::Invited { "invite" } else { "join" }.to_owned(),
        salons_communs: enfants.iter().filter_map(json_etat)
            .filter(|v| v.pointer("/content/suggested").and_then(Value::as_bool) == Some(true)
                && v.pointer("/content/via").and_then(Value::as_array).is_some_and(|a| !a.is_empty()))
            .filter_map(|v| v.get("state_key").and_then(Value::as_str).map(str::to_owned)).collect(),
        bibliotheque_espace: etat_unique(salon, StateEventType::from("com.sion.space")).await
            .and_then(|v| v.pointer("/content/board_room_id").and_then(Value::as_str).map(str::to_owned)),
        type_personnalise: chaine(type_personnalise.as_ref().and_then(|v| v.pointer("/content/type"))),
        a_evenement_appel: etat_unique(salon, StateEventType::from("org.matrix.msc3401.call")).await.is_some(),
        membres_appel,
        temoins,
        alias: salon.canonical_alias().map(|a| a.to_string()),
        cree_a: creation.as_ref().and_then(|v| v.get("origin_server_ts")).and_then(Value::as_i64).unwrap_or(0),
        derniere_activite: activite,
        cibles_directes: salon.direct_targets().iter().map(|c| c.to_string()).collect(),
        moi: moi.to_owned(),
        membres_joints,
        membres_historiques,
        profils,
        transcript_parent,
        demandes_acces,
        invite_par,
    })
}

/// Complète l'avatar d'un MP depuis le profil **local** du correspondant.
/// Lecture unique de membre, sans hydratation de liste ni appel réseau : un
/// membre absent du cache laisse la pastille à initiale (on ne révèle jamais
/// l'image d'un autre compte).
async fn completer_avatar_mp(salon: &Room, entrees: &EntreesSalon, classe: &mut Salon, medias: &Medias) {
    if !classe.is_dm || classe.is_space || classe.icon.is_some() {
        return;
    }
    let Some(correspondant) = classe.dm_user_id.as_deref() else { return };
    // Profil déjà lu pour les participants vocaux : on le réutilise.
    if let Some((_, Some(url))) = entrees.profils.get(correspondant) {
        classe.dm_avatar_url = Some(url.clone());
        return;
    }
    let Ok(id) = UserId::parse(correspondant) else { return };
    if let Ok(Some(membre)) = salon.get_member_no_sync(&id).await {
        classe.dm_avatar_url = membre.avatar_url().and_then(|u| medias.url_avatar(u.as_str()));
    }
}

/// La liste des salons rejoints. Un salon illisible est sauté (avec trace)
/// plutôt que de vider toute la barre latérale — comme `safeMapRoomToChannel`.
async fn tous_les_salons(client: &Client, fantomes: &HashSet<OwnedRoomId>, activites: &Activites, horloge: &Horloge, medias: &Medias) -> Vec<Salon> {
    let moi = client.user_id().map(|u| u.to_string()).unwrap_or_default();
    let maintenant = horloge.maintenant_serveur();
    let mut liste = Vec::new();
    for salon in rejoints(client, fantomes) {
        match lire(&salon, &moi, medias, activites.get(salon.room_id().as_str()), horloge).await {
            Ok(entrees) => {
                let mut classe = salons::classer(&entrees, maintenant);
                completer_avatar_mp(&salon, &entrees, &mut classe, medias).await;
                liste.push(classe);
            }
            Err(e) => log::error!("[Sion][matrix] salon ignoré ({}) : {e}", salon.room_id()),
        }
    }
    for salon in client.invited_rooms() {
        // Comme les Espaces, les salons de session de transcription invités
        // sont publiés : GPUI décide de les rejoindre (règle d'auto-acceptation).
        let creation = etat_unique(&salon, StateEventType::RoomCreate).await;
        let contenu = creation.as_ref().and_then(|v| v.get("content"));
        let espace = contenu
            .and_then(|c| c.get("type"))
            .and_then(Value::as_str)
            == Some("m.space");
        let transcription = contenu.and_then(salons::est_salon_transcription).is_some();
        if espace || transcription {
            match lire(&salon, &moi, medias, 0, horloge).await {
                Ok(e) => {
                    let mut classe = salons::classer(&e, maintenant);
                    completer_avatar_mp(&salon, &e, &mut classe, medias).await;
                    liste.push(classe);
                }
                Err(e) => log::warn!("[Sion][matrix] invitation illisible : {e}"),
            }
        }
    }
    liste.sort_by(|a, b| a.id.cmp(&b.id));
    liste
}

/// Invitations acceptées d'office, comme le moteur JS. Une invitation en MP
/// met aussi `m.direct` à jour : sans cela, le prochain « écrire à… » créerait
/// un MP en double.
///
/// Une seule tentative par invitation et par session, comme le JS : une
/// invitation vers un salon banni du serveur (403) échoue à coup sûr, et la
/// retenter à chaque synchro martelait le serveur (vu le 26/09).
async fn accepter_invitations(client: &Client, tentees: &mut HashSet<OwnedRoomId>) {
    for salon in client.invited_rooms() {
        let creation = etat_unique(&salon, StateEventType::RoomCreate).await;
        let contenu = creation.as_ref().and_then(|v| v.get("content"));
        // Une équipe invitée se rejoint explicitement depuis le rail.
        if contenu.and_then(|c| c.get("type")).and_then(Value::as_str) == Some("m.space") { continue; }
        // Un salon de session de transcription n'est jamais rejoint ici : GPUI
        // applique la règle d'auto-acceptation (plan 3.4) et décide.
        if contenu.and_then(salons::est_salon_transcription).is_some() { continue; }
        if !tentees.insert(salon.room_id().to_owned()) {
            continue;
        }
        // L'état d'un salon où l'on est seulement invité est « dépouillé ».
        let directe = salon
            .invite_details()
            .await
            .ok()
            .and_then(|i| match &**i.invitee.event() {
                SyncOrStrippedState::Stripped(ev) => ev.content.is_direct,
                SyncOrStrippedState::Sync(ev) => ev.as_original().and_then(|o| o.content.is_direct),
            })
            .unwrap_or(false);
        // Bornée : rejoindre un salon d'un autre serveur peut traîner des
        // minutes, et la synchro attendrait avec.
        let jointure = match tokio::time::timeout(Duration::from_secs(30), salon.join()).await {
            Ok(r) => r,
            Err(_) => {
                log::warn!("[Sion][matrix] invitation {} : pas de réponse en 30 s, abandonnée", salon.room_id());
                continue;
            }
        };
        match jointure {
            Ok(()) => {
                log::info!("[Sion][matrix] invitation acceptée : {}", salon.room_id());
                if directe {
                    if let Err(e) = salon.set_is_direct(true).await {
                        log::warn!("[Sion][matrix] m.direct non mis à jour pour {} : {e}", salon.room_id());
                    }
                }
            }
            Err(e) => log::error!("[Sion][matrix] invitation {} non acceptée : {e}", salon.room_id()),
        }
    }
}

/// Dernière activité des salons que la carte ne connaît pas encore (premier
/// lancement du moteur sur une session existante, ou appareil neuf) : un seul
/// événement chacun, six salons à la fois. Chaque réponse est notée dès son
/// arrivée : si l'étape est abandonnée en route (voir `borne`), ce qui est
/// acquis le reste.
async fn amorcer_activites(client: &Client, activites: &mut Activites) {
    let a_amorcer: Vec<Room> = client.joined_rooms().into_iter().filter(|s| activites.get(s.room_id().as_str()) == 0).collect();
    let mut reponses = futures_util::stream::iter(a_amorcer)
        .map(|salon| async move {
            let mut options = MessagesOptions::backward();
            options.limit = uint!(1);
            let ts = match tokio::time::timeout(Duration::from_secs(10), salon.messages(options)).await {
                Ok(Ok(lot)) => lot.chunk.iter().find_map(|ev| ev.raw().get_field::<i64>("origin_server_ts").ok().flatten()),
                _ => None,
            };
            (salon.room_id().to_string(), ts)
        })
        .buffer_unordered(6);
    while let Some((salon, ts)) = reponses.next().await {
        if let Some(ts) = ts {
            if activites.noter(&salon, ts) {
                activites.enregistrer();
            }
        }
    }
}

/// Une étape de démarrage qui parle au serveur, bornée : au-delà, on passe
/// — la liste des salons et la synchro n'ont pas à l'attendre (vu le 28/09 :
/// un utilisateur restait sans aucun salon affiché, en ligne et en vocal).
async fn borne<T>(quoi: &str, limite: Duration, etape: impl std::future::Future<Output = T>) -> Option<T> {
    let debut = std::time::Instant::now();
    let resultat = tokio::time::timeout(limite, etape).await;
    match &resultat {
        Err(_) => log::warn!("[Sion][matrix] démarrage : {quoi} abandonné après {} s", limite.as_secs()),
        Ok(_) if debut.elapsed() > Duration::from_secs(2) => {
            log::warn!("[Sion][matrix] démarrage : {quoi} a pris {} ms", debut.elapsed().as_millis())
        }
        Ok(_) => {}
    }
    resultat.ok()
}

async fn publier(client: &Client, fantomes: &HashSet<OwnedRoomId>, activites: &Activites, publication: &Publication) {
    let liste = tous_les_salons(client, fantomes, activites, &publication.horloge, &publication.fils.medias).await;
    publication.salons.send_if_modified(|actuelle| {
        if *actuelle == liste {
            false
        } else {
            *actuelle = liste;
            true
        }
    });
}

pub(crate) fn connecte(client: &Client) -> EtatConnexion {
    EtatConnexion::Connecte {
        utilisateur: client.user_id().map(|u| u.to_string()).unwrap_or_default(),
        appareil: client.device_id().map(|d| d.to_string()).unwrap_or_default(),
        navigateur: client.oauth().client_id().is_some(),
    }
}

/// Lance la boucle de synchro. Elle vit jusqu'à `abort()` (déconnexion).
/// Clés d'appel reçues, puis le signal « synchro arrivée », vers la session
/// vocale. Seules les clés DÉCHIFFRÉES comptent : en clair, n'importe qui
/// pourrait en glisser une.
fn transmettre_rtc(to_device: &[ProcessedToDeviceEvent], rtc: &broadcast::Sender<EvenementRtc>, synchronisations: &broadcast::Sender<()>) {
    for ev in to_device {
        let brut = ev.as_raw();
        if brut.get_field::<String>("type").ok().flatten().as_deref() != Some(crate::rtc::TYPE_CLES) {
            continue;
        }
        match ev {
            ProcessedToDeviceEvent::Decrypted { raw, encryption_info } => {
                let contenu = raw.get_field::<Value>("content").ok().flatten().unwrap_or(Value::Null);
                let _ = rtc.send(EvenementRtc::Cle {
                    expediteur: encryption_info.sender.to_string(),
                    appareil: encryption_info.sender_device.as_ref().map(|d| d.to_string()),
                    contenu,
                });
            }
            _ => log::warn!("[Sion][voix] clé d'appel non chiffrée ou indéchiffrable, ignorée"),
        }
    }
    let _ = rtc.send(EvenementRtc::Synchro);
    let _ = synchronisations.send(());
}

pub(crate) fn demarrer(client: Client, dossier: PathBuf, publication: Publication) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let debut = std::time::Instant::now();
        let mut activites = Activites::charger(dossier.join(FICHIER_ACTIVITE));
        let base = client.homeserver().to_string();
        let mut taches = tokio::task::JoinSet::new();
        let mut suivis = HashMap::new();
        // La liste d'abord, depuis le magasin local : tout ce qui suit parle
        // au serveur et peut traîner.
        let mut fantomes = HashSet::new();
        publier(&client, &fantomes, &activites, &publication).await;
        suivre_les_salons(&client, &fantomes, &publication.fils, &mut taches, &mut suivis);
        log::info!("[Sion][matrix] démarrage : {} salon(s) publié(s)", publication.salons.borrow().len());

        borne("horloge", Duration::from_secs(10), publication.horloge.sonder(&base)).await;
        // Heure du serveur au démarrage : une appartenance plus récente est
        // celle d'un appel rejoint depuis, pas une orpheline.
        let debut_serveur = publication.horloge.maintenant_serveur() - debut.elapsed().as_millis() as i64;
        let mut invitations_tentees = HashSet::new();
        borne("invitations", Duration::from_secs(90), accepter_invitations(&client, &mut invitations_tentees)).await;
        if let Some(f) = borne("salons fantômes", Duration::from_secs(20), chercher_fantomes(&client, HashSet::new())).await {
            fantomes = f;
        }
        borne(
            "appartenances orphelines",
            Duration::from_secs(20),
            crate::voix::liberer_appartenances_orphelines(&client, &rejoints(&client, &fantomes), debut_serveur),
        )
        .await;
        borne("dernières activités", Duration::from_secs(30), amorcer_activites(&client, &mut activites)).await;
        activites.enregistrer();
        publier(&client, &fantomes, &activites, &publication).await;
        suivre_les_salons(&client, &fantomes, &publication.fils, &mut taches, &mut suivis);

        let mut flux = Box::pin(client.sync_stream(reglages(Duration::from_secs(30))).await);
        while let Some(reponse) = flux.next().await {
            match reponse {
                Ok(reponse) => {
                    if !matches!(*publication.etat.borrow(), EtatConnexion::Connecte { .. }) {
                        publication.etat.send_replace(connecte(&client));
                    }
                    let mut change = false;
                    for (salon, maj) in &reponse.rooms.joined {
                        for ev in &maj.timeline.events {
                            if let Ok(Some(ts)) = ev.raw().get_field::<i64>("origin_server_ts") {
                                change |= activites.noter(salon.as_str(), ts);
                            }
                        }
                    }
                    if change {
                        activites.enregistrer();
                    }
                    transmettre_rtc(&reponse.to_device, &publication.rtc, &publication.synchronisations);
                    // Le magasin a déjà intégré la réponse : une relecture
                    // lancée sur ce signal voit les nouveaux membres.
                    for salon in salons_aux_membres_changes(&reponse) {
                        let _ = publication.membres.send(salon);
                    }
                    accepter_invitations(&client, &mut invitations_tentees).await;
                    if publication.horloge.perimee() {
                        borne("horloge", Duration::from_secs(10), publication.horloge.sonder(&base)).await;
                        // Même cadence (10 min) pour les salons fantômes.
                        let precedents = fantomes.clone();
                        fantomes = borne("salons fantômes", Duration::from_secs(20), chercher_fantomes(&client, fantomes))
                            .await
                            .unwrap_or(precedents);
                    }
                    publier(&client, &fantomes, &activites, &publication).await;
                    suivre_les_salons(&client, &fantomes, &publication.fils, &mut taches, &mut suivis);
                }
                Err(e) => {
                    log::warn!("[Sion][matrix] synchro : {e}");
                    publication.etat.send_replace(EtatConnexion::Erreur { message: e.to_string() });
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use matrix_sdk::ruma::events::AnySyncStateEvent;
    use matrix_sdk::ruma::serde::Raw;

    fn etat(type_: &str) -> Raw<AnySyncStateEvent> {
        serde_json::from_value(serde_json::json!({
            "type": type_, "state_key": "", "event_id": "$e", "sender": "@a:hs",
            "origin_server_ts": 1, "content": {}
        }))
        .unwrap()
    }

    #[test]
    fn seuls_les_adhesions_et_les_niveaux_relisent_les_membres() {
        assert!(change_les_membres(etat("m.room.member").get_field("type")));
        assert!(change_les_membres(etat("m.room.power_levels").get_field("type")));
        assert!(!change_les_membres(etat("m.room.topic").get_field("type")));
        assert!(!change_les_membres(etat("m.room.name").get_field("type")));
    }

    #[test]
    fn une_synchro_signale_le_salon_dont_un_membre_arrive() {
        let mut reponse = matrix_sdk::sync::SyncResponse::default();
        let arrivee = matrix_sdk::ruma::owned_room_id!("!arrivee:hs");
        let calme = matrix_sdk::ruma::owned_room_id!("!calme:hs");
        let mut maj = matrix_sdk::sync::JoinedRoomUpdate::default();
        maj.state = matrix_sdk::sync::State::After(vec![etat("m.room.member")]);
        reponse.rooms.joined.insert(arrivee, maj);
        let mut maj = matrix_sdk::sync::JoinedRoomUpdate::default();
        maj.state = matrix_sdk::sync::State::Before(vec![etat("m.room.topic")]);
        reponse.rooms.joined.insert(calme, maj);
        assert_eq!(salons_aux_membres_changes(&reponse), vec!["!arrivee:hs".to_owned()]);
    }
}
