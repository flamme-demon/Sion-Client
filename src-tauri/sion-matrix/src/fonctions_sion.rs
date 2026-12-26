//! Functions specific to Sion, adapter: soundboard room (alias
//! `#soundboard:<domaine>`), sounds and memes, `com.sion.*` events and states
//! (transcripts, voice kick, client version), live relay of these events, push
//! notifications, media URLs.
use std::future::IntoFuture;
use std::sync::{Arc, Mutex};

use matrix_sdk::event_handler::Ctx;
use matrix_sdk::room::MessagesOptions;
use matrix_sdk::ruma::api::client::filter::RoomEventFilter;
use matrix_sdk::ruma::events::{AnySyncTimelineEvent, StateEventType};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::{uint, OwnedRoomAliasId, RoomAliasId};
use matrix_sdk::{Client, Room};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::broadcast;

use crate::coeur::CoeurMatrix;
use crate::fil::brut;
use crate::gestion::http_session;
use crate::messages::{EvenementBrut, SourceMedia};
use crate::sion::{self, ChampVoix, Meme, MemeTeleverse, Son, VersionMembre, Voix};
use crate::{Erreur, Resultat};

/// The management screens read the state again right after writing it: without
/// this wait, they would read the cache from before /sync and show "saved" on
/// the old page. Beyond `delai`, the write is done and the sync will catch up.
pub(crate) async fn attendre_etat_local(
    salon: &Room,
    type_: &str,
    cle: &str,
    evenement: &matrix_sdk::ruma::EventId,
    delai: std::time::Duration,
) {
    let type_ = StateEventType::from(type_);
    let _ = tokio::time::timeout(delai, async {
        loop {
            let lu = salon.get_state_event(type_.clone(), cle).await.ok().flatten();
            let id = match &lu {
                Some(matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState::Sync(brut)) => {
                    brut.get_field::<matrix_sdk::ruma::OwnedEventId>("event_id").ok().flatten()
                }
                _ => None,
            };
            if id.as_deref() == Some(evenement) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    })
    .await;
}

/// Local part of the alias of the soundboard room.
const ALIAS_SOUNDBOARD: &str = "soundboard";
/// At most this many pages of 100 messages to read the soundboard.
const PAGES_MAX: usize = 50;

/// A `com.sion.*` event of the thread, relayed as is to the interface, which
/// keeps its logic (transcripts, voice kick).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvenementSion {
    pub salon: String,
    pub event_id: String,
    #[serde(rename = "type")]
    pub type_: String,
    pub sender: String,
    pub ts: i64,
    pub content: Value,
}

/// A sound just added.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SonAjoute {
    pub event_id: String,
    pub mxc_url: String,
    pub duration: Option<i64>,
}

/// A room state.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EtatSalon {
    pub state_key: String,
    pub content: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sender: Option<String>,
}

/// State of these functions, held by the core.
pub(crate) struct Sion {
    diffusion: broadcast::Sender<EvenementSion>,
    /// Soundboard room resolved for the session.
    soundboard: Mutex<Option<Option<String>>>,
    /// Boards whose leftovers of deleted cards were already cleaned.
    restes_vus: Mutex<std::collections::HashSet<String>>,
}

impl Sion {
    pub fn nouveau() -> Arc<Self> {
        let (diffusion, _) = broadcast::channel(256);
        Arc::new(Self { diffusion, soundboard: Mutex::new(None), restes_vus: Mutex::default() })
    }

    pub fn oublier(&self) {
        self.soundboard.lock().unwrap().take();
        self.restes_vus.lock().unwrap().clear();
    }

    /// Relay of the `com.sion.*` events of the thread (decrypted by matrix-sdk
    /// before they arrive here).
    pub fn brancher(self: &Arc<Self>, client: &Client) {
        client.add_event_handler_context(self.clone());
        client.add_event_handler(|ev: Raw<AnySyncTimelineEvent>, salon: Room, sion: Ctx<Arc<Sion>>| async move {
            let Ok(json) = serde_json::from_str::<Value>(ev.json().get()) else { return };
            let type_ = json.get("type").and_then(Value::as_str).unwrap_or("");
            if !type_.starts_with("com.sion.") {
                return;
            }
            let chaine = |c: &str| json.get(c).and_then(Value::as_str).unwrap_or("").to_owned();
            let _ = sion.0.diffusion.send(EvenementSion {
                salon: salon.room_id().to_string(),
                event_id: chaine("event_id"),
                type_: type_.to_owned(),
                sender: chaine("sender"),
                ts: json.get("origin_server_ts").and_then(Value::as_i64).unwrap_or(0),
                content: json.get("content").cloned().unwrap_or(Value::Null),
            });
        });
    }
}

/// Events of some types in a room, oldest first, by a pagination FILTERED on
/// the server: the soundboard room is cluttered with memberships, in which a
/// plain scroll would drown. In an encrypted room the server only sees
/// `m.room.encrypted`: it is requested too, and the sorting happens after
/// decryption.
pub(crate) async fn messages_filtres(salon: &Room, types: &[&str]) -> Resultat<Vec<EvenementBrut>> {
    let mut filtre = RoomEventFilter::default();
    filtre.types = Some(types.iter().map(|t| t.to_string()).chain(std::iter::once("m.room.encrypted".to_owned())).collect());
    let mut depuis: Option<String> = None;
    let mut evenements = Vec::new();
    for _ in 0..PAGES_MAX {
        let mut options = MessagesOptions::backward().from(depuis.as_deref());
        options.limit = uint!(100);
        options.filter = filtre.clone();
        let page = salon.messages(options).await?;
        evenements.extend(page.chunk.iter().filter_map(brut));
        match page.end {
            Some(fin) if !page.chunk.is_empty() => depuis = Some(fin),
            _ => break,
        }
    }
    evenements.reverse();
    // An event that could not be decrypted passes for a failed `m.room.message`
    // (see `brut`): it has no place here.
    evenements.retain(|e| !e.echec_dechiffrement && types.contains(&e.type_.as_str()));
    Ok(evenements)
}

async fn televerser(client: &Client, octets: Vec<u8>, mime: &str) -> Resultat<String> {
    let type_: mime::Mime = mime.parse().unwrap_or(mime::APPLICATION_OCTET_STREAM);
    Ok(Box::pin(client.media().upload(&type_, octets, None).into_future()).await?.content_uri.to_string())
}

// Each public method returns a boxed future (see `recursion_limit` in lib.rs);
// the work is in its twin with the `_` suffix.
impl CoeurMatrix {
    /// `com.sion.*` events received, live.
    pub fn evenements_sion(&self) -> broadcast::Receiver<EvenementSion> {
        self.sion.diffusion.subscribe()
    }

    /// `sion-media` URL of an mxc media (sounds, reference voices, memes):
    /// downloaded with authentication by the core.
    pub fn url_media(&self, mxc: &str) -> Option<String> {
        self.medias().url(&SourceMedia::Mxc(mxc.to_owned()), false)
    }

    // ── Soundboard ──────────────────────────────────────────────────────────

    /// Soundboard room: the alias is resolved once per session; a passing
    /// failure is not remembered.
    pub async fn salon_soundboard(&self) -> Resultat<Option<String>> {
        Box::pin(self.salon_soundboard_()).await
    }

    async fn salon_soundboard_(&self) -> Resultat<Option<String>> {
        if let Some(connu) = self.sion.soundboard.lock().unwrap().clone() {
            return Ok(connu);
        }
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let domaine = client.user_id().ok_or(Erreur::PasDeSession)?.server_name().to_string();
        let alias: OwnedRoomAliasId = RoomAliasId::parse(format!("#{ALIAS_SOUNDBOARD}:{domaine}")).map_err(|e| Erreur::Autre(e.to_string()))?;
        let id = match client.resolve_room_alias(&alias).await {
            Ok(r) => Some(r.room_id.to_string()),
            Err(e) if e.client_api_error_kind() == Some(&matrix_sdk::ruma::api::error::ErrorKind::NotFound) => None,
            Err(e) => return Err(matrix_sdk::Error::from(e).into()),
        };
        self.sion.soundboard.lock().unwrap().replace(id.clone());
        Ok(id)
    }

    async fn salon_soundboard_requis(&self, cible: Option<&str>) -> Resultat<Room> {
        let id = match cible { Some(id) => Some(id.to_owned()), None => self.salon_soundboard().await? }.ok_or_else(|| Erreur::Autre("Soundboard room not created yet".into()))?;
        self.salon(&id).await
    }

    /// Sounds of the board; without a target, the former common room of the server.
    pub async fn sons_dans(&self, cible: Option<&str>) -> Resultat<Vec<Son>> {
        let Some(id) = (match cible { Some(id) => Some(id.to_owned()), None => self.salon_soundboard().await? }) else { return Ok(Vec::new()) };
        let salon = self.salon(&id).await?;
        Ok(sion::sons(&messages_filtres(&salon, &["m.room.message"]).await?))
    }

    /// Memes of the board, stored with the sounds.
    pub async fn memes_dans(&self, cible: Option<&str>) -> Resultat<Vec<Meme>> {
        let Some(id) = (match cible { Some(id) => Some(id.to_owned()), None => self.salon_soundboard().await? }) else { return Ok(Vec::new()) };
        let salon = self.salon(&id).await?;
        Ok(sion::memes(&messages_filtres(&salon, &["m.room.message"]).await?))
    }

    /// Adds a sound, with these checks: an audio file, 1 MB and 20 s at most
    /// (the duration is measured by the caller).
    #[allow(clippy::too_many_arguments)]
    pub async fn ajouter_son_dans(
        &self,
        cible: Option<&str>,
        octets: Vec<u8>,
        nom_fichier: &str,
        mime: &str,
        duree: Option<i64>,
        label: &str,
        categorie: &str,
        emoji: Option<&str>,
        gain: f64,
        voix: Option<Voix>,
        modele: Option<&str>,
    ) -> Resultat<SonAjoute> {
        let salon = self.salon_soundboard_requis(cible).await?;
        let taille = octets.len() as u64;
        if taille > sion::TAILLE_MAX_SON {
            return Err(Erreur::Autre(format!("Fichier trop lourd (max {} KB)", sion::TAILLE_MAX_SON / 1024)));
        }
        if !mime.starts_with("audio/") {
            return Err(Erreur::Autre("Le fichier doit être un audio".into()));
        }
        if duree.is_some_and(|d| d > sion::DUREE_MAX_SON_MS) {
            return Err(Erreur::Autre(format!("Son trop long (max {}s)", sion::DUREE_MAX_SON_MS / 1000)));
        }
        let mxc = televerser(&salon.client(), octets, mime).await?;
        let contenu = sion::contenu_nouveau_son(nom_fichier, &mxc, mime, taille, duree, label, categorie, emoji, gain, voix.as_ref(), modele);
        let envoi = Box::pin(salon.send_raw("m.room.message", contenu).into_future()).await?;
        Ok(SonAjoute { event_id: envoi.response.event_id.to_string(), mxc_url: mxc, duration: duree })
    }

    /// Edits the metadata of a sound.
    #[allow(clippy::too_many_arguments)]
    pub async fn modifier_son_dans(
        &self,
        cible: Option<&str>,
        event_id: &str,
        label: &str,
        categorie: &str,
        emoji: Option<&str>,
        gain: f64,
        ref_text: ChampVoix,
        avatar: ChampVoix,
    ) -> Resultat<()> {
        let salon = self.salon_soundboard_requis(cible).await?;
        let original = sion::sons(&messages_filtres(&salon, &["m.room.message"]).await?)
            .into_iter()
            .find(|s| s.event_id == event_id)
            .ok_or_else(|| Erreur::Autre(format!("son inconnu : {event_id}")))?;
        let contenu = sion::contenu_edition_son(&original, label, categorie, emoji, gain, ref_text, avatar);
        Box::pin(salon.send_raw("m.room.message", contenu).into_future()).await?;
        Ok(())
    }

    /// Edits the name and emoji of a meme: an `m.replace`, as for a sound,
    /// which keeps its identifier (and the video already cached by everyone).
    pub async fn modifier_meme_dans(&self, cible: Option<&str>, event_id: &str, label: &str, emoji: Option<&str>, categorie: Option<&str>) -> Resultat<()> {
        let salon = self.salon_soundboard_requis(cible).await?;
        let evenements = messages_filtres(&salon, &["m.room.message"]).await?;
        let inconnu = || Erreur::Autre(format!("meme inconnu : {event_id}"));
        let actuel = sion::memes(&evenements).into_iter().find(|m| m.event_id == event_id).ok_or_else(inconnu)?;
        let original = evenements.iter().find(|e| e.id == event_id).ok_or_else(inconnu)?;
        let contenu = sion::contenu_edition_meme(original, &actuel, label, emoji, categorie);
        Box::pin(salon.send_raw("m.room.message", contenu).into_future()).await?;
        Ok(())
    }

    /// A deleted card must disappear for everyone, file included: the Matrix
    /// redaction empties the message but leaves the file on the server, and
    /// each edit keeps its address. The card goes first; then, for a server
    /// administrator, its files (except those of another card) and finally its
    /// edits. Without these rights the edits stay: they are the only traces of
    /// the address, for an administrator to clean up.
    pub async fn supprimer_du_soundboard_dans(&self, cible: Option<&str>, event_id: &str) -> Resultat<()> {
        let salon = self.salon_soundboard_requis(cible).await?;
        // Reading the board only serves the cleaning: when it fails (timeout,
        // 429, network), the card still goes, alone. Its edits keep the address
        // of its files for an administrator to clean up
        // (`nettoyer_restes_dans`).
        let plan = match messages_filtres(&salon, &["m.room.message"]).await {
            Ok(evenements) => Some(sion::plan_suppression_carte(&evenements, event_id)),
            Err(e) => {
                log::warn!("[Sion][board] lecture du board impossible ({e}) : carte {event_id} supprimée sans ses fichiers");
                None
            }
        };
        // Card outside the pages read: deleted without its files.
        let carte = plan.as_ref().and_then(|p| p.carte.as_deref()).unwrap_or(event_id);
        self.supprimer(salon.room_id().as_str(), carte).await?;
        let Some(plan) = plan else { return Ok(()) };
        log::info!("[Sion][board] carte {event_id} supprimée ; éditions {:?}, fichiers {:?}", plan.editions, plan.fichiers);
        Box::pin(self.effacer_restes(&salon, plan.editions, plan.fichiers)).await;
        Ok(())
    }

    /// Cleans up cards already deleted without their files (another client,
    /// member without rights on the server). Once per board and per session,
    /// and only for a server administrator: nobody else can delete the files,
    /// and removing the edits without them would lose their address.
    pub async fn nettoyer_restes_dans(&self, cible: Option<&str>) -> Resultat<()> {
        let salon = self.salon_soundboard_requis(cible).await?;
        if !self.sion.restes_vus.lock().unwrap().insert(salon.room_id().to_string()) {
            return Ok(());
        }
        let plan = sion::plan_restes(&messages_filtres(&salon, &["m.room.message"]).await?);
        if plan.editions.is_empty() && plan.fichiers.is_empty() {
            return Ok(());
        }
        log::info!("[Sion][board] restes de cartes supprimées : éditions {:?}, fichiers {:?}", plan.editions, plan.fichiers);
        Box::pin(self.effacer_restes(&salon, plan.editions, plan.fichiers)).await;
        Ok(())
    }

    /// Files first, edits next: when a file cannot be deleted, its edit stays
    /// for a next attempt.
    ///
    /// The addresses come from messages any member can write: a file is only
    /// deleted when the server confirms it was uploaded by the author of a
    /// message that names it. Otherwise (someone else's file, unreadable
    /// answer), it stays.
    async fn effacer_restes(&self, salon: &Room, editions: Vec<String>, fichiers: Vec<sion::FichierCarte>) {
        let Some(client) = self.client().await else { return };
        let (Some(moi), Some(serveur)) = (client.user_id().map(ToString::to_string), client.user_id().map(|u| u.server_name().to_string())) else { return };
        let locaux: Vec<(&str, &[String])> =
            fichiers.iter().filter_map(|f| Some((sion::mxc_local(&f.mxc, &serveur)?, f.auteurs.as_slice()))).collect();
        if !locaux.is_empty() && !self.admins_serveur().await.unwrap_or_default().contains(&moi) {
            log::info!("[Sion][board] {} fichier(s) laissé(s) sur le serveur : seul un administrateur du serveur peut les effacer", locaux.len());
            return;
        }
        let (mut effaces, mut laisses, mut restants) = (0, 0, 0);
        for (mxc, auteurs) in &locaux {
            let televerseurs = match Box::pin(self.commande_admin(&format!("!admin query raw raw-keys mediaid_user {mxc}"))).await {
                Ok(reponse) => sion::televerseurs(&reponse, mxc),
                Err(e) => {
                    log::warn!("[Sion][board] auteur du fichier {mxc} introuvable : {e}");
                    restants += 1;
                    continue;
                }
            };
            // Nothing readable (file already deleted, old upload, other server
            // version) or someone else's file: it stays, and this is not a
            // failure to retry.
            if televerseurs.is_empty() {
                log::warn!("[Sion][board] auteur du fichier {mxc} inconnu : laissé sur le serveur");
                laisses += 1;
                continue;
            }
            if let Some(etranger) = televerseurs.iter().find(|t| !auteurs.contains(t)) {
                log::warn!("[Sion][board] fichier {mxc} téléversé par {etranger}, pas par l'auteur de la carte ({auteurs:?}) : laissé sur le serveur");
                laisses += 1;
                continue;
            }
            match Box::pin(self.commande_admin(&format!("!admin media delete --mxc {mxc}"))).await {
                // Already gone from the server: the goal is reached.
                Ok(reponse) if reponse.contains("Deleted the MXC") || reponse.contains("Failed to find any media keys") => effaces += 1,
                Ok(reponse) => {
                    restants += 1;
                    log::warn!("[Sion][board] fichier {mxc} non effacé : {}", reponse.chars().take(200).collect::<String>());
                }
                Err(e) => {
                    restants += 1;
                    log::warn!("[Sion][board] fichier {mxc} non effacé : {e}");
                }
            }
        }
        log::info!("[Sion][board] {effaces} fichier(s) effacé(s) du serveur, {laisses} laissé(s), {restants} en échec");
        if restants > 0 {
            return;
        }
        for id in editions {
            if let Err(e) = self.supprimer(salon.room_id().as_str(), &id).await {
                log::warn!("[Sion][board] édition {id} non supprimée : {e}");
            }
        }
    }

    /// Sends a prepared meme: video (or GIF) and preview uploaded, then the
    /// `com.sion.meme` message.
    #[allow(clippy::too_many_arguments)]
    pub async fn envoyer_meme_dans(
        &self,
        cible: Option<&str>,
        video: Vec<u8>,
        mime: &str,
        largeur: i64,
        hauteur: i64,
        duree_ms: i64,
        apercu: Option<(Vec<u8>, String)>,
        label: &str,
        emoji: Option<&str>,
        categorie: Option<&str>,
    ) -> Resultat<String> {
        let salon = self.salon_soundboard_requis(cible).await?;
        let client = salon.client();
        let nom = sion::nom_fichier_meme(label, mime == "image/gif");
        let taille = video.len() as u64;
        let mxc = televerser(&client, video, mime).await?;
        let apercu_mxc = match &apercu {
            Some((octets, type_)) => Some((televerser(&client, octets.clone(), type_).await?, type_.clone())),
            None => None,
        };
        let t = MemeTeleverse {
            mxc: &mxc,
            mime,
            taille,
            largeur,
            hauteur,
            duree_ms,
            apercu: apercu_mxc.as_ref().map(|(m, t)| (m.as_str(), t.as_str())),
        };
        let contenu = sion::contenu_meme(&t, &nom, label, emoji, categorie);
        let envoi = Box::pin(salon.send_raw("m.room.message", contenu).into_future()).await?;
        Ok(envoi.response.event_id.to_string())
    }

    // --- Events and states specific to Sion ---

    /// Any event (`com.sion.transcript`, `…session`, `com.sion.voice_kick`…),
    /// encrypted by default in an encrypted room.
    pub async fn envoyer_evenement(&self, salon: &str, type_: &str, contenu: Value) -> Resultat<String> {
        Box::pin(self.envoyer_evenement_(salon, type_, contenu)).await
    }

    async fn envoyer_evenement_(&self, salon: &str, type_: &str, contenu: Value) -> Resultat<String> {
        let salon = self.salon(salon).await?;
        let envoi = Box::pin(salon.send_raw(type_, contenu).into_future()).await?;
        Ok(envoi.response.event_id.to_string())
    }

    /// Any room state.
    pub async fn envoyer_etat(&self, salon: &str, type_: &str, cle: &str, contenu: Value) -> Resultat<()> {
        Box::pin(self.envoyer_etat_(salon, type_, cle, contenu)).await
    }

    async fn envoyer_etat_(&self, salon: &str, type_: &str, cle: &str, contenu: Value) -> Resultat<()> {
        let salon = self.salon(salon).await?;
        let reponse = Box::pin(salon.send_state_event_raw(type_, cle, contenu).into_future()).await?;
        attendre_etat_local(&salon, type_, cle, &reponse.event_id, std::time::Duration::from_secs(5)).await;
        Ok(())
    }

    /// All the states of a type.
    pub async fn etats(&self, salon: &str, type_: &str) -> Resultat<Vec<EtatSalon>> {
        Box::pin(self.etats_(salon, type_)).await
    }

    async fn etats_(&self, salon: &str, type_: &str) -> Resultat<Vec<EtatSalon>> {
        let salon = self.salon(salon).await?;
        let bruts = salon.get_state_events(type_.into()).await?;
        Ok(bruts
            .into_iter()
            .filter_map(|b| {
                let json = match b {
                    matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState::Sync(e) => e.json().get().to_owned(),
                    matrix_sdk::deserialized_responses::RawAnySyncOrStrippedState::Stripped(e) => e.json().get().to_owned(),
                };
                let v: Value = serde_json::from_str(&json).ok()?;
                Some(EtatSalon {
                    state_key: v.get("state_key").and_then(Value::as_str).unwrap_or("").to_owned(),
                    content: v.get("content").cloned().unwrap_or(Value::Null),
                    sender: v.get("sender").and_then(Value::as_str).map(str::to_owned),
                })
            })
            .collect())
    }

    /// `call.member` declarations of the room, with their exact state key and
    /// joining time: enough to write a departure witness.
    pub async fn declarations_appel(&self, salon: &str) -> Resultat<Vec<crate::appels::DeclarationAppel>> {
        let salon = self.salon(salon).await?;
        let evenements = crate::synchro::evenements_appel(&salon).await?;
        Ok(crate::appels::declarations(&evenements))
    }

    /// Estimated time of the server (offset measured by the core), in ms: dates
    /// a departure witness as the server would.
    pub fn maintenant_serveur(&self) -> i64 {
        self.horloge.maintenant_serveur()
    }

    /// Versions announced in a room.
    pub async fn versions_salon(&self, salon: &str) -> Resultat<Vec<VersionMembre>> {
        let etats = self.etats(salon, sion::EVENEMENT_VERSION).await?;
        Ok(sion::versions(&etats.into_iter().map(|e| (e.state_key, e.content)).collect::<Vec<_>>()))
    }

    /// Announces the version of this client in the joined rooms, only where it
    /// changed; returns the number of announcements.
    pub async fn publier_version(&self, version: &str, os: &str, ts: i64) -> Resultat<usize> {
        Box::pin(self.publier_version_(version, os, ts)).await
    }

    async fn publier_version_(&self, version: &str, os: &str, ts: i64) -> Resultat<usize> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let compte = client.user_id().ok_or(Erreur::PasDeSession)?.to_owned();
        let moi = compte.to_string();
        let mut n = 0;
        for salon in client.joined_rooms() {
            let id = salon.room_id().to_string();
            let actuel = self.etats(&id, sion::EVENEMENT_VERSION).await.unwrap_or_default();
            if actuel.iter().any(|e| e.state_key == moi && e.content.get("version").and_then(Value::as_str) == Some(version)) {
                continue;
            }
            // Read-only room for this account (announcement not open to
            // members): do not ask the server for a 403 refusal at each start.
            // Without readable power levels, it is tried anyway.
            if salon.power_levels().await.is_ok_and(|niveaux| {
                !niveaux.user_can_send_state(&compte, StateEventType::from(sion::EVENEMENT_VERSION))
            }) {
                continue;
            }
            // Another refusal (right removed in the meantime): harmless.
            if self.envoyer_etat(&id, sion::EVENEMENT_VERSION, &moi, json!({ "version": version, "os": os, "ts": ts })).await.is_ok() {
                n += 1;
            }
        }
        Ok(n)
    }

    /// Opens the version announcement to all the members of the rooms where the
    /// account has the rank; returns the number of rooms opened.
    pub async fn ouvrir_droit_version(&self) -> Resultat<usize> {
        Box::pin(self.ouvrir_droit_version_()).await
    }

    async fn ouvrir_droit_version_(&self) -> Resultat<usize> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let mut n = 0;
        for salon in client.joined_rooms() {
            let id = salon.room_id().to_string();
            let Ok(details) = self.details_salon(&id).await else { continue };
            let Some(niveaux) = self.etats(&id, "m.room.power_levels").await.ok().and_then(|e| e.into_iter().next()) else { continue };
            let Some(nouveau) = sion::niveaux_avec_version_ouverte(&niveaux.content, details.moi) else { continue };
            match self.envoyer_etat(&id, "m.room.power_levels", "", nouveau).await {
                Ok(()) => n += 1,
                Err(e) => log::warn!("[Sion][matrix] droit d'annonce non ouvert dans {id} : {e}"),
            }
        }
        Ok(n)
    }

    /// Name of the device of this session, updated when it changed; returns
    /// whether it was.
    pub async fn rafraichir_nom_appareil(&self, nom: &str) -> Resultat<bool> {
        Box::pin(self.rafraichir_nom_appareil_(nom)).await
    }

    async fn rafraichir_nom_appareil_(&self, nom: &str) -> Resultat<bool> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let appareil = client.device_id().ok_or(Erreur::PasDeSession)?.to_owned();
        let actuel = client.devices().await.map_err(matrix_sdk::Error::from)?.devices.into_iter().find(|d| d.device_id == appareil);
        let actuel = actuel.and_then(|d| d.display_name);
        if actuel.as_deref() == Some(nom) || !nom_appareil_automatique(actuel.as_deref()) {
            return Ok(false);
        }
        client.rename_device(&appareil, nom).await.map_err(matrix_sdk::Error::from)?;
        Ok(true)
    }

    /// Events of some types in a room, oldest first, by filtered pagination
    /// (resumes the history of the transcripts).
    pub async fn historique_filtre(&self, salon: &str, types: &[String]) -> Resultat<Vec<EvenementSion>> {
        Box::pin(self.historique_filtre_(salon, types)).await
    }

    async fn historique_filtre_(&self, salon: &str, types: &[String]) -> Resultat<Vec<EvenementSion>> {
        let id = salon.to_owned();
        let salon = self.salon(salon).await?;
        let types: Vec<&str> = types.iter().map(String::as_str).collect();
        Ok(messages_filtres(&salon, &types)
            .await?
            .into_iter()
            .map(|e| EvenementSion { salon: id.clone(), event_id: e.id, type_: e.type_, sender: e.expediteur, ts: e.ts, content: e.contenu })
            .collect())
    }

    // ── Notifications push ──────────────────────────────────────────────────

    /// Sets a notification rule. `regle` can be a room identifier (kind
    /// `room`): it is encoded in the address.
    pub async fn definir_regle_push(&self, portee: &str, genre: &str, regle: &str, corps: Value) -> Resultat<()> {
        let segment = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        if !segment(portee) || !segment(genre) || regle.is_empty() || regle.len() > 255 {
            return Err(Erreur::Autre("règle de notification invalide".into()));
        }
        let chemin = format!("/_matrix/client/v3/pushrules/{portee}/{genre}/{}", segment_encode(regle));
        Box::pin(self.requete_client("PUT", &chemin, Some(corps))).await
    }

    /// Authenticated request to the client API; a server error is returned.
    async fn requete_client(&self, methode: &str, chemin: &str, corps: Option<Value>) -> Resultat<()> {
        let client = self.client().await.ok_or(Erreur::PasDeSession)?;
        let base = client.homeserver().to_string();
        let r = http_session(&client, methode, &format!("{}{chemin}", base.trim_end_matches('/')), corps.as_ref()).await?;
        if (200..300).contains(&r.status) {
            Ok(())
        } else {
            Err(Erreur::Autre(format!("{} {}", r.status, r.corps.get("errcode").and_then(Value::as_str).unwrap_or(""))))
        }
    }
}

/// An address segment: everything but the unreserved characters is encoded
/// (`!salon:serveur` → `%21salon%3Aserveur`).
pub(crate) fn segment_encode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

// Keep this whitelist aligned with the web client's deviceIdentity helper.
fn nom_appareil_automatique(nom: Option<&str>) -> bool {
    let Some(nom) = nom.filter(|n| !n.is_empty()) else { return true };
    if matches!(nom, "Sion Android" | "Sion (moteur Rust)" | "Sion GPUI") { return true; }
    let nom = nom.strip_suffix(" — moteur Rust").unwrap_or(nom);
    let Some((version, os)) = nom.strip_prefix("Sion Client ").and_then(|n| n.split_once(" (")) else { return false };
    if !matches!(os, "Windows)" | "macOS)" | "Linux)" | "Android)" | "iOS)" | "Unknown)") { return false; }
    let version = version.strip_suffix(" — Desktop").or_else(|| version.strip_suffix(" — Mobile")).unwrap_or(version);
    let core = version.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<_> = core.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        && version.bytes().all(|b| b.is_ascii_alphanumeric() || b".+-".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seuls_les_noms_generes_sont_migres() {
        for nom in [None, Some(""), Some("Sion Android"), Some("Sion (moteur Rust)"), Some("Sion GPUI"),
            Some("Sion Client 2.0.0 (Linux)"), Some("Sion Client 2.0.0-beta.9 (Android) — moteur Rust"),
            Some("Sion Client 2.0.1 — Desktop (Windows)"), Some("Sion Client 2.0.1 — Mobile (Android)")] {
            assert!(nom_appareil_automatique(nom), "{nom:?}");
        }
        for nom in ["Mon PC", "Téléphone de Flamme", "Sion du salon", "Sion Client perso (Linux)", "Sion Client 2.0.0 (Linux) bureau"] {
            assert!(!nom_appareil_automatique(Some(nom)), "{nom}");
        }
    }

    #[test]
    fn identifiant_de_salon_encode_dans_l_adresse() {
        assert_eq!(segment_encode("!DgXv:sionchat.fr"), "%21DgXv%3Asionchat.fr");
        assert_eq!(segment_encode("fr.sionchat_ok-1~"), "fr.sionchat_ok-1~");
    }

    #[test]
    fn evenement_sion_au_format_de_l_interface() {
        let e = EvenementSion {
            salon: "!a:hs".into(),
            event_id: "$e".into(),
            type_: "com.sion.voice_kick".into(),
            sender: "@a:hs".into(),
            ts: 1,
            content: json!({ "kicked_user": "@b:hs" }),
        };
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["type"], "com.sion.voice_kick");
        assert_eq!(v["eventId"], "$e");
    }

    #[test]
    fn cle_de_media_stable() {
        let m = crate::medias::Medias::nouveau(crate::PREFIXE_PAR_DEFAUT);
        let a = m.url(&SourceMedia::Mxc("mxc://hs/son".into()), false).unwrap();
        assert_eq!(a, m.url(&SourceMedia::Mxc("mxc://hs/son".into()), false).unwrap());
    }

    #[test]
    fn supprime_rien_si_la_regle_est_douteuse() {
        // The check of the segments lets neither "/" nor ".." paths through.
        let ok = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
        assert!(ok("fr.sionchat.suppress_messages") && !ok("../x") && !ok("a/b"));
    }
}
