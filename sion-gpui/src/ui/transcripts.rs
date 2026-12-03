//! Transcription des salons vocaux — modèle d'état et interface.
//!
//! Tauri (`src/components/chat/TranscriptPanel.tsx`) organise le module autour
//! de la session : onglets Direct/Historique, une seule action utile par état,
//! historique séparé (liste puis détail) et corpus toujours limité à la
//! session regardée. Ce module porte les mêmes règles à partir des événements
//! Matrix durables (`com.sion.transcript.session` pour le cycle de vie,
//! `com.sion.transcript` pour les segments), sans toucher au moteur ASR.

use super::*;
use sion_matrix::EvenementSion;

pub(super) const TRANSCRIPT_TYPE: &str = "com.sion.transcript";
pub(super) const SESSION_TYPE: &str = "com.sion.transcript.session";
/// Limite de fraîcheur d'un `start` pour devenir la session courante, comme
/// `SESSION_FRESHNESS_MS` (Tauri) et la reconstruction de `voice.rs`.
const FRESHNESS_MS: i64 = 12 * 3600 * 1000;
const MAX_EVENTS: usize = 2000;
/// Vue « anciens segments sans session » : identifiant vide, jamais un id de
/// session réel.
pub(super) const LEGACY_SESSION: &str = "";

/// Corrélation de la demande d'historique. L'UI alloue un id monotone, une
/// seule demande est en vol, et toute réponse qui ne porte pas exactement le
/// couple (id, salon) courant est ignorée : un salon rouvert, un changement de
/// compte ou un essai plus récent rendent les réponses précédentes caduques.
/// Un échec laisse le cache intact et un état retentable.
#[derive(Clone, Debug, Default)]
pub(super) struct TranscriptHistory {
    pending: Option<(u64, String)>,
    error: Option<(String, String)>,
}

impl TranscriptHistory {
    /// Ouvrir le module ou entrer en vocal ne redemande pas un historique déjà
    /// en vol pour ce salon ; un échec, lui, reste retentable.
    pub(super) fn needs_request(&self, room: &str) -> bool {
        self.pending
            .as_ref()
            .is_none_or(|(_, pending_room)| pending_room != room)
    }

    pub(super) fn begin(&mut self, request: u64, room: &str) -> bool {
        if !self.needs_request(room) {
            return false;
        }
        self.pending = Some((request, room.to_owned()));
        self.error = None;
        true
    }

    /// Accepte uniquement la réponse de la demande courante. Le résultat est
    /// rendu à l'appelant seulement dans ce cas ; sinon `None`, sans toucher au
    /// chargement ni au cache.
    pub(super) fn resolve(
        &mut self,
        request: u64,
        room: &str,
        result: Result<Vec<EvenementSion>, String>,
    ) -> Option<Result<Vec<EvenementSion>, String>> {
        let current = self
            .pending
            .as_ref()
            .is_some_and(|(pending_request, pending_room)| {
                *pending_request == request && pending_room == room
            });
        if !current {
            return None;
        }
        self.pending = None;
        match &result {
            Ok(_) => self.error = None,
            Err(message) => self.error = Some((room.to_owned(), message.clone())),
        }
        Some(result)
    }

    pub(super) fn is_loading(&self, room: &str) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|(_, pending_room)| pending_room == room)
    }

    #[cfg(any(debug_assertions, test))]
    pub(super) fn pending_request(&self) -> Option<u64> {
        self.pending.as_ref().map(|(request, _)| *request)
    }

    pub(super) fn error_for(&self, room: &str) -> Option<&str> {
        self.error
            .as_ref()
            .filter(|(error_room, _)| error_room == room)
            .map(|(_, message)| message.as_str())
    }

    /// Un changement de compte rend toutes les réponses antérieures
    /// inacceptables, y compris pour un salon rouvert.
    pub(super) fn clear(&mut self) {
        self.pending = None;
        self.error = None;
    }
}

/// État d'interface de la suppression d'une session (plan 4.9). Une seule
/// opération est en vol à la fois : la file est séquentielle. Les faits et le
/// pouvoir sont scopés au salon de session.
#[derive(Clone, Debug, Default)]
pub(super) struct TranscriptDelete {
    /// Mon niveau de pouvoir par salon (100 = starter, « Supprimer » offert).
    pub pouvoir: HashMap<String, i64>,
    pub faits: HashMap<String, crate::transcript_delete::FaitsSuppression>,
    /// File active par salon de session, persistée à chaque étape.
    pub taches: HashMap<String, crate::transcript_delete::TacheSuppression>,
    pub faits_pending: Option<(u64, String)>,
    pub redact_pending: Option<(u64, String, String)>,
    pub step_pending: Option<(u64, String, String)>,
    /// Confirmation en deux temps : (salon, mode).
    pub confirmation: Option<(String, crate::transcript_delete::ModeSuppression)>,
    /// Mode choisi dont la file attend les faits relus.
    pub demarrer_apres_faits: Option<crate::transcript_delete::ModeSuppression>,
    /// Salons dont la file persistée doit être confrontée à une relecture.
    pub reprise: HashSet<String>,
    /// Les files du compte ont déjà été chargées depuis le disque.
    pub charge: bool,
    /// Attente de limite serveur en cours, par salon (millisecondes).
    pub attente: HashMap<String, u64>,
    /// Message d'arrêt (403) ou d'échec d'étape, par salon.
    pub erreur: HashMap<String, String>,
}

impl TranscriptDelete {
    pub(super) fn pouvoir_pour(&self, room: &str) -> Option<i64> {
        self.pouvoir.get(room).copied()
    }

    pub(super) fn supprimer_offert(&self, room: &str) -> bool {
        crate::transcript_delete::offre_suppression_complete(self.pouvoir_pour(room))
    }

    pub(super) fn tache(&self, room: &str) -> Option<&crate::transcript_delete::TacheSuppression> {
        self.taches.get(room)
    }

    pub(super) fn oublier_salon(&mut self, room: &str) {
        self.pouvoir.remove(room);
        self.faits.remove(room);
        self.taches.remove(room);
        self.attente.remove(room);
        self.erreur.remove(room);
        if self
            .confirmation
            .as_ref()
            .is_some_and(|(salon, _)| salon == room)
        {
            self.confirmation = None;
        }
    }

    /// Un changement de compte efface tout : les réponses antérieures ne
    /// doivent pas piloter une file du nouveau compte.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TranscriptSession {
    pub id: String,
    pub ts: i64,
    pub started_by: String,
    pub ended_at: Option<i64>,
    /// Salon de session lié (marqueur v2 projeté). Vide pour une session v1
    /// publiée dans le salon vocal ou pour une ligne sans session.
    pub room: String,
}

impl TranscriptSession {
    pub(super) fn active(&self) -> bool {
        self.ended_at.is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TranscriptSegment {
    pub event_id: String,
    pub sender: String,
    pub text: String,
    pub t0: i64,
    pub session: String,
}

/// Vue reconstruite d'un salon vocal. Aucun id de session n'est partagé entre
/// salons : elle est recalculée depuis les seuls événements de son salon.
#[derive(Clone, Debug, Default)]
pub(super) struct RoomTranscript {
    /// Sessions du plus récent au plus ancien (`startedBy` conservé).
    pub sessions: Vec<TranscriptSession>,
    /// Dernière session adoptée, terminée ou non (Tauri `sessions[room]`).
    pub current: Option<TranscriptSession>,
    pub segments: Vec<TranscriptSegment>,
}

impl RoomTranscript {
    pub(super) fn session_active(&self) -> bool {
        self.current.as_ref().is_some_and(TranscriptSession::active)
    }

    pub(super) fn count_for(&self, session: &str) -> usize {
        self.segments
            .iter()
            .filter(|segment| segment.session == session)
            .count()
    }

    pub(super) fn legacy_count(&self) -> usize {
        self.count_for(LEGACY_SESSION)
    }

    /// Segments d'une session précise ; l'id vide désigne les anciennes lignes
    /// sans session. Aucune autre session n'y entre.
    pub(super) fn segments_for<'a>(&'a self, session: &str) -> Vec<&'a TranscriptSegment> {
        self.segments
            .iter()
            .filter(|segment| segment.session == session)
            .collect()
    }

    /// Corpus affiché. `None` = Direct : uniquement les segments de la
    /// session courante, y compris une dernière session déjà terminée (elle
    /// reste affichée comme telle). Les lignes sans session viennent de
    /// clients d'avant les marqueurs : elles n'appartiennent à aucune réunion
    /// et restent cantonnées au groupe « Anciennes transcriptions » de
    /// l'Historique. Sans session courante, le Direct ne montre rien.
    /// (Conservé pour les tests ; l'UI résout les caches par salon.)
    #[allow(dead_code)]
    pub(super) fn scope<'a>(&'a self, viewed: Option<&str>) -> Vec<&'a TranscriptSegment> {
        match viewed {
            Some(id) => self.segments_for(id),
            None => {
                let Some(current) = self.current.as_ref() else {
                    return Vec::new();
                };
                self.segments
                    .iter()
                    .filter(|segment| segment.session == current.id)
                    .collect()
            }
        }
    }

    /// Identifiant de la session active, jamais celui d'une session terminée.
    pub(super) fn active_id(&self) -> Option<&str> {
        self.current
            .as_ref()
            .filter(|session| session.active())
            .map(|session| session.id.as_str())
    }
}

/// Salon de session lié au vocal, tel que la liste des salons GPUI le connaît
/// (aucun appel serveur : `is_transcript` + `transcript_parent`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SessionRoomInfo {
    pub room: String,
    pub created_at: i64,
}

/// Session affichée en Direct : celle du moteur quand un lien v2 est connu.
/// Le lien n'a pas la fenêtre de fraîcheur de la reconstruction : une
/// réunion peut durer plus de 12 h, et le marqueur projeté peut manquer au
/// cache alors que le moteur tourne déjà. Sans lien, la reconstruction du
/// fil vocal reste la seule source.
pub(super) fn direct_transcript_session(
    voice: &RoomTranscript,
    voice_room: &str,
    link: Option<&crate::transcription::LinkedSession>,
) -> Option<TranscriptSession> {
    let Some(link) = link.filter(|link| {
        link.parent == voice_room && !link.id.is_empty() && !link.room.is_empty()
    }) else {
        return voice.current.clone();
    };
    let known = voice.sessions.iter().find(|session| session.id == link.id);
    Some(TranscriptSession {
        id: link.id.clone(),
        ts: known.map(|session| session.ts).unwrap_or(link.order.0),
        started_by: known
            .map(|session| session.started_by.clone())
            .unwrap_or_default(),
        ended_at: None,
        room: link.room.clone(),
    })
}

/// Entrée de l'Historique. `key` identifie la ligne : salon de session pour
/// une session v2, `legacy:<id>` pour une session v1, vide pour le groupe des
/// lignes sans session. `session` reste vide tant que le salon n'a pas été
/// chargé (on ne lit son contenu qu'à la sélection).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct HistoryEntry {
    pub key: String,
    pub session: String,
    pub room: String,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub active: bool,
    pub legacy: bool,
}

pub(super) fn legacy_key(session: &str) -> String {
    format!("legacy:{session}")
}

/// Un salon de session reste listé dans l'historique seulement s'il est
/// rejoint, lié à CE vocal et pas tombstoné (vu ou supprimé par moi).
pub(super) fn session_room_visible(
    is_transcript: bool,
    membership: &str,
    supprime: bool,
    parent: Option<&str>,
    voice_room: &str,
) -> bool {
    is_transcript && membership == "join" && !supprime && parent == Some(voice_room)
}

/// Corpus réellement affiché, résolu vers le bon cache : salon de session
/// pour une réunion v2, salon vocal pour le legacy. Aucun segment d'un autre
/// salon ni d'une autre session n'y entre.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TranscriptScope {
    pub key: String,
    pub session: String,
    pub room: String,
    pub legacy: bool,
    pub segments: Vec<TranscriptSegment>,
}

pub(super) fn history_entries(
    voice: &RoomTranscript,
    rooms: &[SessionRoomInfo],
) -> Vec<HistoryEntry> {
    let mut entries: Vec<HistoryEntry> = Vec::new();
    for info in rooms {
        let linked = voice
            .sessions
            .iter()
            .find(|session| session.room == info.room);
        let active = voice
            .current
            .as_ref()
            .filter(|current| current.active())
            .is_some_and(|current| current.room == info.room);
        entries.push(HistoryEntry {
            key: info.room.clone(),
            session: linked.map(|session| session.id.clone()).unwrap_or_default(),
            room: info.room.clone(),
            started_at: linked.map(|session| session.ts).unwrap_or(info.created_at),
            ended_at: linked.and_then(|session| session.ended_at),
            active,
            legacy: false,
        });
    }
    for session in voice.sessions.iter().filter(|session| session.room.is_empty()) {
        entries.push(HistoryEntry {
            key: legacy_key(&session.id),
            session: session.id.clone(),
            room: String::new(),
            started_at: session.ts,
            ended_at: session.ended_at,
            active: false,
            legacy: true,
        });
    }
    if voice.legacy_count() > 0 {
        entries.push(HistoryEntry {
            key: String::new(),
            session: String::new(),
            room: String::new(),
            started_at: 0,
            ended_at: None,
            active: false,
            legacy: true,
        });
    }
    entries.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then_with(|| b.started_at.cmp(&a.started_at))
            .then_with(|| a.key.cmp(&b.key))
    });
    entries
}

/// Résumé publié dans un salon de session (`com.sion.transcript.summary`).
/// `complete` faux couvre un participant arrivé en cours de route : l'UI le
/// marque « partiel » mais il reste lisible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PublishedSummary {
    pub event_id: String,
    pub sender: String,
    pub session: String,
    pub text: String,
    pub complete: bool,
    pub truncated: bool,
    pub generated_at: i64,
    pub from_ts: i64,
    pub to_ts: i64,
}

pub(super) fn published_summary(event: &EvenementSion) -> Option<PublishedSummary> {
    if event.type_ != "com.sion.transcript.summary" {
        return None;
    }
    let text = event.content["text"].as_str().unwrap_or_default().trim();
    let session = event.content["session"].as_str().unwrap_or_default();
    if text.is_empty() || session.is_empty() {
        return None;
    }
    let ts = |key: &str| event.content[key].as_i64().unwrap_or(event.ts);
    Some(PublishedSummary {
        event_id: event.event_id.clone(),
        sender: event.sender.clone(),
        session: session.to_owned(),
        text: text.to_owned(),
        complete: event.content["complete"].as_bool().unwrap_or(false),
        truncated: event.content["truncated"].as_bool().unwrap_or(false),
        generated_at: ts("generated_at"),
        from_ts: ts("from_ts"),
        to_ts: ts("to_ts"),
    })
}

/// Tous les résumés publiés d'une session, sans doublon de contenu (l'écho
/// local et sa copie serveur ne comptent qu'une fois).
pub(super) fn published_summaries(
    events: &[EvenementSion],
    session: &str,
) -> Vec<PublishedSummary> {
    let mut summaries: Vec<PublishedSummary> = Vec::new();
    for event in events {
        let Some(summary) = published_summary(event) else {
            continue;
        };
        if summary.session != session {
            continue;
        }
        let duplicate = summaries.iter().any(|known| {
            known.sender == summary.sender
                && known.generated_at == summary.generated_at
                && known.text == summary.text
        });
        if !duplicate {
            summaries.push(summary);
        }
    }
    summaries.sort_by(|a, b| {
        a.generated_at
            .cmp(&b.generated_at)
            .then_with(|| a.event_id.cmp(&b.event_id))
    });
    summaries
}

/// Résumé affiché : le plus récent `complete: true`, sinon le plus récent.
pub(super) fn select_summary(summaries: &[PublishedSummary]) -> Option<&PublishedSummary> {
    summaries
        .iter()
        .filter(|summary| summary.complete)
        .max_by(|a, b| {
            a.generated_at
                .cmp(&b.generated_at)
                .then_with(|| a.event_id.cmp(&b.event_id))
        })
        .or_else(|| summaries.last())
}

/// Plafond du texte d'un résumé : un événement Matrix fait ~64 Kio, on garde
/// de la marge pour le reste du contenu.
pub(super) const SUMMARY_TEXT_LIMIT: usize = 32 * 1024;

pub(super) fn cap_summary_text(text: &str) -> (String, bool) {
    if text.len() <= SUMMARY_TEXT_LIMIT {
        return (text.to_owned(), false);
    }
    let mut end = SUMMARY_TEXT_LIMIT;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (text[..end].to_owned(), true)
}

/// Payload `com.sion.transcript.summary` (plan 3.3.7). Aucun `m.room.message`
/// n'est jamais produit pour un résumé.
#[allow(clippy::too_many_arguments)]
pub(super) fn summary_payload(
    session: &str,
    text: &str,
    lang: &str,
    complete: bool,
    from_ts: i64,
    to_ts: i64,
    generated_at: i64,
) -> Value {
    let (text, truncated) = cap_summary_text(text);
    let mut payload = json!({
        "session": session,
        "text": text,
        "lang": lang,
        "complete": complete,
        "from_ts": from_ts,
        "to_ts": to_ts,
        "generated_at": generated_at,
        "v": 1,
    });
    if truncated {
        payload["truncated"] = json!(true);
    }
    payload
}

/// `complete` : présent du début de la session. Sans horodatage de join, on
/// est le starter (ou un participant déjà là) : complet. La marge couvre
/// l'ordre d'arrivée des premiers événements.
pub(super) const SUMMARY_COMPLETE_MARGIN_MS: i64 = 60_000;

pub(super) fn summary_complete(joined_at: Option<i64>, started_at: i64) -> bool {
    joined_at.is_none_or(|joined| joined <= started_at + SUMMARY_COMPLETE_MARGIN_MS)
}

/// Invitation visible dans le chat du vocal : soit des participants attendent
/// un second micro, soit une session est déjà active sans nous. Notre propre
/// attente est exclue : le module affiche alors « Annuler ».
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TranscriptInvite {
    Pending,
    Active(String),
}

pub(super) fn transcript_invite(
    model: &RoomTranscript,
    armed_peers: &[String],
    own_armed: bool,
    transcribing: bool,
) -> Option<TranscriptInvite> {
    if own_armed || transcribing {
        return None;
    }
    if let Some(id) = model.active_id() {
        return Some(TranscriptInvite::Active(id.to_owned()));
    }
    if !armed_peers.is_empty() {
        return Some(TranscriptInvite::Pending);
    }
    None
}

/// Une fermeture locale vaut jusqu'à la prochaine invitation ou la prochaine
/// session : la clé change dès que l'un des deux change, ce qui fait
/// réapparaître le ruban sans dépendre d'un effet de rendu.
pub(super) fn invite_key(
    room: &str,
    armed_peers: &[String],
    invitation: &TranscriptInvite,
) -> String {
    match invitation {
        TranscriptInvite::Active(session) => format!("{room}|active|{session}"),
        TranscriptInvite::Pending => {
            let mut peers: Vec<&str> = armed_peers.iter().map(String::as_str).collect();
            peers.sort_unstable();
            peers.dedup();
            format!("{room}|pending|{}", peers.join("|"))
        }
    }
}

fn content_ts(event: &EvenementSion) -> i64 {
    event.content["ts"].as_i64().unwrap_or(event.ts)
}

fn segment_t0(event: &EvenementSion) -> i64 {
    event.content["t0"]
        .as_i64()
        .or_else(|| event.content["t0"].as_f64().map(|value| value as i64))
        .unwrap_or(event.ts)
}

fn segment_text(event: &EvenementSion) -> String {
    event.content["text"].as_str().unwrap_or_default().to_owned()
}

/// Reconstruit l'état d'un salon. `now` est injecté pour que la fenêtre de
/// fraîcheur soit testable sans horloge murale.
pub(super) fn rebuild(events: &[EvenementSion], now: i64) -> RoomTranscript {
    let mut ordered: Vec<&EvenementSion> = events
        .iter()
        .filter(|event| event.type_ == SESSION_TYPE || event.type_ == TRANSCRIPT_TYPE)
        .collect();
    ordered.sort_by(|a, b| a.ts.cmp(&b.ts).then_with(|| a.event_id.cmp(&b.event_id)));

    // 1. Historique durable : un `end` vu avant son `start` sème `ts` avec sa
    //    fin, que le vrai début corrige ensuite (`upsertHistorySession`).
    let mut history: BTreeMap<String, TranscriptSession> = BTreeMap::new();
    for event in ordered
        .iter()
        .filter(|event| event.type_ == SESSION_TYPE)
    {
        let id = event.content["id"].as_str().unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let ts = content_ts(event);
        let room = event.content["com.sion.transcript.room"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        match event.content["action"].as_str().unwrap_or_default() {
            "start" => {
                history
                    .entry(id.to_owned())
                    .and_modify(|session| {
                        session.ts = session.ts.min(ts);
                        if session.started_by.is_empty() {
                            session.started_by = event.sender.clone();
                        }
                        if session.room.is_empty() {
                            session.room = room.clone();
                        }
                    })
                    .or_insert_with(|| TranscriptSession {
                        id: id.to_owned(),
                        ts,
                        started_by: event.sender.clone(),
                        ended_at: None,
                        room: room.clone(),
                    });
            }
            "end" => {
                history
                    .entry(id.to_owned())
                    .and_modify(|session| {
                        if session.ended_at.is_none() {
                            session.ended_at = Some(ts);
                        }
                    })
                    .or_insert_with(|| TranscriptSession {
                        id: id.to_owned(),
                        ts,
                        started_by: String::new(),
                        ended_at: Some(ts),
                        room: room.clone(),
                    });
            }
            _ => {}
        }
    }

    // 2. Session courante, dans l'ordre du fil. Un `end` déjà vu pour cet id
    //    interdit de le ressusciter ; deux `start` concurrents convergent sur
    //    le plus ancien, puis sur le plus petit id (Tauri et `voice.rs`).
    let mut current: Option<TranscriptSession> = None;
    let mut ended_before: HashSet<String> = HashSet::new();
    for event in ordered
        .iter()
        .filter(|event| event.type_ == SESSION_TYPE)
    {
        let id = event.content["id"].as_str().unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let ts = content_ts(event);
        match event.content["action"].as_str().unwrap_or_default() {
            "start" => {
                if ended_before.contains(id) || now.saturating_sub(ts) > FRESHNESS_MS {
                    continue;
                }
                if let Some(adopted) = &current {
                    if adopted.active() {
                        if adopted.id == id {
                            continue;
                        }
                        if ts > adopted.ts || (ts == adopted.ts && id > adopted.id.as_str()) {
                            continue;
                        }
                    }
                }
                current = Some(TranscriptSession {
                    id: id.to_owned(),
                    ts,
                    started_by: event.sender.clone(),
                    ended_at: None,
                    room: event.content["com.sion.transcript.room"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                });
            }
            "end" => {
                ended_before.insert(id.to_owned());
                if let Some(adopted) = &mut current {
                    if adopted.id == id && adopted.active() {
                        adopted.ended_at = Some(ts);
                    }
                }
            }
            _ => {}
        }
    }

    // 3. Segments : id d'événement unique, et signature stable pour l'écho
    //    local (`~id`) qui arrive ensuite avec son id serveur.
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_content: HashSet<(String, i64, String)> = HashSet::new();
    let mut segments = Vec::new();
    for event in events.iter().filter(|event| event.type_ == TRANSCRIPT_TYPE) {
        if !seen_ids.insert(event.event_id.clone()) {
            continue;
        }
        let sender = event.sender.clone();
        let t0 = segment_t0(event);
        let text = segment_text(event);
        if !seen_content.insert((sender.clone(), t0, text.clone())) {
            continue;
        }
        segments.push(TranscriptSegment {
            event_id: event.event_id.clone(),
            sender,
            text,
            t0,
            session: event.content["session"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        });
    }
    segments.sort_by(|a, b| {
        a.t0
            .cmp(&b.t0)
            .then_with(|| a.event_id.cmp(&b.event_id))
    });

    let mut sessions: Vec<TranscriptSession> = history.into_values().collect();
    sessions.sort_by(|a, b| b.ts.cmp(&a.ts).then_with(|| a.id.cmp(&b.id)));

    RoomTranscript {
        sessions,
        current,
        segments,
    }
}

/// Fusionne un historique relu avec les événements déjà reçus en direct. Un
/// id n'existe qu'une fois ; l'ordre du fil est rétabli et la borne garde les
/// plus récents (un `insert` brut écrasait les segments live arrivés après la
/// requête).
pub(super) fn merge_history(
    existing: Vec<EvenementSion>,
    incoming: Vec<EvenementSion>,
) -> Vec<EvenementSion> {
    let mut by_id: BTreeMap<String, EvenementSion> = BTreeMap::new();
    for event in existing.into_iter().chain(incoming) {
        by_id.insert(event.event_id.clone(), event);
    }
    let mut merged: Vec<EvenementSion> = by_id.into_values().collect();
    merged.sort_by(|a, b| a.ts.cmp(&b.ts).then_with(|| a.event_id.cmp(&b.event_id)));
    if merged.len() > MAX_EVENTS {
        merged.drain(..merged.len() - MAX_EVENTS);
    }
    merged
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MicOutcome {
    Dispatch,
    Refused,
    Noop,
}

/// Revérifie au clic le salon, la session et l'état réels : un menu resté
/// ouvert pendant un changement de salon ou la fin de la session ne doit pas
/// agir sur le nouveau contexte, et un second clic sur un état déjà atteint
/// n'envoie rien.
#[allow(clippy::too_many_arguments)]
pub(super) fn mic_outcome(
    opened_room: &str,
    current_room: Option<&str>,
    expected_session: Option<&str>,
    current_session: Option<&str>,
    live_tab: bool,
    panel_visible: bool,
    connected: bool,
    armed: bool,
    transcribing: bool,
    want_armed: bool,
) -> MicOutcome {
    if opened_room.is_empty()
        || current_room != Some(opened_room)
        || !connected
        || !live_tab
        || !panel_visible
    {
        return MicOutcome::Refused;
    }
    if expected_session.is_some_and(|expected| current_session != Some(expected)) {
        return MicOutcome::Refused;
    }
    if want_armed == (armed || transcribing) {
        MicOutcome::Noop
    } else {
        MicOutcome::Dispatch
    }
}

/// Session active issue d'un lien v2 et dont nous ne sommes pas membre : le
/// moteur ne transcrit rien, l'état doit montrer l'attente au lieu de
/// « Arrêter mon micro ». `session_room` vide = session v1 publiée dans le
/// salon vocal, jamais concernée.
pub(super) fn pending_session_invite(
    session_room: &str,
    linked_room: Option<&str>,
    member: bool,
) -> bool {
    !session_room.is_empty() && linked_room == Some(session_room) && !member
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EndOutcome {
    Dispatch,
    Refused,
}

/// « Terminer pour tous » : la cible du clic doit être encore exactement la
/// session active du salon vocal courant, dans l'onglet Direct, module
/// visible et vocal connecté. Une session perdue, terminée, remplacée ou
/// absente ne déclenche aucun envoi ; l'écho et l'ACK sont ensuite arbitrés
/// par le service vocal.
#[allow(clippy::too_many_arguments)]
pub(super) fn end_outcome(
    opened_room: &str,
    current_room: Option<&str>,
    expected_session: Option<&str>,
    current_session: Option<&str>,
    live_tab: bool,
    panel_visible: bool,
    connected: bool,
) -> EndOutcome {
    if opened_room.is_empty()
        || current_room != Some(opened_room)
        || !connected
        || !live_tab
        || !panel_visible
    {
        return EndOutcome::Refused;
    }
    match (expected_session, current_session) {
        (Some(expected), Some(current)) if expected == current && !expected.is_empty() => {
            EndOutcome::Dispatch
        }
        _ => EndOutcome::Refused,
    }
}

pub(super) fn localpart(identity: &str) -> String {
    identity
        .trim_start_matches('@')
        .split(':')
        .next()
        .unwrap_or(identity)
        .to_owned()
}

pub(super) fn speaker_name(sender: &str, users: &[sion_matrix::UtilisateurVocal]) -> String {
    users
        .iter()
        .find(|user| user.id == sender)
        .map(|user| user.name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| localpart(sender))
}

/// Teinte stable par intervenant, comme `colorForIdentity` de Tauri.
pub(super) fn identity_color(identity: &str) -> Hsla {
    let mut hash: i32 = 0;
    for byte in identity.bytes() {
        hash = hash
            .wrapping_shl(5)
            .wrapping_sub(hash)
            .wrapping_add(byte as i32);
    }
    hsla((hash.unsigned_abs() % 360) as f32 / 360., 0.65, 0.60, 1.)
}

pub(super) fn transcript_clock(ts: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ts)
        .map(|date| {
            date.with_timezone(&chrono::Local)
                .format("%H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

pub(super) fn transcript_date(ts: i64) -> String {
    let format = if crate::i18n::language() == "en" {
        "%m/%d/%Y"
    } else {
        "%d/%m/%Y"
    };
    chrono::DateTime::from_timestamp_millis(ts)
        .map(|date| date.with_timezone(&chrono::Local).format(format).to_string())
        .unwrap_or_default()
}

impl SionApp {
    pub(super) fn transcript_voice_room(&self) -> Option<String> {
        #[cfg(feature = "native-voice")]
        {
            self.voice.room.clone()
        }
        #[cfg(not(feature = "native-voice"))]
        {
            None
        }
    }

    pub(super) fn transcript_model(&self, room: &str) -> RoomTranscript {
        let mut model = rebuild(
            self.transcripts
                .get(room)
                .map(Vec::as_slice)
                .unwrap_or_default(),
            chrono::Utc::now().timestamp_millis(),
        );
        // La session du moteur est autoritaire pour le Direct : elle ne
        // dépend ni de la fenêtre de 12 h ni de la présence du marqueur dans
        // le cache. Les autres salons (de session) gardent leur reconstruction.
        if self.transcript_voice_room().as_deref() == Some(room) {
            model.current =
                direct_transcript_session(&model, room, self.voice.transcript_link.as_ref());
        }
        model
    }

    /// Salons de session rejoints liés à ce vocal, lus dans la liste GPUI
    /// (aucun appel serveur). Un salon quitté n'y est plus : c'est cohérent
    /// avec « retirer ma participation ».
    pub(super) fn transcript_session_rooms(&self, voice_room: &str) -> Vec<SessionRoomInfo> {
        self.rooms
            .iter()
            .filter(|room| {
                session_room_visible(
                    room.is_transcript,
                    &room.membership,
                    self.transcript_supprimes.contains(&room.id),
                    room.transcript_parent.as_deref(),
                    voice_room,
                )
            })
            .map(|room| SessionRoomInfo {
                room: room.id.clone(),
                created_at: room.created_at,
            })
            .collect()
    }

    /// Diagnostic de l'onglet Historique, en compteurs seulement (ni nom, ni
    /// texte) : une session terminée absente se lit alors dans le journal —
    /// salon jamais publié, non rejoint, ou rattaché à un autre vocal.
    pub(super) fn log_transcript_history_sources(&self) {
        let Some(voice_room) = self.transcript_voice_room() else {
            log::info!("[Sion][transcribe] historique ouvert hors vocal");
            return;
        };
        let transcript_rooms: Vec<_> = self.rooms.iter().filter(|room| room.is_transcript).collect();
        let this_voice = transcript_rooms
            .iter()
            .filter(|room| room.transcript_parent.as_deref() == Some(voice_room.as_str()))
            .count();
        let joined = transcript_rooms
            .iter()
            .filter(|room| {
                room.transcript_parent.as_deref() == Some(voice_room.as_str())
                    && room.membership == "join"
            })
            .count();
        let without_parent = transcript_rooms
            .iter()
            .filter(|room| room.transcript_parent.is_none())
            .count();
        log::info!(
            "[Sion][transcribe] historique ouvert : {} salon(s) de transcription connus, {} pour ce vocal dont {} rejoint(s), {} sans parent, {} supprimé(s) localement, {} entrée(s) listée(s)",
            transcript_rooms.len(),
            this_voice,
            joined,
            without_parent,
            self.transcript_supprimes.len(),
            self.transcript_entries(&voice_room).len()
        );
    }

    pub(super) fn transcript_entries(&self, voice_room: &str) -> Vec<HistoryEntry> {
        let voice = self.transcript_model(voice_room);
        history_entries(&voice, &self.transcript_session_rooms(voice_room))
    }

    pub(super) fn transcript_entry(&self, voice_room: &str, key: &str) -> Option<HistoryEntry> {
        self.transcript_entries(voice_room)
            .into_iter()
            .find(|entry| entry.key == key)
    }

    /// Id de la session d'un salon de session déjà chargé : le dernier
    /// `start`/`end` connu, sinon l'id du marqueur v2 du vocal.
    fn transcript_room_session(&self, voice_room: &str, room: &str) -> String {
        let model = self.transcript_model(room);
        model
            .current
            .as_ref()
            .map(|session| session.id.clone())
            .or_else(|| model.sessions.first().map(|session| session.id.clone()))
            .filter(|session| !session.is_empty())
            .or_else(|| {
                self.transcript_entry(voice_room, room)
                    .map(|entry| entry.session)
                    .filter(|session| !session.is_empty())
            })
            .unwrap_or_default()
    }

    /// Corpus de la vue : `None` = Direct, `Some("")` = lignes sans session,
    /// `Some("legacy:<id>")` = session v1, `Some(salon)` = session v2.
    pub(super) fn transcript_scope(&self, viewed: Option<&str>) -> TranscriptScope {
        let Some(voice_room) = self.transcript_voice_room() else {
            return TranscriptScope::default();
        };
        let voice = self.transcript_model(&voice_room);
        let collect = |model: &RoomTranscript, session: &str| -> Vec<TranscriptSegment> {
            model
                .segments_for(session)
                .into_iter()
                .cloned()
                .collect()
        };
        match viewed {
            None => {
                let Some(current) = voice.current.as_ref() else {
                    return TranscriptScope::default();
                };
                if current.room.is_empty() {
                    TranscriptScope {
                        key: String::new(),
                        session: current.id.clone(),
                        room: voice_room.clone(),
                        legacy: true,
                        segments: collect(&voice, &current.id),
                    }
                } else {
                    let model = self.transcript_model(&current.room);
                    TranscriptScope {
                        key: current.room.clone(),
                        session: current.id.clone(),
                        room: current.room.clone(),
                        legacy: false,
                        segments: collect(&model, &current.id),
                    }
                }
            }
            Some("") => TranscriptScope {
                key: String::new(),
                session: String::new(),
                room: voice_room,
                legacy: true,
                segments: collect(&voice, LEGACY_SESSION),
            },
            Some(key) if key.starts_with("legacy:") => {
                let session = key.trim_start_matches("legacy:").to_owned();
                TranscriptScope {
                    key: key.to_owned(),
                    session: session.clone(),
                    room: voice_room,
                    legacy: true,
                    segments: collect(&voice, &session),
                }
            }
            Some(room) => {
                let model = self.transcript_model(room);
                let session = self.transcript_room_session(&voice_room, room);
                TranscriptScope {
                    key: room.to_owned(),
                    session: session.clone(),
                    room: room.to_owned(),
                    legacy: false,
                    segments: if session.is_empty() {
                        Vec::new()
                    } else {
                        collect(&model, &session)
                    },
                }
            }
        }
    }

    /// Résumé publié affiché pour une session : le plus récent complet, sinon
    /// le plus récent. `None` pour une session legacy (jamais publiée).
    pub(super) fn transcript_published_summary(
        &self,
        room: &str,
        session: &str,
    ) -> Option<PublishedSummary> {
        if room.is_empty() || session.is_empty() {
            return None;
        }
        let events = self.transcripts.get(room)?;
        let summaries = published_summaries(events, session);
        select_summary(&summaries).cloned()
    }

    /// Ouvre une demande d'historique corrélée par un id monotone. Deux
    /// déclencheurs (ouverture du module, entrée en vocal) ne lancent qu'une
    /// requête tant que la première est en vol.
    pub(super) fn request_transcript_history(&mut self, room: String) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            // L'aperçu n'a pas de backend : une sélection ne reste jamais en
            // chargement. Le harnais arme lui-même sa demande.
            return;
        }
        self.start_transcript_history(room);
    }

    fn start_transcript_history(&mut self, room: String) {
        if !self.transcript_history.needs_request(&room) {
            return;
        }
        let request = self.next_request();
        if !self.transcript_history.begin(request, &room) {
            return;
        }
        self.backend.dispatch(Action::Transcripts { request, room });
    }

    /// Demande simulée du harnais : même corrélation, aucun backend.
    #[cfg(debug_assertions)]
    pub(super) fn preview_request_transcript_history(&mut self, room: String) {
        if !self.transcript_history.needs_request(&room) {
            return;
        }
        let request = self.next_request();
        self.transcript_history.begin(request, &room);
    }

    /// Relance explicite (bouton Réessayer) : en aperçu, la demande est
    /// simulée comme au premier essai ; en production, elle part au backend.
    pub(super) fn retry_transcript_history(&mut self, room: String) {
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_request_transcript_history(room);
            return;
        }
        self.start_transcript_history(room);
    }

    fn transcript_sync_room(&mut self, room: &str) {
        if self.transcript_ui_room.as_deref() != Some(room) {
            self.transcript_ui_room = Some(room.to_owned());
            self.transcript_tab_history = false;
            self.transcript_viewed = None;
            self.cancel_transcript_end();
        }
    }

    pub(super) fn transcript_room_users(&self, room: &str) -> Vec<sion_matrix::UtilisateurVocal> {
        self.rooms
            .iter()
            .find(|candidate| candidate.id == room)
            .map(|candidate| candidate.voice_users.clone())
            .unwrap_or_default()
    }

    /// Session réellement regardée : l'id du détail historique, sinon la
    /// session courante. Sert au ciblage du résumé et du corpus.
    pub(super) fn transcript_corpus_lines(&self) -> (Option<String>, Vec<String>) {
        let Some(voice_room) = self.transcript_voice_room() else {
            return (None, Vec::new());
        };
        let viewed = if self.transcript_tab_history {
            self.transcript_viewed.as_deref()
        } else {
            None
        };
        if self.transcript_tab_history && viewed.is_none() {
            return (None, Vec::new());
        }
        let users = self.transcript_room_users(&voice_room);
        let scope = self.transcript_scope(viewed);
        let session = if viewed == Some("") {
            Some(String::new())
        } else if scope.session.is_empty() {
            None
        } else {
            Some(scope.session.clone())
        };
        let lines = scope
            .segments
            .iter()
            .map(|segment| {
                format!(
                    "{} : {}",
                    speaker_name(&segment.sender, &users),
                    segment.text
                )
            })
            .collect();
        (session, lines)
    }

    /// Le même résolveur que Paramètres et le worker ASR : chemin explicite
    /// s'il correspond au preset et existe, sinon détection des actifs
    /// installés. Le résultat est mémorisé par (preset, chemin) : un rendu ne
    /// refait pas le scan, et un changement de modèle invalide la clé.
    pub(super) fn transcription_model_ready(&self) -> bool {
        let preset = self.preferences.transcription_preset.as_str();
        let selected = self
            .preferences
            .transcription_model
            .as_deref()
            .unwrap_or_default();
        let exists = selected.is_empty() || std::path::Path::new(selected).is_file();
        let key = format!("{preset}\u{1f}{selected}\u{1f}{exists}");
        {
            let cached = self.transcription_ready.borrow();
            if let Some((cached_key, ready)) = cached.as_ref() {
                if cached_key == &key {
                    return *ready;
                }
            }
        }
        let context = crate::model_storage::context(self.backend.directory.clone(), |_, _| {});
        let ready = crate::model_storage::asr_path(&context, &self.preferences, preset).is_some();
        *self.transcription_ready.borrow_mut() = Some((key, ready));
        ready
    }

    /// Referme la confirmation de fin et retire ses sondes : un bouton
    /// disparu ne doit laisser ni rectangle cliquable ni trace d'aperçu.
    pub(super) fn cancel_transcript_end(&mut self) {
        self.transcript_end_confirm = false;
        self.transcript_end_room = None;
        self.transcript_end_session = None;
        self.forget_preview_bounds("transcript-end-confirm");
        self.forget_preview_bounds("transcript-end-cancel");
    }

    /// Ouvre le module Transcription s'il est replié, sans le refermer quand il
    /// est déjà visible. Utilisé par l'invitation du chat : le clic ouvre, mais
    /// le micro n'est armé qu'après revalidation de la cible.
    pub(super) fn transcript_open_module(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .preferences
            .panels
            .iter()
            .any(|panel| panel == "transcription")
        {
            self.focus.focus(window, cx);
        } else {
            self.act(UiAction::Panel("transcription"), window, cx);
        }
    }

    /// « Rejoindre » du ruban du chat. La cible (salon + session) est
    /// revérifiée juste avant l'ouverture et l'armement ; une invitation
    /// périmée ouvre seulement l'état réel, sans basculer le micro.
    pub(super) fn transcript_banner_join(
        &mut self,
        room: String,
        session: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.voice.connected
            || self.transcript_voice_room().as_deref() != Some(room.as_str())
            || self.preferences.active_room.as_deref() != Some(room.as_str())
        {
            return;
        }
        let model = self.transcript_model(&room);
        let valid = match session.as_deref() {
            Some(id) => {
                model.session_active()
                    && model
                        .current
                        .as_ref()
                        .is_some_and(|current| current.id == id)
            }
            None => !model.session_active() && !self.voice.armed_peers.is_empty(),
        };
        self.transcript_tab_history = false;
        self.transcript_viewed = None;
        self.transcript_open_module(window, cx);
        if !valid {
            cx.notify();
            return;
        }
        if !self.voice.transcription_armed && !self.voice.transcribing {
            self.act(UiAction::TranscriptMic(true), window, cx);
        } else {
            cx.notify();
        }
    }

    /// Session v2 liée dont nous ne sommes pas membre : le clic « Rejoindre »
    /// demande une invitation au lieu d'armer le micro (plan 4.3).
    pub(super) fn transcript_join_request(&self) -> Option<(String, String)> {
        let link = self.voice.transcript_link.as_ref()?;
        if self.voice.transcript_member {
            return None;
        }
        let room = self.transcript_voice_room()?;
        if link.parent != room || link.id.is_empty() || link.room.is_empty() {
            return None;
        }
        Some((room, link.id.clone()))
    }

    /// Session v2 liée dont nous ne sommes pas membre : le panneau doit
    /// montrer l'attente d'invitation, pas un micro actif.
    pub(super) fn transcript_pending_invite(&self, model: &RoomTranscript) -> bool {
        let Some(current) = model.current.as_ref().filter(|session| session.active()) else {
            return false;
        };
        pending_session_invite(
            &current.room,
            self.voice
                .transcript_link
                .as_ref()
                .map(|link| link.room.as_str()),
            self.voice.transcript_member,
        )
    }

    pub(super) fn transcript_mic(
        &mut self,
        want_armed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = window;
        let current = self.transcript_voice_room();
        let current_session = current.as_deref().and_then(|room| {
            self.transcript_model(room)
                .active_id()
                .map(str::to_owned)
        });
        let expected = current.clone().unwrap_or_default();
        let panel_visible = self
            .preferences
            .panels
            .iter()
            .any(|panel| panel == "transcription");
        let outcome = mic_outcome(
            &expected,
            current.as_deref(),
            None,
            current_session.as_deref(),
            !self.transcript_tab_history,
            panel_visible,
            self.voice.connected,
            self.voice.transcription_armed,
            self.voice.transcribing,
            want_armed,
        );
        self.cancel_transcript_end();
        // Session v2 liée, pas encore membre : « Rejoindre » publie une
        // demande de join et n'arme jamais le micro (plan 4.3).
        if want_armed && outcome == MicOutcome::Dispatch {
            if let Some((room, session)) = self.transcript_join_request() {
                #[cfg(debug_assertions)]
                if self.preview_mode {
                    self.preview_transcript_request_trace(&room, &session);
                    self.voice.transcript_waiting = true;
                    self.voice.transcript_wait_retry = false;
                    cx.notify();
                    return;
                }
                #[cfg(feature = "native-voice")]
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::TranscriptJoinRequest {
                        room,
                        session,
                    });
                cx.notify();
                return;
            }
        }
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_transcript_mic_trace(&expected, outcome, want_armed);
            if outcome == MicOutcome::Dispatch {
                self.voice.transcription_armed = want_armed;
                if !want_armed {
                    self.voice.transcribing = false;
                }
            }
            cx.notify();
            return;
        }
        if outcome != MicOutcome::Dispatch {
            cx.notify();
            return;
        }
        // Intention explicite : le moteur revérifie le salon et la génération
        // à l'exécution. Deux clics successifs ne s'annulent plus comme la
        // bascule historique.
        #[cfg(feature = "native-voice")]
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::TranscriptionArmed {
                room: expected,
                armed: want_armed,
                preferences: self.preferences.clone(),
            });
        cx.notify();
    }

    /// « Terminer pour tous » : la session visée est revérifiée au clic, puis
    /// de nouveau par le service vocal juste avant l'envoi. Un id périmé, un
    /// onglet Historique ou un vocal quitté n'envoient rien ; l'échec d'envoi
    /// laisse la session active et retentable.
    pub(super) fn transcript_end_for_all(&mut self, cx: &mut Context<Self>) {
        let current = self.transcript_voice_room();
        let opened = self.transcript_end_room.clone();
        let opened_session = self.transcript_end_session.clone();
        let expected = opened.clone().or_else(|| current.clone()).unwrap_or_default();
        let current_session = current.as_deref().and_then(|room| {
            self.transcript_model(room)
                .active_id()
                .map(str::to_owned)
        });
        let panel_visible = self
            .preferences
            .panels
            .iter()
            .any(|panel| panel == "transcription");
        let outcome = end_outcome(
            &expected,
            current.as_deref(),
            opened_session.as_deref(),
            current_session.as_deref(),
            !self.transcript_tab_history,
            panel_visible,
            self.voice.connected,
        );
        self.cancel_transcript_end();
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.preview_transcript_end_trace(&expected, opened_session.as_deref(), outcome);
            cx.notify();
            return;
        }
        if outcome != EndOutcome::Dispatch {
            cx.notify();
            return;
        }
        let Some(session) = opened_session else {
            return;
        };
        // Le service vocal revérifie salon, session et génération et publie
        // le `end` ; son ACK emprunte le même chemin qu'un écho Matrix.
        #[cfg(feature = "native-voice")]
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::EndTranscriptSession {
                room: expected,
                session,
            });
        #[cfg(not(feature = "native-voice"))]
        let _ = session;
        cx.notify();
    }

    /// Sélection d'un détail d'historique : lit mon pouvoir et le contenu du
    /// salon une seule fois, sans jamais commencer une suppression au rendu.
    pub(super) fn transcript_delete_charger_faits(
        &mut self,
        room: String,
        cx: &mut Context<Self>,
    ) {
        if self.transcript_delete.faits_pending.is_some()
            || self.transcript_delete.faits.contains_key(&room)
            || self.transcript_delete.taches.contains_key(&room)
        {
            return;
        }
        let request = self.next_request();
        self.transcript_delete.faits_pending = Some((request, room.clone()));
        #[cfg(not(debug_assertions))]
        let _ = &cx;
        #[cfg(debug_assertions)]
        if self.preview_mode {
            let facts = self.preview_delete_facts(&room);
            self.transcript_delete_faits_arrives(request, room, Ok(facts), cx);
            return;
        }
        self.backend
            .dispatch(Action::TranscriptDeleteFacts { request, room });
    }

    /// Premier clic d'une action destructive : jamais de suppression immédiate,
    /// une confirmation en deux temps porte la portée et les limites.
    pub(super) fn transcript_delete_demander(
        &mut self,
        mode: crate::transcript_delete::ModeSuppression,
        cx: &mut Context<Self>,
    ) {
        let Some(room) = self
            .transcript_viewed
            .clone()
            .filter(|key| !key.is_empty() && !key.starts_with("legacy:"))
        else {
            return;
        };
        if mode == crate::transcript_delete::ModeSuppression::All
            && !self.transcript_delete.supprimer_offert(&room)
        {
            return;
        }
        // File déjà en cours : « Reprendre » plutôt qu'une seconde file.
        if self.transcript_delete.taches.contains_key(&room) {
            self.transcript_delete_reprendre(room, cx);
            return;
        }
        self.transcript_delete.erreur.remove(&room);
        self.transcript_delete.confirmation = Some((room, mode));
        cx.notify();
    }

    /// Recharge depuis le disque les files du compte (démarrage / prochaine
    /// ouverture). La reprise relit le fil avant de reprendre : les ids déjà
    /// redacted sont écartés, aucun doublon.
    pub(super) fn transcript_delete_resume_all(&mut self, cx: &mut Context<Self>) {
        if self.transcript_delete.charge {
            return;
        }
        let account = self.user_id().to_owned();
        if account.is_empty() {
            return;
        }
        self.transcript_delete.charge = true;
        let taches = crate::transcript_delete::lister(&self.backend.directory, &account);
        for tache in taches {
            if tache.termine() || tache.quitte {
                crate::transcript_delete::oublier(&self.backend.directory, &tache);
                continue;
            }
            let room = tache.room.clone();
            self.transcript_delete.taches.insert(room.clone(), tache);
            self.transcript_delete.reprise.insert(room.clone());
            self.transcript_delete_charger_faits(room, cx);
        }
        cx.notify();
    }

    /// « Reprendre » après un 403 ou un échec d'étape : relit le fil puis
    /// continue la même file, sans jamais recréer d'entrées déjà faites.
    pub(super) fn transcript_delete_reprendre(&mut self, room: String, cx: &mut Context<Self>) {
        self.transcript_delete.erreur.remove(&room);
        self.transcript_delete.attente.remove(&room);
        if let Some(tache) = self.transcript_delete.taches.get(&room) {
            if tache.prochain().is_none() {
                // Plus de contenu : reprendre directement les kicks/leave.
                self.transcript_delete_continue(room, cx);
                return;
            }
        }
        self.transcript_delete.reprise.insert(room.clone());
        self.transcript_delete.faits.remove(&room);
        self.transcript_delete_charger_faits(room, cx);
    }

    /// Confirmation d'une suppression : première lecture des faits, puis
    /// démarrage. Aucun appel au rendu.
    pub(super) fn transcript_delete_confirmer(
        &mut self,
        mode: crate::transcript_delete::ModeSuppression,
        cx: &mut Context<Self>,
    ) {
        let Some(room) = self
            .transcript_viewed
            .clone()
            .filter(|key| !key.is_empty() && !key.starts_with("legacy:"))
        else {
            return;
        };
        self.transcript_delete.confirmation = None;
        self.transcript_delete.erreur.remove(&room);
        // Démarrage = relecture fraîche du fil, jamais les faits de l'ouverture
        // du détail (des segments ont pu arriver entre-temps).
        self.transcript_delete.faits.remove(&room);
        self.transcript_delete.demarrer_apres_faits = Some(mode);
        self.transcript_delete_charger_faits(room, cx);
    }

    /// Démarre la file depuis les faits relus. « Supprimer la session »
    /// termine d'abord la session v2 dans le vocal si elle est encore active,
    /// puis pose le tombstone avant toute redaction.
    fn transcript_delete_demarrer(
        &mut self,
        room: String,
        mode: crate::transcript_delete::ModeSuppression,
        facts: crate::transcript_delete::FaitsSuppression,
        cx: &mut Context<Self>,
    ) {
        use crate::transcript_delete::{ModeSuppression, TacheSuppression, construire_file};
        let account = self.user_id().to_owned();
        if account.is_empty() {
            return;
        }
        if mode == ModeSuppression::All
            && !crate::transcript_delete::offre_suppression_complete(Some(facts.power))
        {
            self.transcript_delete.erreur.insert(
                room.clone(),
                t("transcript.deleteStarterOnly").to_owned(),
            );
            cx.notify();
            return;
        }
        let parent = self
            .rooms
            .iter()
            .find(|salon| salon.id == room)
            .and_then(|salon| salon.transcript_parent.clone())
            .unwrap_or_default();
        let session = self
            .transcript_voice_room()
            .as_deref()
            .and_then(|voice| self.transcript_entry(voice, &room))
            .map(|entry| entry.session)
            .filter(|session| !session.is_empty())
            .unwrap_or_default();
        // « Supprimer la session » termine la session v2 du vocal : le moteur
        // vocal revérifie lui-même salon et id avant de publier.
        #[cfg(feature = "native-voice")]
        if mode == ModeSuppression::All
            && self.voice.connected
            && !self.preview_mode
            && !parent.is_empty()
            && !session.is_empty()
            && self
                .voice
                .transcript_link
                .as_ref()
                .is_some_and(|link| link.room == room)
        {
            self.backend
                .voice
                .dispatch(crate::voice::VoiceCommand::EndTranscriptSession {
                    room: parent.clone(),
                    session: session.clone(),
                });
        }
        let file = construire_file(mode, &account, &facts.events);
        let kicks = if mode == ModeSuppression::All {
            facts.members.clone()
        } else {
            Vec::new()
        };
        let deleted_at = chrono::Utc::now().timestamp_millis();
        let mut tache = TacheSuppression::nouvelle(
            &account,
            &room,
            mode,
            &session,
            &parent,
            file,
            kicks,
            deleted_at,
            &account,
        );
        // Une reprise déjà en cours garde ses `done`.
        if let Some(ancienne) = self.transcript_delete.taches.get(&room) {
            tache.done = ancienne.done.clone();
            tache.pending.retain(|id| !tache.done.contains(id));
            tache.total = tache.done.len() + tache.pending.len();
            tache.cursor = tache.done.len();
        }
        self.transcript_delete.attente.remove(&room);
        self.transcript_delete.erreur.remove(&room);
        let _ = crate::transcript_delete::ecrire(&self.backend.directory, &tache);
        self.transcript_delete.taches.insert(room.clone(), tache);
        self.transcript_delete_continue(room, cx);
    }

    /// Avance la file d'un cran. Séquentiel : une seule requête en vol.
    pub(super) fn transcript_delete_continue(&mut self, room: String, cx: &mut Context<Self>) {
        use crate::transcript_delete::ModeSuppression;
        if self.transcript_delete.attente.contains_key(&room)
            || self.transcript_delete.redact_pending.is_some()
            || self.transcript_delete.step_pending.is_some()
        {
            return;
        }
        let Some(tache) = self.transcript_delete.taches.get(&room).cloned() else {
            return;
        };
        if tache.termine() {
            self.transcript_delete_terminee(room, cx);
            return;
        }
        let request = self.next_request();
        let tache = tache;
        // 1. Tombstone, avant la moindre redaction (mode complet).
        if tache.mode == ModeSuppression::All && !tache.tombstone {
            self.transcript_delete.step_pending =
                Some((request, room.clone(), "tombstone".into()));
            self.transcript_delete_persister(&tache);
            #[cfg(debug_assertions)]
            if self.preview_mode {
                self.transcript_delete_preview_trace(json!({
                    "step": "tombstone", "room": room, "by": tache.by,
                    "deleted_at": tache.deleted_at,
                }));
                self.transcript_delete_step_arrive(
                    request, room, "tombstone".into(), Ok(()), cx,
                );
                return;
            }
            self.backend.dispatch(Action::TranscriptDeleteMark {
                request,
                room,
                by: tache.by.clone(),
                deleted_at: tache.deleted_at,
            });
            return;
        }
        // 2. Contenu, un id à la fois.
        if let Some(event) = tache.prochain().map(str::to_owned) {
            self.transcript_delete_persister(&tache);
            self.transcript_delete.redact_pending =
                Some((request, room.clone(), event.clone()));
            #[cfg(debug_assertions)]
            if self.preview_mode {
                self.preview_transcript_redact(request, room, event, cx);
                return;
            }
            self.backend
                .dispatch(Action::TranscriptRedact { request, room, event });
            return;
        }
        // 3. Membres restants (mode complet seulement).
        if let Some(user) = tache.prochaine_expulsion().map(str::to_owned) {
            self.transcript_delete.step_pending =
                Some((request, room.clone(), format!("kick:{user}")));
            #[cfg(debug_assertions)]
            if self.preview_mode {
                self.transcript_delete_preview_trace(json!({
                    "step": "kick", "room": room, "user": user,
                }));
                self.transcript_delete_step_arrive(
                    request, room, format!("kick:{user}"), Ok(()), cx,
                );
                return;
            }
            self.backend.dispatch(Action::TranscriptKick {
                request,
                room,
                user,
            });
            return;
        }
        // 4. Leave + forget, dernier geste.
        // « Retirer ma participation » qui laisse la session sans aucun
        // membre : terminer d'abord le lien v2 dans le vocal, sinon il reste
        // actif sans personne pour inviter ni transcrire. Le moteur vocal
        // revérifie salon, session et lien avant de publier.
        #[cfg(feature = "native-voice")]
        if tache.mode == ModeSuppression::Own {
            self.transcript_end_session_if_last(&tache);
        }
        self.transcript_delete.step_pending = Some((request, room.clone(), "leave".into()));
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.transcript_delete_preview_trace(json!({ "step": "leave", "room": room }));
            self.transcript_delete_step_arrive(request, room, "leave".into(), Ok(()), cx);
            return;
        }
        self.backend
            .dispatch(Action::TranscriptLeaveForget { request, room });
    }

    fn transcript_delete_persister(&self, tache: &crate::transcript_delete::TacheSuppression) {
        let _ = crate::transcript_delete::ecrire(&self.backend.directory, tache);
    }

    /// « Retirer ma participation » : si la session est encore le lien actif
    /// du vocal et que je suis le dernier membre joint du salon de session,
    /// publier `end` dans le vocal avant le leave. Sans cela le lien survit à
    /// tout le monde et le prochain clic Démarrer le reprend pour rien.
    #[cfg(feature = "native-voice")]
    fn transcript_end_session_if_last(&self, tache: &crate::transcript_delete::TacheSuppression) {
        if self.preview_mode || !self.voice.connected {
            return;
        }
        // Faits lus au démarrage de la file : `members` exclut ce compte et
        // ne contient que les membres joints. Absents = on ne sait pas, donc
        // on ne termine pas à l'aveugle.
        let Some(faits) = self.transcript_delete.faits.get(&tache.room) else {
            return;
        };
        let link = self.voice.transcript_link.as_ref();
        if !crate::transcription::last_member_should_end_session(
            link.map(|link| link.id.as_str()),
            link.map(|link| link.room.as_str()),
            &tache.session,
            &tache.room,
            faits.members.len(),
        ) {
            return;
        }
        self.backend
            .voice
            .dispatch(crate::voice::VoiceCommand::EndTranscriptSession {
                room: tache.parent.clone(),
                session: tache.session.clone(),
            });
    }

    /// Faits simulés du harnais : mêmes types et même forme que le backend,
    /// sans serveur. Le pouvoir vient de la fixture du scénario.
    #[cfg(debug_assertions)]
    pub(super) fn preview_delete_facts(
        &self,
        room: &str,
    ) -> crate::transcript_delete::FaitsSuppression {
        let events = self
            .transcripts
            .get(room)
            .map(|events| {
                events
                    .iter()
                    .filter(|event| sion_matrix::TYPES_CONTENU.contains(&event.type_.as_str()))
                    .map(|event| crate::transcript_delete::EvenementContenu {
                        id: event.event_id.clone(),
                        type_: event.type_.clone(),
                        sender: event.sender.clone(),
                        supprime: false,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let moi = self.user_id().to_owned();
        let mut members: Vec<String> = ["@camille:sion.test", "@alex:sion.test", "@lou:sion.test"]
            .into_iter()
            .filter(|id| id != &moi)
            .map(str::to_owned)
            .collect();
        members.sort();
        crate::transcript_delete::FaitsSuppression {
            power: self.preview_delete_power,
            events,
            members,
        }
    }

    /// Redaction simulée : trace chaque tentative, et honore un 429 armé par
    /// `preview-transcript-command.json` avant de réussir le même id.
    #[cfg(debug_assertions)]
    fn preview_transcript_redact(
        &mut self,
        request: u64,
        room: String,
        event: String,
        cx: &mut Context<Self>,
    ) {
        if self.preview_delete_rate.as_deref() == Some(event.as_str()) {
            self.preview_delete_rate = None;
            self.transcript_delete.redact_pending = None;
            self.transcript_delete_preview_trace(json!({
                "step": "redact", "room": room, "event": event,
                "outcome": "rate_limited", "retry_after_ms": 50,
            }));
            self.transcript_delete_attendre(room, 50, cx);
            return;
        }
        self.transcript_delete_preview_trace(json!({
            "step": "redact", "room": room, "event": event, "outcome": "ok",
        }));
        self.transcript_delete_redacted(request, room, event, sion_matrix::IssueRedaction::Reussi, cx);
    }

    /// Ligne de trace du harnais (aucun serveur, aucune redaction réelle).
    #[cfg(debug_assertions)]
    pub(super) fn transcript_delete_preview_trace(&self, value: serde_json::Value) {
        use std::io::Write;
        let path = self
            .backend
            .directory
            .join("preview-transcript-delete.jsonl");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{value}");
        }
    }

    /// État de suppression du détail regardé, pour les assertions du harnais.
    #[cfg(debug_assertions)]
    pub(super) fn preview_delete_state(&self) -> serde_json::Value {
        let room = self
            .transcript_viewed
            .as_deref()
            .filter(|room| !room.is_empty() && !room.starts_with("legacy:"))
            .unwrap_or_default();
        let tache = self.transcript_delete.tache(room);
        json!({
            "room": room,
            "pouvoir": self.transcript_delete.pouvoir_pour(room),
            "all_offert": self.transcript_delete.supprimer_offert(room),
            "confirmation": self.transcript_delete.confirmation.as_ref().map(|(_, mode)| mode.nom()),
            "erreur": self.transcript_delete.erreur.get(room),
            "attente_ms": self.transcript_delete.attente.get(room),
            "tache": tache.map(|tache| {
                let (done, total) = tache.progression();
                json!({
                    "mode": tache.mode.nom(),
                    "pending": tache.pending.len(),
                    "done": done,
                    "total": total,
                    "kicks": tache.kicks.len(),
                    "tombstone": tache.tombstone,
                })
            }),
        })
    }

    /// Faits reçus : pouvoir mémorisé, file éventuellement reprise, puis
    /// démarrage différé après confirmation.
    pub(super) fn transcript_delete_faits_arrives(
        &mut self,
        request: u64,
        room: String,
        result: Result<crate::transcript_delete::FaitsSuppression, String>,
        cx: &mut Context<Self>,
    ) {
        if self.transcript_delete.faits_pending.as_ref() != Some(&(request, room.clone())) {
            return;
        }
        self.transcript_delete.faits_pending = None;
        let facts = match result {
            Ok(facts) => facts,
            Err(message) => {
                self.transcript_delete.erreur.insert(room, message);
                return;
            }
        };
        self.transcript_delete
            .pouvoir
            .insert(room.clone(), facts.power);
        self.transcript_delete
            .faits
            .insert(room.clone(), facts.clone());
        if self.transcript_delete.reprise.remove(&room) {
            if let Some(tache) = self.transcript_delete.taches.get_mut(&room) {
                let redacted: HashSet<String> = facts
                    .events
                    .iter()
                    .filter(|event| event.supprime)
                    .map(|event| event.id.clone())
                    .collect();
                let presents: Vec<String> =
                    facts.events.iter().map(|event| event.id.clone()).collect();
                tache.reprendre(&redacted, &presents);
                if tache.mode == crate::transcript_delete::ModeSuppression::All {
                    tache.kicks = facts.members.clone();
                }
                let tache = tache.clone();
                self.transcript_delete_persister(&tache);
            }
        }
        if let Some(mode) = self.transcript_delete.demarrer_apres_faits.take() {
            self.transcript_delete_demarrer(room, mode, facts, cx);
        } else if self.transcript_delete.taches.contains_key(&room) {
            self.transcript_delete_continue(room.clone(), cx);
        }
        // Une seule lecture de faits en vol : enchaîne la file suivante de la
        // reprise au démarrage.
        if self.transcript_delete.faits_pending.is_none() {
            if let Some(suivante) = self.transcript_delete.reprise.iter().next().cloned() {
                self.transcript_delete_charger_faits(suivante, cx);
            }
        }
    }

    /// Issue d'une redaction : 404 = fait, 429/5xx = attente et même id, 403
    /// = arrêt avec la file intacte.
    pub(super) fn transcript_delete_redacted(
        &mut self,
        request: u64,
        room: String,
        event: String,
        issue: sion_matrix::IssueRedaction,
        cx: &mut Context<Self>,
    ) {
        if self.transcript_delete.redact_pending.as_ref()
            != Some(&(request, room.clone(), event.clone()))
        {
            return;
        }
        self.transcript_delete.redact_pending = None;
        let Some(tache) = self.transcript_delete.taches.get_mut(&room) else {
            return;
        };
        if tache.prochain() != Some(event.as_str()) {
            // Réponse périmée (reprise, autre id) : ne consomme jamais un
            // autre événement. Un id déjà fait relance simplement la file.
            if tache.done.contains(&event) {
                self.transcript_delete_continue(room, cx);
            }
            return;
        }
        let etape = tache.appliquer(&issue);
        let tache = tache.clone();
        self.transcript_delete_persister(&tache);
        match etape {
            crate::transcript_delete::Etape::Continuer => {
                self.transcript_delete_continue(room, cx)
            }
            crate::transcript_delete::Etape::Attendre(ms) => {
                self.transcript_delete_attendre(room, ms, cx)
            }
            crate::transcript_delete::Etape::Bloque => {
                self.transcript_delete
                    .erreur
                    .insert(room.clone(), t("transcript.deleteForbidden").to_owned());
                cx.notify();
            }
        }
    }


    /// Résultat d'une étape (tombstone, kick, leave). Un kick en échec ne
    /// bloque pas le leave ; un tombstone ou un leave en échec s'arrête avec
    /// la file intacte et « Reprendre ».
    pub(super) fn transcript_delete_step_arrive(
        &mut self,
        request: u64,
        room: String,
        step: String,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        if self.transcript_delete.step_pending.as_ref() != Some(&(request, room.clone(), step.clone())) {
            return;
        }
        self.transcript_delete.step_pending = None;
        if step == "tombstone" {
            if result.is_ok() {
                if let Some(tache) = self.transcript_delete.taches.get_mut(&room) {
                    tache.tombstone = true;
                    let tache = tache.clone();
                    self.transcript_delete_persister(&tache);
                }
            } else if let Err(message) = &result {
                self.transcript_delete.erreur.insert(room.clone(), message.clone());
            }
        } else if step.starts_with("kick:") {
            if let Some(tache) = self.transcript_delete.taches.get_mut(&room) {
                tache.expulsion_traitee();
                let tache = tache.clone();
                self.transcript_delete_persister(&tache);
            }
        } else if step == "leave" {
            if result.is_ok() {
                if let Some(tache) = self.transcript_delete.taches.get_mut(&room) {
                    tache.quitte = true;
                    let tache = tache.clone();
                    self.transcript_delete_persister(&tache);
                }
                self.transcript_delete_terminee(room, cx);
                return;
            } else if let Err(message) = &result {
                self.transcript_delete.erreur.insert(room.clone(), message.clone());
            }
        }
        self.transcript_delete_continue(room, cx);
    }

    /// Attente affichée puis reprise automatique du même id.
    fn transcript_delete_attendre(&mut self, room: String, ms: u64, cx: &mut Context<Self>) {
        let attente = ms.max(1);
        self.transcript_delete.attente.insert(room.clone(), attente);
        cx.notify();
        let view = cx.entity().downgrade();
        cx.spawn(async move |_this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(attente))
                .await;
            let _ = view.update(cx, |this, cx| {
                this.transcript_delete.attente.remove(&room);
                this.transcript_delete_continue(room.clone(), cx);
            });
        })
        .detach();
    }

    /// Fin de la file : le salon de session disparaît de l'historique local,
    /// la file est effacée et mon ASR s'arrête si cette session tournait.
    pub(super) fn transcript_delete_terminee(&mut self, room: String, cx: &mut Context<Self>) {
        let Some(tache) = self.transcript_delete.taches.get(&room).cloned() else {
            return;
        };
        crate::transcript_delete::oublier(&self.backend.directory, &tache);
        self.transcript_supprimes.insert(room.clone());
        self.transcripts.remove(&room);
        self.transcript_delete.oublier_salon(&room);
        self.transcript_stop_asr_for(&room, Some(&tache.parent), Some(&tache.session));
        if self.transcript_viewed.as_deref() == Some(room.as_str()) {
            self.transcript_viewed = None;
            self.transcript_tab_history = true;
        }
        self.cancel_transcript_end();
        // File suivante éventuelle de la reprise au démarrage : une seule
        // opération en vol, celle-ci vient de se terminer.
        if let Some(suivante) = self.transcript_delete.reprise.iter().next().cloned() {
            self.transcript_delete_charger_faits(suivante, cx);
        }
        cx.notify();
    }

    /// Arrête mon ASR quand le salon supprimé est bien la session liée au
    /// vocal courant (plan 4.9 : arrêt avant leave/forget).
    fn transcript_stop_asr_for(&mut self, room: &str, parent: Option<&str>, session: Option<&str>) {
        let _ = session;
        let liee = self
            .voice
            .transcript_link
            .as_ref()
            .map(|lien| lien.room.as_str());
        if crate::transcript_delete::tombe_stoppe_asr(
            self.voice.room.as_deref(),
            parent,
            liee,
            room,
        ) {
            self.voice.transcription_armed = false;
            self.voice.transcribing = false;
            #[cfg(feature = "native-voice")]
            if let Some(parent) = parent.filter(|parent| !parent.is_empty()) {
                self.backend
                    .voice
                    .dispatch(crate::voice::VoiceCommand::TranscriptionArmed {
                        room: parent.to_owned(),
                        armed: false,
                        preferences: self.preferences.clone(),
                    });
            }
        }
    }

    /// Tombstone vu en direct ou à la synchro : quitter, oublier, arrêter
    /// l'ASR et retirer la session de l'historique (plan 3.3.9).
    pub(super) fn transcript_session_deleted(
        &mut self,
        event: &EvenementSion,
        cx: &mut Context<Self>,
    ) {
        let room = event.salon.clone();
        // Mon propre tombstone (mode complet) revient par la synchro pendant
        // que ma file travaille : elle le gère, le tombstone ne doit pas la
        // préempter.
        if self.transcript_delete.taches.contains_key(&room)
            && event.sender == self.user_id().to_owned()
        {
            return;
        }
        let parent = self
            .rooms
            .iter()
            .find(|salon| salon.id == room)
            .and_then(|salon| salon.transcript_parent.clone());
        let liee = self
            .voice
            .transcript_link
            .as_ref()
            .map(|lien| lien.room.clone());
        self.transcript_stop_asr_for(&room, parent.as_deref(), liee.as_deref());
        self.transcript_supprimes.insert(room.clone());
        self.transcripts.remove(&room);
        self.transcript_delete.oublier_salon(&room);
        if let Some(tache) = crate::transcript_delete::lire(
            &self.backend.directory,
            &self.user_id().to_owned(),
            &room,
        ) {
            crate::transcript_delete::oublier(&self.backend.directory, &tache);
        }
        if self.transcript_viewed.as_deref() == Some(room.as_str()) {
            self.transcript_viewed = None;
            self.transcript_tab_history = true;
        }
        self.cancel_transcript_end();
        #[cfg(debug_assertions)]
        if self.preview_mode {
            self.transcript_delete_preview_trace(json!({
                "step": "tombstone-seen", "room": room,
            }));
            cx.notify();
            return;
        }
        let request = self.next_request();
        self.backend.dispatch(Action::TranscriptLeaveForget { request, room });
        cx.notify();
    }

    /// ACK local d'une fin de session publiée : le panneau affiche l'état
    /// terminé sans attendre l'écho Matrix. L'écho, lui, retombe sur le même
    /// id et ne rejoue rien ; un échec d'envoi n'appelle jamais cette
    /// fonction.
    pub(super) fn transcript_session_ended_locally(
        &mut self,
        room: &str,
        session: &str,
        ts: i64,
    ) {
        if session.is_empty() {
            return;
        }
        let sender = self.user_id().to_owned();
        let entries = self.transcripts.entry(room.to_owned()).or_default();
        let already = entries.iter().any(|event| {
            event.type_ == SESSION_TYPE
                && event.content["action"].as_str() == Some("end")
                && event.content["id"].as_str() == Some(session)
        });
        if !already {
            entries.push(sion_matrix::EvenementSion {
                salon: room.to_owned(),
                event_id: format!("$local-transcript-end-{session}"),
                type_: SESSION_TYPE.to_owned(),
                sender,
                ts,
                content: json!({ "action": "end", "id": session, "ts": ts, "v": 1 }),
            });
            if entries.len() > 2000 {
                entries.drain(..entries.len() - 2000);
            }
        }
        self.cancel_transcript_end();
    }

    pub(super) fn render_transcripts(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(room) = self.transcript_voice_room() else {
            self.cancel_transcript_end();
            return div()
                .flex_1()
                .min_h_0()
                .p(px(12.))
                .child(self.caption(t(
                    "gpui.ui.join_a_voice_channel_to_participate_in_transcription",
                )))
                .into_any_element();
        };
        self.transcript_sync_room(&room);
        let model = self.transcript_model(&room);
        if self.transcript_end_confirm {
            let session_ok = model.session_active()
                && self.transcript_end_session.as_deref()
                    == model.current.as_ref().map(|current| current.id.as_str());
            let panel_visible = self
                .preferences
                .panels
                .iter()
                .any(|panel| panel == "transcription");
            if !session_ok
                || self.transcript_end_room.as_deref() != Some(room.as_str())
                || self.transcript_tab_history
                || !panel_visible
                || !self.voice.connected
            {
                self.cancel_transcript_end();
            }
        }
        if let Some(viewed) = self.transcript_viewed.as_deref() {
            let known = self
                .transcript_entries(&room)
                .iter()
                .any(|entry| entry.key == viewed);
            if !known {
                self.transcript_viewed = None;
            }
        }
        let horizontal = crate::layout::horizontal(
            self.preferences
                .panel_positions
                .get("transcription")
                .map(String::as_str)
                .unwrap_or("right"),
        );
        let users = self.transcript_room_users(&room);
        let header = self.transcript_tabs(horizontal, cx);
        let state = self.transcript_state_panel(&model, horizontal, &users, cx);
        let body = self.transcript_body(&model, horizontal, &users, cx);
        let viewed_detail = self.transcript_tab_history && self.transcript_viewed.is_some();
        let live_scope = if self.transcript_tab_history {
            Vec::new()
        } else {
            self.transcript_scope(None).segments
        };
        let show_artifacts = viewed_detail
            || (!self.transcript_tab_history
                && !live_scope.is_empty()
                && !model.session_active());
        let artifacts = if show_artifacts {
            self.transcript_artifacts(&model, horizontal, &users, cx)
        } else {
            self.forget_preview_bounds("transcript-export");
            div().into_any_element()
        };
        if horizontal {
            let artifacts_scroll = div()
                .id("transcript-artifacts-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(artifacts);
            let tools = div()
                .id("transcription-tools")
                .w(relative(0.30))
                .min_w(px(140.))
                .flex_shrink_0()
                .min_h_0()
                .flex()
                .flex_col()
                .child(header)
                .child(state)
                .child(self.with_scrollbar(
                    "transcript-artifacts-scroll",
                    ScrollbarAxis::Vertical,
                    artifacts_scroll,
                ));
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap(px(8.))
                .px(px(10.))
                .pb(px(8.))
                .on_scroll(cx.listener(|this, _, _, cx| {
                    if this.transcript_end_confirm {
                        this.cancel_transcript_end();
                        cx.notify();
                    }
                }))
                .child(tools)
                .child(body)
                .into_any_element()
        } else {
            let mut column = div()
                .id("transcription-body")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .on_scroll(cx.listener(|this, _, _, cx| {
                    if this.transcript_end_confirm {
                        this.cancel_transcript_end();
                        cx.notify();
                    }
                }))
                .child(header)
                .child(state)
                .child(body);
            if show_artifacts {
                column = column.child(artifacts);
            }
            column.into_any_element()
        }
    }

    fn transcript_tabs(&self, horizontal: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let history = self.transcript_tab_history;
        let tab = |selected: bool, d: Stateful<Div>| {
            d.flex_1()
                .justify_center()
                .px(px(6.))
                .py(px(if horizontal { 2. } else { 5. }))
                .rounded(px(8.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .when(selected, |d| d.bg(p.highest).text_color(p.text))
                .when(!selected, |d| d.text_color(p.muted).hover(|s| s.bg(p.high)))
        };
        let live = tab(
            !history,
            self.bare_control(
                "transcript-tab-live",
                UiAction::TranscriptTab(false),
                cx,
            ),
        )
        .child(t("transcript.tabLive"))
        .child(self.record_bounds("transcript-tab-live"));
        let past = tab(
            history,
            self.bare_control(
                "transcript-tab-history",
                UiAction::TranscriptTab(true),
                cx,
            ),
        )
        .child(t("transcript.tabHistory"))
        .child(self.record_bounds("transcript-tab-history"));
        div()
            .id("transcript-header")
            .relative()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .px(px(if horizontal { 0. } else { 12. }))
            .pt(px(if horizontal { 0. } else { 10. }))
            .pb(px(if horizontal { 2. } else { 8. }))
            .border_b_1()
            .border_color(p.outline_variant)
            .child(self.record_bounds("transcript-tabs"))
            .child(
                div()
                    .flex()
                    .gap(px(4.))
                    .p(px(if horizontal { 1. } else { 3. }))
                    .rounded(px(10.))
                    .bg(p.card)
                    .child(live)
                    .child(past),
            )
            .into_any_element()
    }

    fn transcript_box(&self, horizontal: bool, text: impl Into<SharedString>) -> Div {
        div()
            .p(px(if horizontal { 5. } else { 8. }))
            .rounded(px(8.))
            .bg(self.palette.card)
            .text_color(self.palette.muted)
            .text_size(px(if horizontal { 11. } else { 12. }))
            .line_height(relative(1.45))
            .child(text.into())
    }

    fn transcript_detail_title(&self, model: &RoomTranscript, viewed: &str) -> (String, String) {
        let Some(voice_room) = self.transcript_voice_room() else {
            return (String::new(), String::new());
        };
        let Some(entry) = self.transcript_entry(&voice_room, viewed) else {
            return (String::new(), String::new());
        };
        if entry.key.is_empty() {
            let first = model
                .segments_for(LEGACY_SESSION)
                .first()
                .map(|segment| segment.t0)
                .unwrap_or_default();
            return (
                t("gpui.ui.previous_transcripts").to_owned(),
                format!(
                    "{} · {}",
                    transcript_date(first),
                    t_args(
                        "transcript.segmentCount",
                        &[("count", model.legacy_count().to_string())]
                    )
                ),
            );
        }
        let clock = transcript_clock(entry.started_at);
        let title = match entry.ended_at {
            Some(end) => format!(
                "{} · {}–{}",
                transcript_date(entry.started_at),
                clock,
                transcript_clock(end)
            ),
            None => format!(
                "{} · {} · {}",
                transcript_date(entry.started_at),
                clock,
                t("transcript.sessionOngoing")
            ),
        };
        let started_by = model
            .sessions
            .iter()
            .find(|session| session.id == entry.session)
            .map(|session| session.started_by.clone())
            .unwrap_or_default();
        let subtitle = if started_by.is_empty() {
            String::new()
        } else {
            localpart(&started_by)
        };
        (title, subtitle)
    }

    /// Actions destructives du détail historique. Deux temps : le premier
    /// clic ouvre une confirmation qui dit exactement ce qui reste sur le
    /// serveur ; la file n'est créée qu'à la confirmation. Rien n'est peint
    /// pour une session legacy (aucun contenu v2 à supprimer).
    fn transcript_delete_controls(
        &mut self,
        room: &str,
        horizontal: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::transcript_delete::ModeSuppression;
        let p = self.palette;
        let mut zone = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(self.record_bounds("transcript-delete"));
        if room.is_empty() || room.starts_with("legacy:") {
            return div().into_any_element();
        }
        let taille = px(if horizontal { 10. } else { 11. });
        if let Some(tache) = self.transcript_delete.tache(room) {
            let (done, total) = tache.progression();
            zone = zone.child(
                div()
                    .text_size(taille)
                    .text_color(p.muted)
                    .child(t_args(
                        "transcript.deleteProgress",
                        &[("done", done.to_string()), ("total", total.to_string())],
                    ))
                    .child(self.record_bounds("transcript-delete-progress")),
            );
            if let Some(ms) = self.transcript_delete.attente.get(room) {
                let seconds = (*ms).div_ceil(1000).max(1);
                zone = zone.child(
                    div()
                        .text_size(taille)
                        .text_color(p.muted)
                        .child(t_args(
                            "transcript.deleteWaiting",
                            &[("seconds", seconds.to_string())],
                        ))
                        .child(self.record_bounds("transcript-delete-waiting")),
                );
            }
            if let Some(erreur) = self.transcript_delete.erreur.get(room) {
                zone = zone
                    .child(
                        div()
                            .text_size(taille)
                            .text_color(p.error)
                            .line_clamp(3)
                            .child(erreur.clone())
                            .child(self.record_bounds("transcript-delete-error")),
                    )
                    .child(self.transcript_small(
                        "transcript-delete-resume",
                        t("transcript.deleteResume"),
                        UiAction::TranscriptDeleteResume,
                        false,
                        horizontal,
                        cx,
                    ));
            }
            return zone.into_any_element();
        }
        if let Some((confirme_room, mode)) = self.transcript_delete.confirmation.clone() {
            if confirme_room != room {
                return zone.into_any_element();
            }
            let aide = match mode {
                ModeSuppression::Own => t("transcript.deleteMineHelp"),
                ModeSuppression::All => t("transcript.deleteAllHelp"),
            };
            zone = zone
                .child(
                    div()
                        .id("transcript-delete-confirm-text")
                        .text_size(taille)
                        .line_height(relative(1.4))
                        .text_color(p.text)
                        .child(aide)
                        .child(self.record_bounds("transcript-delete-confirm-text")),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(self.transcript_small(
                            "transcript-delete-cancel",
                            t("transcript.deleteCancel"),
                            UiAction::TranscriptDeleteCancel,
                            false,
                            horizontal,
                            cx,
                        ))
                        .child(
                            self.danger_control(
                                "transcript-delete-confirm",
                                UiAction::TranscriptDeleteConfirm,
                                cx,
                            )
                            .relative()
                            .px(px(10.))
                            .py(px(5.))
                            .rounded(px(8.))
                            .text_size(taille)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("transcript.deleteConfirm"))
                            .child(self.record_bounds("transcript-delete-confirm")),
                        ),
                );
            return zone.into_any_element();
        }
        let mut actions = div().flex().flex_wrap().gap(px(6.)).child(self.danger_control(
            "transcript-delete-mine",
            UiAction::TranscriptDeleteMine,
            cx,
        )
        .relative()
        .px(px(9.))
        .py(px(5.))
        .rounded(px(8.))
        .text_size(taille)
        .font_weight(FontWeight::SEMIBOLD)
        .child(t("transcript.deleteMine"))
        .child(self.record_bounds("transcript-delete-mine")));
        if self.transcript_delete.supprimer_offert(room) {
            actions = actions.child(
                self.danger_control(
                    "transcript-delete-all",
                    UiAction::TranscriptDeleteAll,
                    cx,
                )
                .relative()
                .px(px(9.))
                .py(px(5.))
                .rounded(px(8.))
                .text_size(taille)
                .font_weight(FontWeight::SEMIBOLD)
                .child(t("transcript.deleteAll"))
                .child(self.record_bounds("transcript-delete-all")),
            );
        }
        zone.child(actions)
            .child(
                div()
                    .text_size(px(if horizontal { 9. } else { 10. }))
                    .text_color(p.muted)
                    .line_height(relative(1.3))
                    .child(t("transcript.deleteHint")),
            )
            .into_any_element()
    }

    fn transcript_state_panel(
        &mut self,
        model: &RoomTranscript,
        horizontal: bool,
        users: &[sion_matrix::UtilisateurVocal],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let can_transcribe = self.voice.connected;
        let voice_room = self.transcript_voice_room();
        // Sondes des contrôles conditionnels : `record_bounds` garde sinon le
        // rectangle d'un bouton disparu (Annuler après annulation, Démarrer
        // après démarrage, Retour hors du détail).
        let history_list_state =
            self.transcript_tab_history && self.transcript_viewed.is_none();
        let history_loading = history_list_state
            && voice_room
                .as_deref()
                .is_some_and(|room| self.transcript_history.is_loading(room));
        let history_failed = history_list_state
            && voice_room
                .as_deref()
                .is_some_and(|room| self.transcript_history.error_for(room).is_some());
        let waiting_state = !self.transcript_tab_history
            && !model.session_active()
            && (self.voice.transcription_armed || self.voice.transcribing);
        let start_state = !self.transcript_tab_history
            && !model.session_active()
            && can_transcribe;
        let detail_state = self.transcript_tab_history && self.transcript_viewed.is_some();
        let selected_room = self
            .transcript_viewed
            .clone()
            .filter(|key| !key.is_empty() && !key.starts_with("legacy:"));
        let selected_loading = selected_room
            .as_deref()
            .is_some_and(|room| self.transcript_history.is_loading(room));
        let selected_failed = selected_room
            .as_deref()
            .and_then(|room| self.transcript_history.error_for(room))
            .map(str::to_owned);
        let active_state = !self.transcript_tab_history && model.session_active();
        let running = self.voice.transcription_armed || self.voice.transcribing;
        let pending_invite = self.transcript_pending_invite(model);
        let model_ready = self.transcription_model_ready();
        if !waiting_state {
            self.forget_preview_bounds("transcript-cancel");
        }
        if !start_state {
            self.forget_preview_bounds("transcript-start");
        }
        if !detail_state {
            self.forget_preview_bounds("transcript-back");
            self.forget_preview_bounds("transcript-detail");
        }
        if !selected_loading {
            self.forget_preview_bounds("transcript-selected-loading");
        }
        if selected_failed.is_none() {
            self.forget_preview_bounds("transcript-selected-error");
            self.forget_preview_bounds("transcript-selected-retry");
        }
        if !active_state {
            self.forget_preview_bounds("transcript-session-active");
        }
        let controls = active_state && can_transcribe && !self.voice.transcript_waiting;
        if !(controls && !self.transcript_end_confirm) {
            self.forget_preview_bounds("transcript-voice");
            self.forget_preview_bounds("transcript-end");
        }
        if !(controls && self.transcript_end_confirm) {
            self.forget_preview_bounds("transcript-end-confirm");
            self.forget_preview_bounds("transcript-end-cancel");
        }
        if !history_failed {
            self.forget_preview_bounds("transcript-history-error");
            self.forget_preview_bounds("transcript-retry");
        }
        if !history_loading {
            self.forget_preview_bounds("transcript-history-loading");
        }
        if model_ready {
            self.forget_preview_bounds("transcription-model");
        }
        let mut content = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            // Bande : 98 px pour les onglets, l'état et une rangée de contrôles.
            .gap(px(if horizontal { 2. } else { 8. }));
        let mut filled = false;
        if self.transcript_tab_history {
            if self.transcript_viewed.is_none() {
                if history_loading {
                    content = content.child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(t("transcript.historyLoading"))
                            .child(self.record_bounds("transcript-history-loading")),
                    );
                    filled = true;
                } else if history_failed {
                    content = content
                        .child(
                            self.transcript_box(
                                horizontal,
                                t("gpui.ui.transcript_history_failed"),
                            )
                            .child(self.record_bounds("transcript-history-error")),
                        )
                        .child(self.transcript_small(
                            "transcript-retry",
                            t("gpui.ui.retry_transcript_history"),
                            UiAction::TranscriptRetry,
                            false,
                            horizontal,
                            cx,
                        ));
                    filled = true;
                }
            } else if let Some(viewed) = self.transcript_viewed.clone() {
                let label = format!("← {}", t("transcript.backToSessions"));
                content = content.child(self.transcript_small(
                    "transcript-back",
                    label,
                    UiAction::TranscriptView(None),
                    false,
                    horizontal,
                    cx,
                ));
                let (title, subtitle) = self.transcript_detail_title(model, &viewed);
                if selected_loading {
                    content = content.child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(t("transcript.historyLoading"))
                            .child(self.record_bounds("transcript-selected-loading")),
                    );
                } else if let Some(error) = selected_failed {
                    content = content
                        .child(
                            self.transcript_box(horizontal, error)
                                .child(self.record_bounds("transcript-selected-error")),
                        )
                        .child(self.transcript_small(
                            "transcript-selected-retry",
                            t("gpui.ui.voice_reference_retry"),
                            UiAction::TranscriptRetry,
                            false,
                            horizontal,
                            cx,
                        ));
                }
                if !horizontal {
                    content = content
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(title),
                                )
                                .when(!subtitle.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .text_size(px(10.))
                                            .text_color(p.muted)
                                            .child(subtitle),
                                    )
                                }),
                        )
                        .child(self.record_bounds("transcript-detail"));
                }
                if !viewed.is_empty() && !viewed.starts_with("legacy:") {
                    content = content.child(self.transcript_delete_controls(
                        &viewed, horizontal, cx,
                    ));
                }
                filled = true;
            }
        } else if let Some(session) = &model.current {
            if session.active() {
                // Notre voix ne compte que si elle alimente vraiment la
                // session : un lien v2 sans adhésion n'en transcrit rien.
                let mine = !pending_invite && running;
                // Texte en flux bloc, point en absolu, troncature sans
                // `whitespace_nowrap` (comme les noms du panneau Membres).
                // GPUI fige la première mesure d'un texte `nowrap` et la
                // dernière d'un texte qui passe à la ligne : l'ancienne rangée
                // `w_full` + `flex_1` finissait mesurée à largeur nulle sous
                // Windows et chaque lettre passait à la ligne par-dessus le
                // module. Ici la largeur suit toujours la colonne.
                let line = |text: String, size: f32, color: Hsla| {
                    div()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(size))
                        .line_height(relative(if horizontal { 1.15 } else { 1.5 }))
                        .text_color(color)
                        .child(text)
                };
                let since = t_args(
                    "gpui.transcript.liveSince",
                    &[("time", transcript_clock(session.ts))],
                );
                let voices = t_args(
                    "gpui.transcript.voices",
                    &[(
                        "count",
                        (self.voice.armed_peers.len() + usize::from(mine)).to_string(),
                    )],
                );
                let confirming = can_transcribe && self.transcript_end_confirm;
                let mut status = div().relative().min_w_0().pl(px(16.)).child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(if horizontal { 4. } else { 6. }))
                        .size(px(8.))
                        .rounded_full()
                        .bg(p.error),
                );
                // Bande de 100 px : une seule ligne d'état ; la question de la
                // confirmation la remplace, à hauteur constante.
                status = if horizontal && confirming {
                    status.child(line(t("gpui.transcript.endConfirm").to_owned(), 11., p.text))
                } else if horizontal {
                    status.child(line(format!("{since} · {voices}"), 11., p.text))
                } else {
                    status
                        .child(line(since, 12., p.text))
                        .child(line(voices, 10., p.muted))
                };
                content = content
                    .child(self.record_bounds("transcript-session-active"))
                    .child(status);
                if can_transcribe && !self.voice.transcript_waiting {
                    if pending_invite && running {
                        // Lien v2 sans adhésion : la voix attend d'être admise.
                        content = content
                            .child(self.transcript_box(horizontal, t("transcript.waitingJoin")));
                    }
                    if confirming {
                        content = content.child(self.transcript_end_confirmation(horizontal, cx));
                    } else {
                        let state = if pending_invite && running {
                            t("gpui.transcript.myVoiceWaiting")
                        } else if running {
                            t("gpui.transcript.myVoiceOn")
                        } else {
                            t("gpui.transcript.myVoiceOff")
                        };
                        content = content.child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(self.transcript_voice_switch(running, state, horizontal, cx))
                                .child(self.transcript_end_button(horizontal, cx)),
                        );
                    }
                }
                if self.voice.transcript_waiting {
                    content = content.child(
                        self.transcript_box(horizontal, t("transcript.waitingJoin"))
                            .child(self.record_bounds("transcript-waiting")),
                    );
                    if self.voice.transcript_wait_retry {
                        content = content.child(self.transcript_small(
                            "transcript-join-retry",
                            t("transcript.retryJoin"),
                            UiAction::TranscriptMic(true),
                            false,
                            horizontal,
                            cx,
                        ));
                    }
                }
                if let Some(at) = self.voice.transcript_joined_at {
                    content = content.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .text_size(px(10.5))
                            .line_height(relative(1.4))
                            .text_color(p.muted)
                            .child(t_args("transcript.joinedAt", &[("time", transcript_clock(at))]))
                            .child(self.record_bounds("transcript-joined-note")),
                    );
                }
                filled = true;
            }
        }
        if !self.transcript_tab_history && !model.session_active() && self.voice.transcribing {
            content = content
                .child(self.transcript_box(
                    horizontal,
                    t("gpui.ui.transcribing_your_microphone"),
                ))
                .child(self.transcript_small(
                    "transcript-cancel",
                    t("transcript.cancel"),
                    UiAction::TranscriptMic(false),
                    true,
                    horizontal,
                    cx,
                ));
            filled = true;
        } else if !self.transcript_tab_history
            && !model.session_active()
            && self.voice.transcription_armed
        {
            content = content
                .child(self.transcript_box(
                    horizontal,
                    t("transcript.waitingPeer"),
                ))
                .child(self.transcript_small(
                    "transcript-cancel",
                    t("transcript.cancel"),
                    UiAction::TranscriptMic(false),
                    true,
                    horizontal,
                    cx,
                ));
            filled = true;
        } else if !self.transcript_tab_history && !model.session_active() {
            if !self.voice.armed_peers.is_empty() {
                let names = self
                    .voice
                    .armed_peers
                    .iter()
                    .map(|identity| {
                        speaker_name(identity, users)
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                content = content.child(
                    div()
                        .p(px(if horizontal { 5. } else { 8. }))
                        .rounded(px(8.))
                        .bg(p.secondary_container)
                        .text_color(p.text)
                        .text_size(px(if horizontal { 11. } else { 12. }))
                        .line_height(relative(1.45))
                        .child(t_args("transcript.invitation", &[("name", names)])),
                );
            }
            if can_transcribe {
                let peers = !self.voice.armed_peers.is_empty();
                content = content.child(self.transcript_primary(
                    "transcript-start",
                    t(if peers {
                        "transcript.joinInvite"
                    } else {
                        "transcript.start"
                    }),
                    Some(UiAction::TranscriptMic(true)),
                    horizontal,
                    cx,
                ));
                if !peers {
                    content = content.child(
                        div()
                            .text_size(px(10.))
                            .text_color(p.muted)
                            .line_height(relative(1.4))
                            .child(t("transcript.startHint")),
                    );
                }
            } else {
                content = content.child(self.caption(t(
                    "gpui.ui.join_a_voice_channel_to_participate_in_transcription",
                )));
            }
            filled = true;
        }
        if !model_ready {
            // Le modèle se choisit et se télécharge dans Paramètres → Canal :
            // le panneau n'ouvre plus d'explorateur de fichiers, il y renvoie.
            content = content
                .child(self.caption(t(
                    "gpui.ui.choose_a_transcription_model_in_audio_settings",
                )))
                .child(self.transcript_small(
                    "transcription-model",
                    t("gpui.ui.open_settings"),
                    UiAction::OpenTranscriptionSettings,
                    false,
                    horizontal,
                    cx,
                ));
            filled = true;
        }
        if !filled {
            return div().into_any_element();
        }
        let content = content.child(self.record_bounds("transcript-content"));
        div()
            .id("transcript-state")
            .relative()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .px(px(if horizontal { 0. } else { 12. }))
            .py(px(if horizontal { 3. } else { 10. }))
            .border_b_1()
            .border_color(p.outline_variant)
            .child(self.record_bounds("transcript-state"))
            .child(content)
            .into_any_element()
    }

    /// Interrupteur « Ma voix » : transcrite ou non. Toute la pastille est
    /// cliquable ; même piste que `switch_control` des réglages.
    fn transcript_voice_switch(
        &self,
        on: bool,
        state: &str,
        horizontal: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        // Bande de 100 px : piste et marges réduites pour tenir sous les onglets.
        let (track_w, track_h, knob) = if horizontal { (26., 14., 10.) } else { (30., 18., 12.) };
        let inset = (track_h - knob) / 2.;
        let track = div()
            .relative()
            .flex_shrink_0()
            .w(px(track_w))
            .h(px(track_h))
            .rounded_full()
            .bg(if on { p.accent } else { p.highest })
            .child(
                div()
                    .absolute()
                    .top(px(inset))
                    .left(px(if on { track_w - knob - inset } else { inset }))
                    .size(px(knob))
                    .rounded_full()
                    .bg(if on { p.on_accent } else { p.muted }),
            );
        self.bare_control("transcript-voice", UiAction::TranscriptMic(!on), cx)
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(if horizontal { 6. } else { 10. }))
            .py(px(if horizontal { 1. } else { 6. }))
            .rounded(px(8.))
            .bg(p.high)
            .hover(|style| style.bg(p.highest))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_size(px(if horizontal { 11. } else { 12. }))
                    .child(
                        div()
                            .flex()
                            .gap(px(4.))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(t("gpui.transcript.myVoice")),
                            )
                            .child(div().text_color(p.muted).child(state.to_owned())),
                    ),
            )
            .child(track)
            .child(self.record_bounds("transcript-voice"))
    }

    /// « Terminer » : visible mais secondaire (contour rouge), il ne fait
    /// qu'ouvrir la confirmation qui fige la session visée.
    fn transcript_end_button(&self, horizontal: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        self.bare_control("transcript-end", UiAction::TranscriptEndAsk, cx)
            .relative()
            .flex_shrink_0()
            .px(px(if horizontal { 8. } else { 12. }))
            .py(px(if horizontal { 1. } else { 6. }))
            .rounded(px(8.))
            .border_1()
            .border_color(p.error)
            .text_color(p.error)
            .text_size(px(if horizontal { 11. } else { 12. }))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|style| style.bg(p.error_container))
            .tooltip(|window, cx| {
                gpui_component::tooltip::Tooltip::new(t("transcript.endForAllHint")).build(window, cx)
            })
            .child(t("gpui.transcript.end"))
            .child(self.record_bounds("transcript-end"))
    }

    /// Confirmation en place de « Terminer » : la fin touche tous les
    /// participants, l'action est donc explicite et annulable.
    fn transcript_end_confirmation(&self, horizontal: bool, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let buttons = div()
            .flex()
            .gap(px(6.))
            .child(
                self.transcript_small(
                    "transcript-end-cancel",
                    t("transcript.cancel"),
                    UiAction::TranscriptEndCancel,
                    false,
                    horizontal,
                    cx,
                )
                .when(horizontal, |d| d.py(px(1.)))
                .flex_1(),
            )
            .child(
                self.transcript_small(
                    "transcript-end-confirm",
                    t("transcript.endForAll"),
                    UiAction::TranscriptEndForAll,
                    true,
                    horizontal,
                    cx,
                )
                .when(horizontal, |d| d.py(px(1.)))
                .flex_1(),
            );
        // Bande : la question occupe déjà la ligne d'état.
        if horizontal {
            return buttons;
        }
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(8.))
            .rounded(px(10.))
            .border_1()
            .border_color(p.error)
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(relative(1.35))
                    .text_color(p.text)
                    .child(t("gpui.transcript.endConfirm")),
            )
            .child(buttons)
    }

    fn transcript_small(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        action: UiAction,
        danger: bool,
        horizontal: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let background = if danger { p.error_container } else { p.high };
        let hover = if danger {
            self.hover_fill(p.error_container)
        } else {
            p.highest
        };
        self.bare_control(id, action, cx)
            .relative()
            // Pas de `w_full()` : `transcript-content` est un flex_col dont
            // l'étirement par défaut remplit déjà la colonne. En GPUI 0.2.2,
            // une largeur relative (100%) se résout ici contre une taille
            // croisée indéfinie et retombe sur le max-content : le bouton
            // faisait 162 px au lieu des 274 px de la colonne.
            .justify_center()
            .px(px(if horizontal { 6. } else { 10. }))
            .py(px(if horizontal { 4. } else { 7. }))
            .rounded(px(8.))
            .bg(background)
            .text_color(if danger { p.error } else { p.text })
            .text_size(px(if horizontal { 11. } else { 12. }))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(move |style| style.bg(hover))
            .child(label.into())
            .child(self.record_bounds(id))
    }

    /// Bouton d'export Markdown de la session affichée. Désactivé (corpus
    /// vide), il n'est plus un contrôle : ni clic, ni survol — même opacité,
    /// comme `transcript_primary(None)`.
    fn transcript_export_control(
        &self,
        label: String,
        enabled: bool,
        horizontal: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if enabled {
            return self.transcript_small(
                "transcript-export",
                label,
                UiAction::TranscriptExport,
                false,
                horizontal,
                cx,
            );
        }
        let p = self.palette;
        self.bare_control("transcript-export", UiAction::Noop, cx)
            .relative()
            .justify_center()
            .px(px(if horizontal { 6. } else { 10. }))
            .py(px(if horizontal { 4. } else { 7. }))
            .rounded(px(8.))
            .bg(p.high)
            .text_color(p.text)
            .text_size(px(if horizontal { 11. } else { 12. }))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_default()
            .opacity(0.55)
            .child(label)
            .child(self.record_bounds("transcript-export"))
    }

    /// Erreur d'écriture de l'export, sous la rangée d'actions.
    fn transcript_export_error(&self) -> Option<Div> {
        let p = self.palette;
        self.transcript_export.error.as_ref().map(|error| {
            div()
                .w_full()
                .min_w_0()
                .text_size(px(11.))
                .text_color(p.error)
                .line_clamp(2)
                .child(error.clone())
                .child(self.record_bounds("transcript-export-error"))
        })
    }

    fn transcript_primary(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        action: Option<UiAction>,
        horizontal: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let (element, enabled) = match action {
            Some(action) => (self.filled_control(id, action, cx), true),
            None => (
                self.bare_control(id, UiAction::Noop, cx),
                false,
            ),
        };
        element
            .relative()
            // Même règle que `transcript_small` : l'étirement de la colonne
            // flex suffit. Ne pas remettre `w_full()`, qui rendait le bouton
            // principal étroit comme son libellé.
            .justify_center()
            .px(px(12.))
            .py(px(if horizontal { 7. } else { 9. }))
            .min_h(px(if horizontal { 30. } else { 36. }))
            .rounded(px(10.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .when(!enabled, |d| {
                d.bg(p.accent)
                    .text_color(p.on_accent)
                    .opacity(0.55)
                    .cursor_default()
            })
            .child(label.into())
            .child(self.record_bounds(id))
            .into_any_element()
    }

    fn transcript_segment(
        &self,
        segment: &TranscriptSegment,
        users: &[sion_matrix::UtilisateurVocal],
        horizontal: bool,
    ) -> AnyElement {
        let p = self.palette;
        let name = speaker_name(&segment.sender, users);
        div()
            .id(SharedString::from(format!(
                "transcript-segment-{}",
                segment.event_id
            )))
            .relative()
            .pb(px(if horizontal { 4. } else { 8. }))
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(6.))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(if horizontal { 11. } else { 12. }))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(identity_color(&segment.sender))
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.))
                            .text_color(p.outline)
                            .child(transcript_clock(segment.t0)),
                    ),
            )
            .child(
                div()
                    .text_size(px(if horizontal { 11. } else { 13. }))
                    .line_height(relative(if horizontal { 1.3 } else { 1.4 }))
                    .child(segment.text.clone()),
            )
            .child(self.record_bounds(&format!(
                "transcript-segment-{}",
                segment.event_id
            )))
            .into_any_element()
    }

    fn transcript_body(
        &mut self,
        model: &RoomTranscript,
        horizontal: bool,
        users: &[sion_matrix::UtilisateurVocal],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.transcript_tab_history && self.transcript_viewed.is_none() {
            return self.transcript_history_list(model, horizontal, cx);
        }
        let viewed = if self.transcript_tab_history {
            self.transcript_viewed.as_deref()
        } else {
            None
        };
        let scope = self.transcript_scope(viewed);
        let p = self.palette;
        let mut list = div()
            .id("transcript-list")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .px(px(if horizontal { 4. } else { 12. }))
            .py(px(if horizontal { 4. } else { 8. }))
            .overflow_y_scroll();
        if horizontal {
            if let Some(viewed) = viewed {
                let (title, subtitle) = self.transcript_detail_title(model, viewed);
                list = list.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .pb(px(4.))
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .when(!subtitle.is_empty(), |d| {
                            d.child(div().text_size(px(10.)).text_color(p.muted).child(subtitle))
                        }),
                );
            }
        }
        if scope.segments.is_empty()
            && (viewed.is_some() || !self.transcript_pending_invite(model))
        {
            let empty = if viewed.is_some() {
                t("transcript.sessionNoSegments")
            } else {
                t("transcript.empty")
            };
            list = list.child(
                div()
                    .pt(px(8.))
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .line_height(relative(1.5))
                    .child(empty),
            );
        } else {
            for segment in &scope.segments {
                list = list.child(self.transcript_segment(segment, users, horizontal));
            }
        }
        self.with_scrollbar("transcript-list", ScrollbarAxis::Vertical, list)
            .into_any_element()
    }

    fn transcript_history_list(
        &mut self,
        model: &RoomTranscript,
        horizontal: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let mut list = div().id("transcript-history").flex_1().min_h_0();
        if horizontal {
            list = list
                .flex()
                .flex_row()
                .gap(px(6.))
                .px(px(4.))
                .pb(px(4.))
                .overflow_x_scroll();
        } else {
            list = list
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(12.))
                .py(px(8.))
                .overflow_y_scroll();
        }
        list = list.child(self.record_bounds("transcript-history"));
        let Some(voice_room) = self.transcript_voice_room() else {
            return div().into_any_element();
        };
        let entries = self.transcript_entries(&voice_room);
        if entries.is_empty() && model.legacy_count() == 0 {
            list = list.child(
                div()
                    .pt(px(8.))
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .line_height(relative(1.5))
                    .child(t(
                        "gpui.ui.no_transcripts_published_in_this_channel",
                    )),
            );
            return if horizontal {
                self.with_scrollbar("transcript-history", ScrollbarAxis::Horizontal, list)
                    .into_any_element()
            } else {
                self.with_scrollbar("transcript-history", ScrollbarAxis::Vertical, list)
                    .into_any_element()
            };
        }
        for entry in &entries {
            if entry.key.is_empty() {
                let count = t_args(
                    "transcript.segmentCount",
                    &[("count", model.legacy_count().to_string())],
                );
                list = list.child(self.transcript_session_row(
                    LEGACY_SESSION,
                    LEGACY_SESSION,
                    t("gpui.ui.previous_transcripts").to_owned(),
                    count,
                    horizontal,
                    cx,
                ));
                continue;
            }
            let clock = transcript_clock(entry.started_at);
            let range = match entry.ended_at {
                Some(end) => format!("–{}", transcript_clock(end)),
                None if entry.active => format!(" · {}", t("transcript.sessionOngoing")),
                None => String::new(),
            };
            let title = format!("{} · {}{}", transcript_date(entry.started_at), clock, range);
            let count = if entry.legacy || entry.session.is_empty() {
                model.count_for(&entry.session)
            } else {
                self.transcript_model(&entry.room).count_for(&entry.session)
            };
            let mut subtitle = t_args(
                "transcript.segmentCount",
                &[("count", count.to_string())],
            );
            if entry.legacy {
                subtitle = format!("{} · {}", t("transcript.legacySession"), subtitle);
            } else if let Some(session) = model
                .sessions
                .iter()
                .find(|session| session.id == entry.session)
            {
                if !session.started_by.is_empty() {
                    subtitle = format!("{} · {}", subtitle, localpart(&session.started_by));
                }
            }
            let control = if entry.session.is_empty() {
                entry.key.clone()
            } else {
                entry.session.clone()
            };
            list = list.child(self.transcript_session_row(
                &entry.key,
                &control,
                title,
                subtitle,
                horizontal,
                cx,
            ));
        }
        if horizontal {
            self.with_scrollbar("transcript-history", ScrollbarAxis::Horizontal, list)
                .into_any_element()
        } else {
            self.with_scrollbar("transcript-history", ScrollbarAxis::Vertical, list)
                .into_any_element()
        }
    }

    fn transcript_session_row(
        &self,
        view_key: &str,
        control_id: &str,
        title: String,
        subtitle: String,
        horizontal: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let key = if control_id.is_empty() {
            "transcript-session-legacy".to_owned()
        } else {
            format!("transcript-session-{control_id}")
        };
        let mut row = self
            .control(
                SharedString::from(key.clone()),
                UiAction::TranscriptView(Some(view_key.to_owned())),
                cx,
            )
            .relative()
            .items_center()
            .justify_start()
            .gap(px(8.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(10.))
            .bg(p.card)
            .text_color(p.text);
        if horizontal {
            row = row.w(px(230.)).flex_shrink_0();
        } else {
            row = row.w_full();
        }
        row.child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(div().text_size(px(10.)).text_color(p.muted).child(subtitle)),
        )
        .child(self.record_bounds(&key))
        .into_any_element()
    }

    /// Bande d'outils de la transcription : résumé local et copie du corpus.
    /// Les deux actions portent sur la liste affichée ; le résumé garde sa
    /// cible au clic et n'est jamais lancé au rendu.
    fn transcript_artifacts(
        &mut self,
        model: &RoomTranscript,
        horizontal: bool,
        users: &[sion_matrix::UtilisateurVocal],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let viewed = if self.transcript_tab_history {
            self.transcript_viewed.as_deref()
        } else {
            None
        };
        // Le corpus suit exactement la liste affichée : détail historique
        // isolé, ou Direct de la session courante.
        let scope = self.transcript_scope(viewed);
        let text = scope
            .segments
            .iter()
            .map(|segment| {
                format!(
                    "{} : {}",
                    speaker_name(&segment.sender, users),
                    segment.text
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        // Export Markdown : même corpus que Copier, et activation identique
        // (aucun fichier vide). Le succès s'affiche brièvement sur le bouton.
        let export_enabled = !text.is_empty();
        let export_label = if self.transcript_export.done {
            format!("✓ {}", t("gpui.ui.transcript_exported"))
        } else {
            t("transcript.export").to_owned()
        };
        // Cible du compte-rendu : salon de session + id de session pour une
        // réunion v2 ; salon vocal pour le legacy (cache local seulement).
        let summary_account = self.user_id().to_owned();
        let summary_room = if scope.room.is_empty() {
            self.transcript_voice_room().unwrap_or_default()
        } else {
            scope.room.clone()
        };
        let summary_session = if viewed == Some("") {
            Some(String::new())
        } else if scope.session.is_empty() {
            None
        } else {
            Some(scope.session.clone())
        };
        let published = self
            .transcript_published_summary(&summary_room, scope.session.as_str())
            .is_some();
        let summary_busy = self.transcript_summary.busy_for(
            &summary_account,
            &summary_room,
            summary_session.as_deref(),
        );
        let summary_error = self
            .transcript_summary
            .linked_error(
                &summary_account,
                &summary_room,
                summary_session.as_deref(),
            )
            .map(str::to_owned);
        let summary_linked = self
            .transcript_summary
            .linked_result(
                &summary_account,
                &summary_room,
                summary_session.as_deref(),
            )
            .is_some()
            || published;
        let publish_error = self
            .transcript_summary
            .publish_error_for(&summary_account, &summary_room, summary_session.as_deref())
            .map(str::to_owned);
        let summary_open = self.transcript_summary.is_open_for(
            &summary_account,
            &summary_room,
            summary_session.as_deref(),
        );
        let summary_label = if summary_busy {
            self.transcript_summary
                .progress_text()
                .unwrap_or_else(|| t("transcript.summarizing").to_owned())
        } else if summary_error.is_some() {
            // « Réessayer » n'existe que sur un échec : aucun recalcul
            // implicite après un succès.
            t("gpui.ui.voice_reference_retry").to_owned()
        } else if summary_linked {
            // Après succès, l'action principale est la lecture du résultat
            // déjà obtenu (lien « Voir le résumé » de Tauri), des deux
            // layouts. Elle ne relance jamais le modèle.
            if summary_open {
                t("transcript.hideSummary").to_owned()
            } else {
                t("transcript.viewSummary").to_owned()
            }
        } else {
            t("transcript.summarize").to_owned()
        };
        let summary_disabled =
            !summary_busy && summary_error.is_none() && !summary_linked && text.is_empty();
        let summary_action = if summary_busy {
            UiAction::TranscriptSummaryClose
        } else if summary_error.is_some() {
            UiAction::TranscriptSummaryRetry
        } else if summary_linked {
            UiAction::TranscriptSummaryView(!summary_open)
        } else {
            UiAction::Summarize
        };
        let summary_tip = if summary_busy {
            t("transcript.cancel")
        } else if summary_linked {
            if summary_open {
                t("transcript.hideSummary")
            } else {
                t("transcript.viewSummary")
            }
        } else {
            t("gpui.ui.local_summary")
        };
        let mut footer = div()
            .id("transcript-artifacts")
            .relative()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .px(px(if horizontal { 0. } else { 12. }))
            .py(px(if horizontal { 6. } else { 10. }))
            .border_t_1()
            .border_color(p.outline_variant)
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(self.record_bounds("transcript-artifacts"));

        let ended = if !self.transcript_tab_history && !model.session_active() {
            model
                .current
                .as_ref()
                .and_then(|current| current.ended_at)
                .map(|end| {
                    format!(
                        "✓ {}",
                        t_args(
                            "transcript.sessionEnded",
                            &[("time", transcript_clock(end))]
                        )
                    )
                })
        } else {
            None
        };
        // Le lien secondaire « Voir le résumé » est remplacé par l'action
        // principale : sa sonde ne doit pas survivre.
        self.forget_preview_bounds("transcript-summary-view");
        if summary_error.is_none() {
            self.forget_preview_bounds("transcript-summary-error");
        }

        if horizontal {
            // Bande de 100 px : une ligne d'état, puis une seule rangée
            // d'actions. L'erreur remplace la ligne de fin de session.
            if let Some(error) = &summary_error {
                footer = footer.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_size(px(11.))
                        .text_color(p.error)
                        .line_clamp(1)
                        .child(error.clone())
                        .child(self.record_bounds("transcript-summary-error")),
                );
            } else if let Some(ended) = ended {
                footer = footer.child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(ended),
                );
            }
            let summarize = self
                .transcript_small(
                    "summarize-transcript",
                    summary_label,
                    summary_action,
                    false,
                    horizontal,
                    cx,
                )
                .when(summary_disabled, |this| this.opacity(0.55))
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(summary_tip).build(window, cx)
                });
            let copy = self
                .transcript_small(
                    "copy-transcription",
                    t("gpui.ui.copy_transcript"),
                    UiAction::Copy(text),
                    false,
                    horizontal,
                    cx,
                )
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new(t("gpui.ui.copy_transcript"))
                        .build(window, cx)
                });
            footer = footer.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .gap(px(6.))
                    .child(div().flex_1().min_w_0().child(summarize))
                    .child(div().flex_1().min_w_0().child(copy))
                    .child(div().flex_1().min_w_0().child(self.transcript_export_control(
                        export_label.clone(),
                        export_enabled,
                        horizontal,
                        cx,
                    ))),
            );
            if let Some(error) = self.transcript_export_error() {
                footer = footer.child(error);
            }
        } else {
            if let Some(ended) = ended {
                footer = footer.child(
                    div()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(ended),
                );
            }
            footer = footer
                .child(
                    self.transcript_small(
                        "summarize-transcript",
                        summary_label,
                        summary_action,
                        false,
                        horizontal,
                        cx,
                    )
                    .when(summary_disabled, |this| this.opacity(0.55))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(summary_tip).build(window, cx)
                    }),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .gap(px(6.))
                        .child(div().flex_1().min_w_0().child(
                            self.transcript_small(
                                "copy-transcription",
                                t("gpui.ui.copy_transcript"),
                                UiAction::Copy(text),
                                false,
                                horizontal,
                                cx,
                            )
                            .tooltip(|window, cx| {
                                gpui_component::tooltip::Tooltip::new(
                                    t("gpui.ui.copy_transcript"),
                                )
                                .build(window, cx)
                            }),
                        ))
                        .child(div().flex_1().min_w_0().child(
                            self.transcript_export_control(
                                export_label.clone(),
                                export_enabled,
                                horizontal,
                                cx,
                            ),
                        )),
                );
            if let Some(error) = self.transcript_export_error() {
                footer = footer.child(error);
            }
            if let Some(error) = summary_error {
                footer = footer.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_size(px(11.))
                        .text_color(p.error)
                        .child(error)
                        .child(self.record_bounds("transcript-summary-error")),
                );
            }
        }
        if let Some(error) = publish_error {
            footer = footer
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_size(px(11.))
                        .text_color(p.error)
                        .line_clamp(2)
                        .child(error)
                        .child(self.record_bounds("transcript-summary-publish-error")),
                )
                .child(self.transcript_small(
                    "transcript-summary-publish-retry",
                    t("gpui.ui.voice_reference_retry"),
                    UiAction::TranscriptSummaryRepublish,
                    false,
                    horizontal,
                    cx,
                ));
        }
        footer.into_any_element()
    }

    /// Menu ⋯ de la session active, peint à la racine : la bande de 100 px et
    /// le scroller de la colonne d'outils le rogneraient sinon.
    /// Ruban de transcription dans le chat du vocal connecté, sous l'en-tête
    /// comme `TranscriptInviteBanner.tsx`. Il ne peint rien dans un autre
    /// salon, ne s'ouvre ni n'arme le micro sans clic, et reste fermé
    /// localement jusqu'à la prochaine invitation ou session.
    pub(super) fn render_transcript_invite(
        &mut self,
        room: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        if !self.voice.connected
            || self.transcript_voice_room().as_deref() != Some(room)
            || self.preferences.active_room.as_deref() != Some(room)
            || self.voice.transcription_armed
            || self.voice.transcribing
        {
            // Le ruban n'est plus peint : ses rectangles ne doivent pas
            // survivre dans la disposition d'aperçu (autre chat, session
            // active ou micro engagé).
            self.forget_preview_bounds("transcript-invite-");
            return div().into_any_element();
        }
        let model = self.transcript_model(room);
        let Some(invitation) = transcript_invite(
            &model,
            &self.voice.armed_peers,
            self.voice.transcription_armed,
            self.voice.transcribing,
        ) else {
            self.forget_preview_bounds("transcript-invite-");
            return div().into_any_element();
        };
        let key = invite_key(room, &self.voice.armed_peers, &invitation);
        if self.transcript_banner_dismissed.as_deref() == Some(key.as_str()) {
            self.forget_preview_bounds("transcript-invite-");
            return div().into_any_element();
        }
        let users = self.transcript_room_users(room);
        let (text, session) = match &invitation {
            TranscriptInvite::Pending => {
                let names = self
                    .voice
                    .armed_peers
                    .iter()
                    .map(|identity| speaker_name(identity, &users))
                    .collect::<Vec<_>>()
                    .join(", ");
                (
                    t_args("transcript.invitation", &[("name", names)]),
                    None,
                )
            }
            TranscriptInvite::Active(session) => (
                t("gpui.ui.transcript_session_in_progress").to_owned(),
                Some(session.clone()),
            ),
        };
        let can_join = cfg!(feature = "native-voice");
        let mut banner = div()
            .id("transcript-invite-banner")
            .relative()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .py(px(6.))
            .min_h(px(40.))
            .bg(p.secondary_container)
            .border_b_1()
            .border_color(p.outline_variant)
            .child(self.record_bounds("transcript-invite-banner"))
            .child(Icon::new(IconName::Mic).size(px(16.)).text_color(p.text))
            .child(
                div()
                    .id("transcript-invite-text")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(13.))
                    .text_color(p.text)
                    .child(text)
                    .child(self.record_bounds("transcript-invite-text")),
            );
        if can_join {
            banner = banner.child(
                self.filled_control(
                    "transcript-invite-join",
                    UiAction::TranscriptBannerJoin {
                        room: room.to_owned(),
                        session,
                    },
                    cx,
                )
                .flex_shrink_0()
                .px(px(14.))
                .py(px(5.))
                .rounded(px(14.))
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t("transcript.joinShort"))
                .child(self.record_bounds("transcript-invite-join")),
            );
        }
        banner
            .child(
                self.bare_control(
                    "transcript-invite-dismiss",
                    UiAction::TranscriptBannerDismiss(key),
                    cx,
                )
                .flex_shrink_0()
                .w(px(22.))
                .h(px(22.))
                .rounded(px(6.))
                .justify_center()
                .text_size(px(16.))
                .line_height(relative(1.))
                .text_color(p.muted)
                .hover(|style| style.bg(p.high))
                .tooltip(|window, cx| {
                    gpui_component::tooltip::Tooltip::new(t("members.close")).build(window, cx)
                })
                .child("×")
                .child(self.record_bounds("transcript-invite-dismiss")),
            )
            .into_any_element()
    }

    #[cfg(debug_assertions)]
    pub(super) fn preview_transcript_write(&self) {
        let room = self.transcript_voice_room();
        let value = if let Some(room) = room {
            let model = self.transcript_model(&room);
            let viewed = if self.transcript_tab_history {
                self.transcript_viewed.clone()
            } else {
                None
            };
            let corpus = if self.transcript_tab_history && viewed.is_none() {
                Vec::new()
            } else {
                self.transcript_scope(viewed.as_deref())
                    .segments
                    .into_iter()
                    .map(|segment| segment.event_id)
                    .collect::<Vec<_>>()
            };
            let entries = self.transcript_entries(&room);
            let history = entries
                .iter()
                .map(|entry| {
                    let count = if entry.legacy || entry.session.is_empty() {
                        model.count_for(&entry.session)
                    } else {
                        self.transcript_model(&entry.room).count_for(&entry.session)
                    };
                    json!({
                        "id": entry.session,
                        "key": entry.key,
                        "room": entry.room,
                        "ts": entry.started_at,
                        "ended": entry.ended_at,
                        "count": count,
                        "ongoing": entry.active,
                        "legacy": entry.legacy,
                    })
                })
                .collect::<Vec<_>>();
            let invitation = if self.voice.connected
                && self.transcript_voice_room().as_deref() == Some(room.as_str())
                && self.preferences.active_room.as_deref() == Some(room.as_str())
            {
                transcript_invite(
                    &model,
                    &self.voice.armed_peers,
                    self.voice.transcription_armed,
                    self.voice.transcribing,
                )
            } else {
                None
            };
            let users = self.transcript_room_users(&room);
            let (_, summary_room, summary_session) = self.transcript_summary_parts();
            let published = self.transcript_published_summary(
                &summary_room,
                summary_session.as_deref().unwrap_or_default(),
            );
            let banner = invitation.as_ref().map(|invitation| {
                let key = invite_key(&room, &self.voice.armed_peers, invitation);
                json!({
                    "kind": match invitation {
                        TranscriptInvite::Pending => "pending",
                        TranscriptInvite::Active(_) => "active",
                    },
                    "session": match invitation {
                        TranscriptInvite::Pending => Value::Null,
                        TranscriptInvite::Active(session) => json!(session),
                    },
                    "names": match invitation {
                        TranscriptInvite::Pending => self
                            .voice
                            .armed_peers
                            .iter()
                            .map(|identity| speaker_name(identity, &users))
                            .collect::<Vec<_>>(),
                        TranscriptInvite::Active(_) => Vec::new(),
                    },
                    "key": key,
                    "dismissed": self.transcript_banner_dismissed.as_deref() == Some(key.as_str()),
                })
            });
            let direct = self.transcript_scope(None).room;
            let segment_count = if direct.is_empty() {
                model.segments.len()
            } else {
                self.transcript_model(&direct).segments.len()
            };
            json!({
                "room": room,
                "connected": self.voice.connected,
                "tab": if self.transcript_tab_history { "history" } else { "live" },
                "viewed": viewed,
                "end_confirm": self.transcript_end_confirm,
                "end_session": self.transcript_end_session,
                "armed": self.voice.transcription_armed,
                "transcribing": self.voice.transcribing,
                "mic_action": if self.voice.transcription_armed || self.voice.transcribing { "stop" } else { "start" },
                "session": model.current.as_ref().map(|session| json!({
                    "id": session.id,
                    "ts": session.ts,
                    "ended": session.ended_at,
                })),
                "corpus": corpus,
                "history": history,
                "legacy_count": model.legacy_count(),
                "segment_count": segment_count,
                "loading": self.transcript_history.is_loading(&room),
                "history_request": self.transcript_history.pending_request(),
                "history_error": self.transcript_history.error_for(&room).map(str::to_owned),
                "model_ready": self.transcription_model_ready(),
                "banner": banner,
                "link_session": self.voice.transcript_link.as_ref().map(|link| link.id.clone()),
                "link_room": self.voice.transcript_link.as_ref().map(|link| link.room.clone()),
                "delete": self.preview_delete_state(),
                "member": self.voice.transcript_member,
                "waiting": self.voice.transcript_waiting,
                "wait_retry": self.voice.transcript_wait_retry,
                "joined_at": self.voice.transcript_joined_at,
                "published_summary": published.as_ref().map(|summary| json!({
                    "session": summary.session,
                    "sender": summary.sender,
                    "complete": summary.complete,
                    "generated_at": summary.generated_at,
                    "chars": summary.text.chars().count(),
                })),
                "panel_visible": self.transcript_voice_room().is_some()
                    && self
                        .preferences
                        .panels
                        .iter()
                        .any(|panel| panel == "transcription"),
            })
        } else {
            json!({
                "room": Value::Null,
                "tab": if self.transcript_tab_history { "history" } else { "live" },
                "end_confirm": self.transcript_end_confirm,
                "armed": self.voice.transcription_armed,
                "model_ready": self.transcription_model_ready(),
                "banner": Value::Null,
                "panel_visible": false,
            })
        };
        let _ = std::fs::write(
            self.backend.directory.join("preview-transcript.json"),
            value.to_string(),
        );
    }

    #[cfg(debug_assertions)]
    fn preview_transcript_mic_trace(
        &self,
        opened_room: &str,
        outcome: MicOutcome,
        want_armed: bool,
    ) {
        use std::io::Write;
        let line = json!({
            "action": "mic",
            "opened_room": opened_room,
            "room": self.transcript_voice_room(),
            "want": want_armed,
            "armed": self.voice.transcription_armed,
            "transcribing": self.voice.transcribing,
            "outcome": match outcome {
                MicOutcome::Dispatch => "dispatch",
                MicOutcome::Refused => "refused",
                MicOutcome::Noop => "noop",
            },
        })
        .to_string();
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.backend.directory.join("preview-transcript-action.jsonl"))
        {
            let _ = writeln!(file, "{line}");
        }
    }

    /// Trace de la demande de join : le couple `(id, room)` tracé est
    /// exactement celui du payload `com.sion.transcript.request`.
    #[cfg(debug_assertions)]
    fn preview_transcript_request_trace(&self, voice_room: &str, session: &str) {
        use std::io::Write;
        let session_room = self
            .voice
            .transcript_link
            .as_ref()
            .map(|link| link.room.clone())
            .unwrap_or_default();
        let line = json!({
            "action": "request",
            "id": session,
            "room": session_room,
            "voice_room": voice_room,
            "v": 1,
        })
        .to_string();
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.backend.directory.join("preview-transcript-action.jsonl"))
        {
            let _ = writeln!(file, "{line}");
        }
    }


    /// Trace du geste « Terminer pour tous » : salon et id visés, décision
    /// réelle. Un refus n'écrit pas la même ligne qu'un envoi, ce qui permet
    /// au harnais de prouver qu'un id périmé n'a rien dispatché.
    #[cfg(debug_assertions)]
    fn preview_transcript_end_trace(
        &self,
        room: &str,
        session: Option<&str>,
        outcome: EndOutcome,
    ) {
        use std::io::Write;
        let line = json!({
            "action": "end",
            "room": room,
            "session": session,
            "room_now": self.transcript_voice_room(),
            "session_now": self
                .transcript_voice_room()
                .as_deref()
                .and_then(|room| self.transcript_model(room).active_id().map(str::to_owned)),
            "want": matches!(outcome, EndOutcome::Dispatch),
            "outcome": match outcome {
                EndOutcome::Dispatch => "dispatch",
                EndOutcome::Refused => "refused",
            },
        })
        .to_string();
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.backend.directory.join("preview-transcript-end.jsonl"))
        {
            let _ = writeln!(file, "{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        identity_color, invite_key, merge_history, mic_outcome, pending_session_invite, rebuild,
        speaker_name, direct_transcript_session,
        transcript_invite, EndOutcome, MicOutcome, TranscriptHistory, TranscriptInvite,
        TranscriptSession, end_outcome, FRESHNESS_MS, LEGACY_SESSION, SESSION_TYPE,
        TRANSCRIPT_TYPE,
        cap_summary_text, history_entries, legacy_key, published_summaries, select_summary,
        summary_complete, summary_payload, SessionRoomInfo, SUMMARY_TEXT_LIMIT,
        session_room_visible,
    };
    use serde_json::{json, Value};
    use sion_matrix::EvenementSion;

    fn event(
        id: &str,
        type_: &str,
        sender: &str,
        ts: i64,
        content: Value,
    ) -> EvenementSion {
        EvenementSion {
            salon: "!voix:sion.test".into(),
            event_id: id.into(),
            type_: type_.into(),
            sender: sender.into(),
            ts,
            content,
        }
    }

    fn start(id: &str, session: &str, ts: i64, sender: &str) -> EvenementSion {
        event(
            id,
            SESSION_TYPE,
            sender,
            ts,
            json!({"action": "start", "id": session, "ts": ts, "v": 1}),
        )
    }

    fn end(id: &str, session: &str, ts: i64) -> EvenementSion {
        event(
            id,
            SESSION_TYPE,
            "@camille:sion.test",
            ts,
            json!({"action": "end", "id": session, "ts": ts, "v": 1}),
        )
    }

    fn segment(
        id: &str,
        session: Option<&str>,
        sender: &str,
        t0: i64,
        text: &str,
    ) -> EvenementSion {
        let mut content = json!({"text": text, "t0": t0, "t1": t0 + 1000, "v": 1});
        if let Some(session) = session {
            content["session"] = json!(session);
        }
        event(id, TRANSCRIPT_TYPE, sender, t0, content)
    }

    const NOW: i64 = 1_800_000_000_000;

    #[test]
    fn direct_scope_is_exactly_the_current_session_and_legacy_stays_in_history() {
        // Deux sessions et trois vieilles lignes sans session juste avant la
        // réunion : le Direct ne doit contenir que la session courante, et le
        // groupe « Anciennes transcriptions » doit se rouvrir avec les trois
        // lignes, jamais un segment d'une session.
        let events = vec![
            start(
                "$old-start",
                "session-old",
                NOW - 2 * 86_400_000,
                "@alex:sion.test",
            ),
            segment(
                "$old-1",
                Some("session-old"),
                "@alex:sion.test",
                NOW - 2 * 86_400_000 + 1_000,
                "Ancienne réunion, premier point.",
            ),
            segment(
                "$old-2",
                Some("session-old"),
                "@lou:sion.test",
                NOW - 2 * 86_400_000 + 2_000,
                "Ancienne réunion, second point.",
            ),
            end("$old-end", "session-old", NOW - 2 * 86_400_000 + 60_000),
            segment(
                "$legacy-1",
                None,
                "@lou:sion.test",
                NOW - 3 * 3_600_000,
                "Ligne sans session 1.",
            ),
            segment(
                "$legacy-2",
                None,
                "@camille:sion.test",
                NOW - 2 * 3_600_000,
                "Ligne sans session 2.",
            ),
            segment(
                "$legacy-3",
                None,
                "@alex:sion.test",
                NOW - 3_600_000,
                "Ligne sans session 3.",
            ),
            start("$live-start", "session-live", NOW - 60_000, "@camille:sion.test"),
            segment(
                "$live-1",
                Some("session-live"),
                "@camille:sion.test",
                NOW - 50_000,
                "Ouverture de la réunion.",
            ),
            segment(
                "$live-2",
                Some("session-live"),
                "@alex:sion.test",
                NOW - 40_000,
                "Point sur les invitations.",
            ),
            segment(
                "$live-3",
                Some("session-live"),
                "@camille:sion.test",
                NOW - 30_000,
                "Prochaine étape.",
            ),
        ];
        let model = rebuild(&events, NOW);
        assert!(model.session_active());
        assert_eq!(model.current.as_ref().unwrap().id, "session-live");
        assert_eq!(model.active_id(), Some("session-live"));
        assert_eq!(
            model.sessions.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            vec!["session-live", "session-old"]
        );
        let corpus: Vec<_> = model
            .scope(None)
            .iter()
            .map(|s| s.event_id.as_str())
            .collect();
        assert_eq!(corpus, vec!["$live-1", "$live-2", "$live-3"]);
        assert!(
            corpus.iter().all(|id| !id.starts_with("$legacy")),
            "aucune ligne sans session dans le Direct : {corpus:?}"
        );
        // Réouverture du groupe legacy : exactement les trois anciennes
        // lignes, dans l'ordre du fil, sans segment de session.
        let legacy: Vec<_> = model
            .scope(Some(LEGACY_SESSION))
            .iter()
            .map(|s| s.event_id.as_str())
            .collect();
        assert_eq!(legacy, vec!["$legacy-1", "$legacy-2", "$legacy-3"]);
        assert_eq!(model.legacy_count(), 3);
        // Une session passée reste isolée elle aussi.
        let old: Vec<_> = model
            .scope(Some("session-old"))
            .iter()
            .map(|s| s.event_id.as_str())
            .collect();
        assert_eq!(old, vec!["$old-1", "$old-2"]);
    }

    #[test]
    fn ended_session_stays_visible_but_is_not_active() {
        let events = vec![
            segment(
                "$legacy",
                None,
                "@lou:sion.test",
                NOW - 4_000_000,
                "Avant les sessions",
            ),
            start("$s1", "live", NOW - 60_000, "@camille:sion.test"),
            segment("$a", Some("live"), "@camille:sion.test", NOW - 50_000, "Bonjour"),
            end("$e1", "live", NOW - 10_000),
        ];
        let model = rebuild(&events, NOW);
        assert!(!model.session_active());
        let current = model.current.as_ref().unwrap();
        assert_eq!(current.id, "live");
        assert_eq!(current.ended_at, Some(NOW - 10_000));
        assert_eq!(model.active_id(), None);
        // Le Direct garde le corpus de la session fraîchement terminée, sans
        // réintroduire les vieilles lignes sans session.
        let corpus: Vec<_> = model
            .scope(None)
            .iter()
            .map(|s| s.event_id.as_str())
            .collect();
        assert_eq!(corpus, vec!["$a"]);
        assert_eq!(model.sessions[0].ended_at, Some(NOW - 10_000));
        assert_eq!(model.legacy_count(), 1);
    }

    #[test]
    fn invite_is_pending_or_active_but_never_while_our_mic_is_engaged() {
        let old = rebuild(
            &[segment("$legacy", None, "@lou:sion.test", NOW, "Avant")],
            NOW,
        );
        assert_eq!(
            transcript_invite(&old, &["@alex:sion.test".into()], false, false),
            Some(TranscriptInvite::Pending)
        );
        assert_eq!(
            transcript_invite(&old, &["@alex:sion.test".into()], true, false),
            None,
            "notre propre attente affiche Annuler, pas une invitation"
        );
        let live = rebuild(
            &[
                start("$s", "s1", NOW - 60_000, "@camille:sion.test"),
                segment("$a", Some("s1"), "@camille:sion.test", NOW - 50_000, "Bonjour"),
            ],
            NOW,
        );
        assert_eq!(
            transcript_invite(&live, &[], false, false),
            Some(TranscriptInvite::Active("s1".into()))
        );
        assert_eq!(transcript_invite(&live, &[], false, true), None);

        let pending_key = invite_key("!a", &["@alex:sion.test".into()], &TranscriptInvite::Pending);
        let other_key = invite_key("!a", &["@lou:sion.test".into()], &TranscriptInvite::Pending);
        assert_ne!(pending_key, other_key, "une nouvelle invitation rouvre le ruban");
        let active_key = invite_key("!a", &[], &TranscriptInvite::Active("s1".into()));
        assert_ne!(pending_key, active_key);
        let two = invite_key(
            "!a",
            &["@alex:sion.test".into(), "@lou:sion.test".into()],
            &TranscriptInvite::Pending,
        );
        let two_reversed = invite_key(
            "!a",
            &["@lou:sion.test".into(), "@alex:sion.test".into()],
            &TranscriptInvite::Pending,
        );
        assert_eq!(two, two_reversed, "l'ordre des pairs ne change pas la clé");
        assert_ne!(two, pending_key, "un pair de plus est une nouvelle invitation");
    }

    #[test]
    fn concurrent_starts_converge_on_earliest_then_lowest_id() {
        let events = vec![
            start("$a", "zeta", NOW - 60_000, "@camille:sion.test"),
            start("$b", "alpha", NOW - 60_000, "@alex:sion.test"),
            start("$c", "omega", NOW - 120_000, "@lou:sion.test"),
        ];
        let model = rebuild(&events, NOW);
        // Le plus ancien gagne, même arrivé en dernier dans le fil trié.
        assert_eq!(model.current.as_ref().unwrap().id, "omega");
        assert_eq!(model.sessions.len(), 3);

        let tie = vec![
            start("$b", "zeta", NOW - 60_000, "@camille:sion.test"),
            start("$a", "alpha", NOW - 60_000, "@alex:sion.test"),
        ];
        assert_eq!(
            rebuild(&tie, NOW).current.unwrap().id,
            "alpha",
            "à timestamp égal, le plus petit id gagne"
        );
    }

    #[test]
    fn end_before_start_never_resurrects_the_session() {
        // Réponses désordonnées : le `start` a un contenu plus ancien mais
        // arrive après le `end` (ts d'événement plus tardif).
        let events = vec![
            event(
                "$e1",
                SESSION_TYPE,
                "@camille:sion.test",
                NOW - 30_000,
                json!({"action": "end", "id": "finished", "ts": NOW - 20_000, "v": 1}),
            ),
            event(
                "$s1",
                SESSION_TYPE,
                "@camille:sion.test",
                NOW - 10_000,
                json!({"action": "start", "id": "finished", "ts": NOW - 60_000, "v": 1}),
            ),
        ];
        let model = rebuild(&events, NOW);
        assert!(!model.session_active(), "un id terminé ne redevient pas live");
        assert!(model.current.is_none());
        assert_eq!(model.sessions[0].id, "finished");
        assert_eq!(model.sessions[0].ended_at, Some(NOW - 20_000));
        // À l'inverse, un `end` reçu après son `start` garde la session
        // affichée comme terminée, jamais active.
        let ordered = vec![
            start("$s1", "done", NOW - 60_000, "@camille:sion.test"),
            end("$e1", "done", NOW - 20_000),
        ];
        let model = rebuild(&ordered, NOW);
        assert!(!model.session_active());
        assert_eq!(model.current.unwrap().ended_at, Some(NOW - 20_000));
    }

    #[test]
    fn an_end_for_another_session_does_not_end_the_current_one() {
        let events = vec![
            start("$s1", "live", NOW - 60_000, "@camille:sion.test"),
            start("$s2", "other", NOW - 50_000, "@alex:sion.test"),
            end("$e1", "other", NOW - 20_000),
        ];
        let model = rebuild(&events, NOW);
        assert!(model.session_active());
        assert_eq!(model.current.unwrap().id, "live");
    }

    #[test]
    fn a_start_older_than_twelve_hours_stays_in_history_only() {
        let events = vec![
            start("$s1", "stale", NOW - FRESHNESS_MS - 1, "@camille:sion.test"),
            segment("$a", Some("stale"), "@camille:sion.test", NOW, "Texte"),
        ];
        let model = rebuild(&events, NOW);
        assert!(model.current.is_none());
        assert_eq!(model.sessions.len(), 1);
        assert!(model.scope(None).is_empty());
        // La même session à la borne exacte est encore adoptée.
        let boundary = vec![start("$s1", "edge", NOW - FRESHNESS_MS, "@camille:sion.test")];
        assert_eq!(rebuild(&boundary, NOW).current.unwrap().id, "edge");
    }

    #[test]
    fn history_is_newest_first_and_never_mixes_rooms() {
        let room_a = vec![
            start("$a1", "a-old", NOW - 2 * 86_400_000, "@camille:sion.test"),
            start("$a2", "a-new", NOW - 60_000, "@alex:sion.test"),
        ];
        let room_b = vec![start("$b1", "b-only", NOW - 3_600_000, "@lou:sion.test")];
        let a = rebuild(&room_a, NOW);
        let b = rebuild(&room_b, NOW);
        let ids_a: Vec<_> = a.sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids_a, vec!["a-new", "a-old"]);
        assert!(a.sessions.iter().all(|session| session.id != "b-only"));
        assert!(b.sessions.iter().all(|session| session.id != "a-new"));
    }

    #[test]
    fn duplicate_ids_and_local_echo_are_deduped_once() {
        let events = vec![
            start("$s1", "live", NOW - 60_000, "@camille:sion.test"),
            segment("$a", Some("live"), "@camille:sion.test", NOW - 50_000, "Bonjour"),
            segment("$a", Some("live"), "@camille:sion.test", NOW - 50_000, "Bonjour"),
            // Écho local : même contenu, id différent.
            segment("~a", Some("live"), "@camille:sion.test", NOW - 50_000, "Bonjour"),
        ];
        let model = rebuild(&events, NOW);
        assert_eq!(model.segments.len(), 1);
        assert_eq!(model.count_for("live"), 1);
    }

    #[test]
    fn merging_history_keeps_live_events_and_restores_timeline_order() {
        let existing = vec![
            segment("$a", Some("live"), "@camille:sion.test", NOW - 50_000, "Un"),
            segment("$c", Some("live"), "@camille:sion.test", NOW - 10_000, "Trois"),
        ];
        let incoming = vec![
            segment("$a", Some("live"), "@camille:sion.test", NOW - 50_000, "Un"),
            segment("$b", Some("live"), "@alex:sion.test", NOW - 30_000, "Deux"),
        ];
        let merged = merge_history(existing, incoming);
        let ids: Vec<_> = merged.iter().map(|event| event.event_id.as_str()).collect();
        assert_eq!(ids, vec!["$a", "$b", "$c"]);
    }

    #[test]
    fn mic_action_rechecks_the_room_the_session_and_the_current_state() {
        // Direct, module visible, vocal connecté, aucune session attendue.
        assert_eq!(
            mic_outcome(
                "!a",
                Some("!a"),
                None,
                None,
                true,
                true,
                true,
                false,
                false,
                true
            ),
            MicOutcome::Dispatch
        );
        assert_eq!(
            mic_outcome(
                "!a",
                Some("!b"),
                None,
                None,
                true,
                true,
                true,
                false,
                false,
                true
            ),
            MicOutcome::Refused
        );
        assert_eq!(
            mic_outcome(
                "!a",
                None,
                None,
                None,
                true,
                true,
                true,
                true,
                false,
                false
            ),
            MicOutcome::Refused
        );
        // Menu ouvert sur la session s1 : une fin de session entre le rendu et
        // le clic est refusée, même si le salon n'a pas changé.
        assert_eq!(
            mic_outcome(
                "!a",
                Some("!a"),
                Some("s1"),
                Some("s2"),
                true,
                true,
                true,
                false,
                false,
                true
            ),
            MicOutcome::Refused
        );
        assert_eq!(
            mic_outcome(
                "!a",
                Some("!a"),
                Some("s1"),
                None,
                true,
                true,
                true,
                false,
                false,
                true
            ),
            MicOutcome::Refused
        );
        // Onglet Historique, module replié ou vocal déconnecté : rien.
        assert_eq!(
            mic_outcome(
                "!a",
                Some("!a"),
                None,
                None,
                false,
                true,
                true,
                false,
                false,
                true
            ),
            MicOutcome::Refused
        );
        assert_eq!(
            mic_outcome(
                "!a",
                Some("!a"),
                None,
                None,
                true,
                false,
                true,
                false,
                false,
                true
            ),
            MicOutcome::Refused
        );
        assert_eq!(
            mic_outcome(
                "!a",
                Some("!a"),
                None,
                None,
                true,
                true,
                false,
                false,
                false,
                true
            ),
            MicOutcome::Refused
        );
        // Le second clic sur l'état déjà atteint n'envoie rien.
        assert_eq!(
            mic_outcome(
                "!a",
                Some("!a"),
                None,
                None,
                true,
                true,
                true,
                true,
                false,
                true
            ),
            MicOutcome::Noop
        );
        assert_eq!(
            mic_outcome(
                "!a",
                Some("!a"),
                None,
                None,
                true,
                true,
                true,
                false,
                false,
                false
            ),
            MicOutcome::Noop
        );
        assert_eq!(
            mic_outcome(
                "!a",
                Some("!a"),
                None,
                None,
                true,
                true,
                true,
                true,
                false,
                false
            ),
            MicOutcome::Dispatch
        );
    }

    #[test]
    fn une_session_v2_sans_adhesion_attend_une_invitation() {
        // V2 liée à cette session et pas membre : attente, même micro armé.
        assert!(pending_session_invite("!session", Some("!session"), false));
        // Membre : état actif normal.
        assert!(!pending_session_invite("!session", Some("!session"), true));
        // Session v1 (pas de salon lié) : jamais concernée.
        assert!(!pending_session_invite("", Some("!session"), false));
        assert!(!pending_session_invite("!session", None, false));
        // Lien d'un autre salon de session : ne pilote pas cet affichage.
        assert!(!pending_session_invite("!session", Some("!autre"), false));
    }

    #[test]
    fn legacy_marker_is_not_a_real_session() {
        assert_eq!(LEGACY_SESSION, "");
        let model = rebuild(
            &[segment("$l", None, "@lou:sion.test", NOW, "Sans session")],
            NOW,
        );
        assert!(model.sessions.is_empty());
        assert_eq!(model.segments_for(LEGACY_SESSION).len(), 1);
        assert!(model.scope(None).is_empty());
    }

    #[test]
    fn speaker_names_prefer_the_voice_roster_then_the_localpart() {
        let users = vec![sion_matrix::UtilisateurVocal {
            id: "@camille:sion.test".into(),
            name: "Camille".into(),
            role: "user",
            avatar_url: None,
            speaking: false,
            muted: false,
            deafened: false,
            devices: vec![],
            mobile_only: false,
        }];
        assert_eq!(speaker_name("@camille:sion.test", &users), "Camille");
        assert_eq!(speaker_name("@inconnu:sion.test", &users), "inconnu");
        assert_ne!(
            identity_color("@camille:sion.test"),
            identity_color("@alex:sion.test")
        );
    }

    #[test]
    fn a_history_reply_must_match_the_pending_request_and_room() {
        let mut history = TranscriptHistory::default();
        assert!(history.needs_request("!a"));
        history.begin(7, "!a");
        assert!(!history.needs_request("!a"));
        assert!(history.is_loading("!a"));
        // Autre salon, puis ancien id : la demande courante reste en vol.
        assert_eq!(history.resolve(7, "!b", Ok(Vec::new())), None);
        assert_eq!(history.resolve(6, "!a", Ok(Vec::new())), None);
        assert!(history.is_loading("!a"));
        let events = vec![segment(
            "$a",
            Some("s"),
            "@camille:sion.test",
            NOW,
            "réponse",
        )];
        assert_eq!(history.resolve(7, "!a", Ok(events)), Some(Ok(vec![segment(
            "$a",
            Some("s"),
            "@camille:sion.test",
            NOW,
            "réponse"
        )])));
        assert!(!history.is_loading("!a"));
        assert_eq!(history.pending_request(), None);
    }

    #[test]
    fn opening_transcription_twice_keeps_a_single_pending_request() {
        let mut history = TranscriptHistory::default();
        history.begin(1, "!a");
        assert!(!history.needs_request("!a"), "la même demande ne repart pas");
        assert!(history.needs_request("!b"), "un autre salon reste demandable");
        assert_eq!(
            history.resolve(1, "!a", Err("offline".into())),
            Some(Err("offline".into()))
        );
        assert!(history.needs_request("!a"), "un échec reste retentable");
        assert_eq!(history.error_for("!a"), Some("offline"));
    }

    #[test]
    fn a_stale_reply_after_retry_cannot_touch_the_new_request_or_the_cache() {
        let mut history = TranscriptHistory::default();
        history.begin(1, "!a");
        assert_eq!(
            history.resolve(1, "!a", Err("boom".into())),
            Some(Err("boom".into()))
        );
        history.begin(2, "!a");
        assert_eq!(history.error_for("!a"), None, "le nouvel essai efface l'erreur");
        // Réponse de l'essai précédent, même salon : ignorée, pas de levée du
        // chargement courant.
        let stale = vec![segment(
            "$old",
            Some("s"),
            "@camille:sion.test",
            NOW,
            "ancien",
        )];
        assert_eq!(history.resolve(1, "!a", Ok(stale)), None);
        assert!(history.is_loading("!a"));
        assert_eq!(history.pending_request(), Some(2));
        assert_eq!(history.error_for("!a"), None);
    }

    #[test]
    fn a_same_room_reopen_rejects_the_previous_generation() {
        let mut history = TranscriptHistory::default();
        history.begin(1, "!a");
        history.clear();
        history.begin(2, "!a");
        assert_eq!(history.resolve(1, "!a", Ok(vec![])), None);
        assert_eq!(history.pending_request(), Some(2));
    }

    #[test]
    fn clearing_for_an_account_change_drops_request_and_error() {
        let mut history = TranscriptHistory::default();
        history.begin(3, "!a");
        let _ = history.resolve(3, "!a", Err("nope".into()));
        history.clear();
        assert_eq!(history.pending_request(), None);
        assert_eq!(history.error_for("!a"), None);
        assert!(history.needs_request("!a"));
    }

    #[test]
    fn session_helpers_do_not_consider_an_end_as_active() {
        let session = TranscriptSession {
            id: "s".into(),
            ts: NOW,
            started_by: "@camille:sion.test".into(),
            ended_at: Some(NOW + 1_000),
            room: String::new(),
        };
        assert!(!session.active());
        assert!(TranscriptSession::default().active());
    }

    #[test]
    fn terminer_pour_tous_refuse_un_id_perime_un_autre_salon_ou_un_autre_onglet() {
        // Session exacte, salon connecté, Direct, module visible : seul cas
        // qui envoie quelque chose.
        assert_eq!(
            end_outcome("!a", Some("!a"), Some("s1"), Some("s1"), true, true, true),
            EndOutcome::Dispatch
        );
        // Id périmé : la session active a changé entre l'ouverture du menu et
        // le clic.
        assert_eq!(
            end_outcome("!a", Some("!a"), Some("s1"), Some("s2"), true, true, true),
            EndOutcome::Refused
        );
        // Session terminée (plus de session courante) ou absente au clic.
        assert_eq!(
            end_outcome("!a", Some("!a"), Some("s1"), None, true, true, true),
            EndOutcome::Refused
        );
        assert_eq!(
            end_outcome("!a", Some("!a"), None, Some("s1"), true, true, true),
            EndOutcome::Refused
        );
        assert_eq!(
            end_outcome("!a", Some("!a"), Some(""), Some(""), true, true, true),
            EndOutcome::Refused
        );
        // Changement de salon, vocal quitté, onglet Historique, module fermé.
        assert_eq!(
            end_outcome("!a", Some("!b"), Some("s1"), Some("s1"), true, true, true),
            EndOutcome::Refused
        );
        assert_eq!(
            end_outcome("!a", None, Some("s1"), Some("s1"), true, true, true),
            EndOutcome::Refused
        );
        assert_eq!(
            end_outcome("!a", Some("!a"), Some("s1"), Some("s1"), false, true, true),
            EndOutcome::Refused
        );
        assert_eq!(
            end_outcome("!a", Some("!a"), Some("s1"), Some("s1"), true, false, true),
            EndOutcome::Refused
        );
        assert_eq!(
            end_outcome("!a", Some("!a"), Some("s1"), Some("s1"), true, true, false),
            EndOutcome::Refused
        );
        assert_eq!(
            end_outcome("", Some(""), Some("s1"), Some("s1"), true, true, true),
            EndOutcome::Refused
        );
    }

    #[test]
    fn une_fin_locale_puis_son_echo_ne_termine_et_ne_compte_qu_une_fois() {
        // L'ACK local écrit une fin d'id `$local-...` ; l'écho Matrix arrive
        // ensuite avec un autre id d'événement mais le même id de session.
        let start = event(
            "$start",
            SESSION_TYPE,
            "@a",
            NOW - 3_000,
            json!({ "action": "start", "id": "s1", "ts": NOW - 3_000, "v": 1 }),
        );
        let local_end = event(
            "$local-transcript-end-s1",
            SESSION_TYPE,
            "@a",
            NOW,
            json!({ "action": "end", "id": "s1", "ts": NOW, "v": 1 }),
        );
        let echo = event(
            "$echo-end",
            SESSION_TYPE,
            "@a",
            NOW,
            json!({ "action": "end", "id": "s1", "ts": NOW, "v": 1 }),
        );
        let model = rebuild(&[start, local_end, echo], NOW + 1);
        let current = model.current.as_ref().expect("session adoptée");
        assert_eq!(current.ended_at, Some(NOW));
        assert!(!model.session_active());
        assert_eq!(model.sessions.len(), 1, "un seul enregistrement d'historique");
        assert_eq!(model.sessions[0].ended_at, Some(NOW));
    }

    #[test]
    fn un_marqueur_v2_n_est_jamais_une_session_v1() {
        // Mêmes champs utiles, seul le type diffère : `rebuild` doit l'ignorer
        // entièrement (ni session courante, ni historique).
        let start = event(
            "$v2-start",
            crate::transcription::V2_MARKER_EVENT_TYPE,
            "@a",
            NOW,
            json!({ "action": "start", "id": "s1", "ts": NOW, "v": 1 }),
        );
        let link = event(
            "$v2-link",
            crate::transcription::V2_MARKER_EVENT_TYPE,
            "@a",
            NOW + 1,
            json!({ "action": "link", "id": "s1", "room": "!session:hs", "parent": "!voix:hs", "ts": NOW + 1, "v": 1 }),
        );
        let model = rebuild(&[start, link], NOW + 1);
        assert!(model.current.is_none(), "aucune session adoptée");
        assert!(model.sessions.is_empty(), "aucun historique");
        // La même payload en v1 reste, elle, une session lisible.
        let v1 = event(
            "$v1-start",
            SESSION_TYPE,
            "@a",
            NOW,
            json!({ "action": "start", "id": "s1", "ts": NOW, "v": 1 }),
        );
        let model = rebuild(&[v1], NOW + 1);
        assert_eq!(model.current.unwrap().id, "s1");
    }

    fn link_start(id: &str, session: &str, room: &str, ts: i64) -> EvenementSion {
        event(
            id,
            SESSION_TYPE,
            "@camille:sion.test",
            ts,
            json!({
                "action": "start",
                "id": session,
                "ts": ts,
                "v": 1,
                "com.sion.transcript.room": room,
            }),
        )
    }

    #[test]
    fn l_historique_ne_liste_que_les_salons_lies_au_bon_vocal() {
        let events = [
            link_start("$live", "s-live", "!session-live:hs", NOW - 1_000),
            link_start("$old", "s-old", "!session-old:hs", NOW - 10_000),
            start("$legacy-v1", "s-legacy", NOW - 20_000, "@lou:hs"),
            end("$old-end", "s-old", NOW - 9_000),
            end("$legacy-end", "s-legacy", NOW - 15_000),
        ];
        let voice = rebuild(&events, NOW);
        let rooms = [
            SessionRoomInfo {
                room: "!session-live:hs".into(),
                created_at: NOW,
            },
            SessionRoomInfo {
                room: "!session-old:hs".into(),
                created_at: NOW - 9_000,
            },
            SessionRoomInfo {
                room: "!session-autre-vocal:hs".into(),
                created_at: NOW,
            },
        ];
        let entries = history_entries(&voice, &rooms[..2]);
        let keys: Vec<&str> = entries.iter().map(|entry| entry.key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["!session-live:hs", "!session-old:hs", "legacy:s-legacy"]
        );
        assert!(entries[0].active);
        assert_eq!(entries[0].session, "s-live");
        assert_eq!(entries[1].started_at, NOW - 10_000);
        assert!(entries[2].legacy);
        // Le salon d'un autre vocal, même passé à la fonction, ne vient pas
        // d'une liste filtrée : il n'a ni marqueur ni session et reste sans id.
        let autre = history_entries(&voice, &rooms[2..]);
        let entry = autre
            .iter()
            .find(|entry| entry.key == "!session-autre-vocal:hs")
            .expect("le salon fourni est listé");
        assert_eq!(entry.session, "");
        assert!(!entry.active);
    }

    #[test]
    fn une_session_active_passe_devant_et_les_legacy_sont_separes() {
        let events = [
            link_start("$live", "s-live", "!session-live:hs", NOW - 5_000),
            start("$ancienne", "s-ancienne", NOW - 3_000, "@lou:hs"),
            segment("$ligne", None, "@lou:hs", NOW - 500, "sans session"),
        ];
        let voice = rebuild(&events, NOW);
        let entries = history_entries(
            &voice,
            &[
                SessionRoomInfo {
                    room: "!session-live:hs".into(),
                    created_at: NOW - 6_000,
                },
                SessionRoomInfo {
                    room: "!session-recente:hs".into(),
                    created_at: NOW - 2_000,
                },
            ],
        );
        assert_eq!(entries[0].key, "!session-live:hs");
        assert!(entries[0].active);
        assert_eq!(entries[1].key, "!session-recente:hs");
        assert_eq!(entries[2].key, legacy_key("s-ancienne"));
        assert_eq!(entries.last().unwrap().key, "");
        assert!(entries.last().unwrap().legacy);
    }

    #[test]
    fn le_resume_affiche_prefere_le_plus_recent_complet() {
        let summary = |id: &str, complete: bool, at: i64, text: &str| {
            event(
                id,
                "com.sion.transcript.summary",
                "@camille:sion.test",
                at,
                json!({
                    "session": "s1",
                    "text": text,
                    "complete": complete,
                    "generated_at": at,
                    "v": 1,
                }),
            )
        };
        let events = [
            summary("$a", true, NOW - 10, "complet ancien"),
            summary("$b", false, NOW - 1, "partiel récent"),
            summary("$c", true, NOW - 5, "complet récent"),
            summary("$autre", true, NOW, "autre session"),
        ];
        // La dernière ligne porte une autre session : elle est écartée.
        let mut events = events.to_vec();
        events[3].content["session"] = json!("s2");
        let summaries = published_summaries(&events, "s1");
        let selected = select_summary(&summaries).expect("un résumé");
        assert_eq!(selected.text, "complet récent");
        assert!(selected.complete);
        // Sans aucun complet, le plus récent partiel est retenu.
        let only_partial = published_summaries(&events[1..2], "s1");
        assert_eq!(select_summary(&only_partial).unwrap().text, "partiel récent");
    }

    #[test]
    fn le_payload_plafonne_le_texte_et_marque_tronque() {
        let short = summary_payload("s1", "court", "fr", true, 10, 20, 30);
        assert_eq!(short["session"], "s1");
        assert_eq!(short["text"], "court");
        assert_eq!(short["complete"], true);
        assert!(short.get("truncated").is_none());
        let long = "é".repeat(SUMMARY_TEXT_LIMIT);
        let (capped, truncated) = cap_summary_text(&long);
        assert!(truncated);
        assert!(capped.len() <= SUMMARY_TEXT_LIMIT);
        assert!(capped.is_char_boundary(capped.len()));
        let payload = summary_payload("s1", &long, "fr", false, 10, 20, 30);
        assert_eq!(payload["truncated"], true);
        assert_eq!(payload["complete"], false);
        assert_eq!(payload["text"].as_str().unwrap().len(), SUMMARY_TEXT_LIMIT);
    }

    #[test]
    fn complete_seulement_si_present_au_debut() {
        assert!(summary_complete(None, NOW));
        assert!(summary_complete(Some(NOW - 1), NOW));
        assert!(summary_complete(Some(NOW + 30_000), NOW));
        assert!(!summary_complete(Some(NOW + 120_000), NOW));
    }

    #[test]
    fn le_direct_suit_le_lien_du_moteur_meme_apres_douze_heures() {
        let voice = "!voix:sion.test";
        let session_room = "!session:sion.test";
        // Le `start` projeté a plus de 12 h : la reconstruction seule ne le
        // retient pas comme session courante.
        let events = vec![start(
            "$vieux-start",
            "session-veille",
            NOW - FRESHNESS_MS - 60_000,
            "@camille:sion.test",
        )];
        let model = rebuild(&events, NOW);
        assert!(model.current.is_none());
        // Le moteur, lui, a encore ce lien : le Direct doit l'afficher.
        let link = crate::transcription::LinkedSession {
            id: "session-veille".into(),
            room: session_room.into(),
            parent: voice.into(),
            order: (NOW - FRESHNESS_MS - 60_000, "$lien".into()),
        };
        let direct =
            direct_transcript_session(&model, voice, Some(&link)).expect("session du lien");
        assert_eq!(direct.id, "session-veille");
        assert_eq!(direct.room, session_room);
        assert_eq!(direct.ts, NOW - FRESHNESS_MS - 60_000);
        // Sans lien, la reconstruction reprend la main et ne montre rien.
        assert!(direct_transcript_session(&model, voice, None).is_none());
        // Un lien d'un autre vocal est ignoré.
        let autre = crate::transcription::LinkedSession {
            parent: "!autre:sion.test".into(),
            ..link
        };
        assert!(direct_transcript_session(&model, voice, Some(&autre)).is_none());
    }

    #[test]
    fn une_session_tombstonee_disparait_de_l_historique() {
        assert!(session_room_visible(
            true,
            "join",
            false,
            Some("!vocal:hs"),
            "!vocal:hs"
        ));
        // Tombstone vu ou suppression terminée : jamais relisté.
        assert!(!session_room_visible(
            true,
            "join",
            true,
            Some("!vocal:hs"),
            "!vocal:hs"
        ));
        assert!(!session_room_visible(
            true,
            "leave",
            false,
            Some("!vocal:hs"),
            "!vocal:hs"
        ));
        assert!(!session_room_visible(
            true,
            "join",
            false,
            Some("!autre:hs"),
            "!vocal:hs"
        ));
        assert!(!session_room_visible(
            false,
            "join",
            false,
            Some("!vocal:hs"),
            "!vocal:hs"
        ));
    }
}
