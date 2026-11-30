//! Direct subscription to the shared native ASR engine. Only resulting text
//! is published to Matrix; microphone PCM stays in the local audio callback.
use crate::i18n::t;
use anyhow::Result;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::backend::Event;
use sion_matrix::EvenementSion;

pub struct Session {
    stopped: Arc<AtomicBool>,
    /// Fermé tant que le service vocal n'a pas revalidé le salon, la
    /// génération, la session et le mute/PTT courants. Un segment lu avant
    /// cette revalidation est jeté, jamais publié sous une session qui n'est
    /// plus la sienne.
    publish_allowed: Arc<AtomicBool>,
    reader: Option<std::thread::JoinHandle<()>>,
}

/// Type Matrix d'un segment de transcription (`crates/sion-asr/src/lib.rs`
/// émet `{"type":"segment","text":…,"t0":…,"t1":…}`).
pub(crate) const SEGMENT_EVENT_TYPE: &str = "com.sion.transcript";
/// Type Matrix du cycle de vie d'une session de transcription.
pub const SESSION_EVENT_TYPE: &str = "com.sion.transcript.session";
/// `type` de `m.room.create` d'un salon de session (plan 3.1).
#[allow(dead_code)] // Contrat du lot 0, consommé par la création au lot 1.
pub const TRANSCRIPT_ROOM_TYPE: &str = "com.sion.transcript";
/// Marqueur v2 publié dans le **salon vocal** (démarrage, lien, fin).
pub const V2_MARKER_EVENT_TYPE: &str = "com.sion.transcript.session.v2";
/// Demande de join d'un retardataire, dans le salon vocal.
#[allow(dead_code)] // Contrat du lot 0, consommé au lot 2.
pub const JOIN_REQUEST_EVENT_TYPE: &str = "com.sion.transcript.request";
/// État de lien dans le salon de session (repli de `m.room.create`).
#[allow(dead_code)] // Contrat du lot 0, consommé au lot 2.
pub const PARENT_STATE_EVENT_TYPE: &str = "com.sion.transcript.parent";
/// Résumé de session, dans le salon de session.
#[allow(dead_code)] // Contrat du lot 0, consommé au lot 3.
pub const SUMMARY_EVENT_TYPE: &str = "com.sion.transcript.summary";
/// Tombstone de suppression d'un salon de session.
#[allow(dead_code)] // Contrat du lot 0, consommé au lot 4.
pub const DELETED_STATE_EVENT_TYPE: &str = "com.sion.transcript.deleted";

/// Salon vocal d'origine et salon de session figés au démarrage du lecteur :
/// un segment n'est jamais publié dans un autre salon ni sous une autre
/// session. `session_room` est la seule destination (plan 4.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SegmentOrigin {
    pub voice_room: String,
    pub session_room: String,
    pub session: String,
}

/// Segment retenu pour publication, payload v1 déjà construit.
#[derive(Clone, Debug)]
pub(crate) struct OutgoingSegment {
    pub room: String,
    pub payload: Value,
    pub text_chars: usize,
    pub duration_ms: i64,
}

/// Résultat d'une livraison, en métadonnées seulement : ni le texte ni un
/// identifiant de contenu n'y figurent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SegmentDelivery {
    pub text_chars: usize,
    pub duration_ms: i64,
    pub delivered: bool,
    pub elapsed_ms: u128,
}

/// Décide ce qu'une ligne de sortie ASR produit. `None` = rien à publier :
/// ligne d'un autre type (`ready`, `error`, bruit), texte vide, identifiant de
/// session absent, porte fermée ou arrêt en cours.
///
/// L'arrêt en cours ne doit jamais rejeter un segment pendant que la session
/// vit : c'est la porte `publish_allowed` qui porte l'autorisation, `stopped`
/// seulement la sortie du lecteur.
pub(crate) fn outgoing_segment(
    line: &str,
    origin: &SegmentOrigin,
    publish_allowed: bool,
    stopped: bool,
) -> Option<OutgoingSegment> {
    if stopped
        || !publish_allowed
        || origin.session_room.trim().is_empty()
        || origin.session.trim().is_empty()
    {
        return None;
    }
    let value = serde_json::from_str::<Value>(line).ok()?;
    if value["type"].as_str() != Some("segment") {
        return None;
    }
    let text = value["text"].as_str().unwrap_or_default().trim();
    if text.is_empty() {
        return None;
    }
    let t0 = value["t0"].clone();
    let t1 = value["t1"].clone();
    let duration_ms = t0
        .as_i64()
        .zip(t1.as_i64())
        .map(|(start, end)| end.saturating_sub(start))
        .unwrap_or(0);
    Some(OutgoingSegment {
        room: origin.session_room.clone(),
        payload: json!({
            "text": text,
            "t0": t0,
            "t1": t1,
            "session": origin.session,
            "v": 1,
        }),
        text_chars: text.chars().count(),
        duration_ms,
    })
}

/// Frontière utilisée par le lecteur : décide puis livre au transport, au même
/// point que `core.envoyer_evenement` en production. Le test injecte un
/// transport factice et vérifie le salon, le type et le payload réellement
/// transmis ; sur un refus, le transport n'est jamais invoqué.
pub(crate) fn deliver_segment<T>(
    line: &str,
    origin: &SegmentOrigin,
    publish_allowed: bool,
    stopped: bool,
    send: T,
) -> Option<SegmentDelivery>
where
    T: FnOnce(&str, &'static str, Value) -> bool,
{
    let segment = outgoing_segment(line, origin, publish_allowed, stopped)?;
    let started = std::time::Instant::now();
    let delivered = send(&segment.room, SEGMENT_EVENT_TYPE, segment.payload);
    let elapsed_ms = started.elapsed().as_millis();
    if delivered {
        // Débit et ACK en métadonnées : longueur transcrite, durée audio,
        // latence d'envoi. Jamais le texte.
        log::info!(
            "[Sion][transcribe] segment publié : {} caractères, audio {} ms, envoi {} ms",
            segment.text_chars,
            segment.duration_ms,
            elapsed_ms
        );
    } else {
        log::warn!(
            "[Sion][transcribe] segment non publié : {} caractères, audio {} ms, envoi {} ms",
            segment.text_chars,
            segment.duration_ms,
            elapsed_ms
        );
    }
    Some(SegmentDelivery {
        text_chars: segment.text_chars,
        duration_ms: segment.duration_ms,
        delivered,
        elapsed_ms,
    })
}

/// Requête d'envoi d'une fin de session : salon capturé, type Matrix et
/// payload v1 construits ensemble. `None` si la session n'est plus exactement
/// celle adoptée pour ce salon (perdue, terminée, remplacée) : un clic sur un
/// id périmé n'envoie rien.
pub fn end_session_request(
    room: &str,
    current_room: Option<&str>,
    session: &str,
    current: Option<&LiveSession>,
    ts: i64,
) -> Option<(String, &'static str, Value)> {
    if room.is_empty() || current_room != Some(room) || session.trim().is_empty() {
        return None;
    }
    let live = current?;
    if live.id != session {
        return None;
    }
    Some((
        room.to_owned(),
        SESSION_EVENT_TYPE,
        json!({ "action": "end", "id": session, "ts": ts, "v": 1 }),
    ))
}

/// Segments lus mais pas encore publiés. Bien au-delà d'une réunion lente :
/// seul un serveur injoignable pendant des heures l'atteint.
const PUBLISH_QUEUE: usize = 1024;
/// Tentatives d'envoi d'un même segment. Un envoi expiré a pu arriver : le
/// doublon éventuel a le même expéditeur, `t0` et texte, et la vue l'écarte.
const PUBLISH_ATTEMPTS: u32 = 3;

/// Lecteur de sortie du moteur natif : consomme les lignes du moteur qui vient
/// d'être démarré et livre chaque segment au transport fourni, au même point
/// que `core.envoyer_evenement` en production. Le récepteur doit provenir du
/// moteur **déjà installé** (`start_native_with_output`), jamais d'un
/// abonnement pris avant un redémarrage.
///
/// Deux étages : ce fil vide le moteur sans jamais attendre Matrix, un second
/// publie dans l'ordre. Le moteur retire définitivement un abonné dont le
/// canal (32 lignes) est plein ; un lecteur bloqué sur des envois lents était
/// donc débranché en pleine réunion et plus rien n'était publié.
pub(crate) fn spawn_reader(
    receiver: std::sync::mpsc::Receiver<String>,
    origin: SegmentOrigin,
    events: async_channel::Sender<Event>,
    publish_allowed: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    send: Box<dyn Fn(&str, &'static str, Value) -> bool + Send + 'static>,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    let (queue, pending) = std::sync::mpsc::sync_channel::<String>(PUBLISH_QUEUE);
    let publisher = spawn_publisher(
        pending,
        origin,
        events.clone(),
        publish_allowed.clone(),
        stopped.clone(),
        send,
    )?;
    std::thread::Builder::new()
        .name("sion-transcript-read".into())
        .spawn(move || {
            let started = std::time::Instant::now();
            let mut lines = 0usize;
            while !stopped.load(Ordering::Acquire) {
                match receiver.recv_timeout(Duration::from_millis(100)) {
                    Ok(line) => {
                        lines += 1;
                        let value = serde_json::from_str::<Value>(&line).unwrap_or_default();
                        match value["type"].as_str() {
                            // Porte fermée tant que le service n'a pas revalidé
                            // l'état : un segment lu avant n'est jamais publié.
                            // Le publieur revérifie la porte au moment d'envoyer.
                            Some("segment") if publish_allowed.load(Ordering::Acquire) => {
                                if let Err(std::sync::mpsc::TrySendError::Full(_)) =
                                    queue.try_send(line)
                                {
                                    log::warn!(
                                        "[Sion][transcribe] file de publication pleine ({PUBLISH_QUEUE}) : segment écarté"
                                    );
                                }
                            }
                            Some("ready") => { let _ = events.send_blocking(Event::Notice(t("gpui.ui.the_transcription_model_is_ready").into())); }
                            Some("error") => { let _ = events.send_blocking(Event::Failed { id: None, message: value["message"].as_str().unwrap_or("Erreur du moteur de transcription").into() }); }
                            _ => {}
                        }
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(_) => {
                        // Le moteur a détruit son diffuseur. Pendant un arrêt
                        // normal `stopped` est déjà vrai ; sinon la session
                        // vit encore et le flux s'est fermé tout seul — la
                        // panne de démarrage que ce lecteur doit rendre
                        // visible, en métadonnées seulement (aucun texte).
                        if !stopped.load(Ordering::Acquire) {
                            log::warn!(
                                "[Sion][transcribe] flux du moteur fermé alors que la session vit ({} ligne(s), {} ms)",
                                lines,
                                started.elapsed().as_millis()
                            );
                        }
                        break;
                    }
                }
            }
            // Fermer la file laisse le publieur finir ce qui est déjà lu
            // (sauf arrêt réel, qu'il voit lui-même).
            drop(queue);
            let _ = publisher.join();
        })
}

/// Second étage : publie les segments lus, dans l'ordre, en réessayant un
/// envoi refusé ou expiré au lieu de perdre la phrase.
fn spawn_publisher(
    pending: std::sync::mpsc::Receiver<String>,
    origin: SegmentOrigin,
    events: async_channel::Sender<Event>,
    publish_allowed: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    send: Box<dyn Fn(&str, &'static str, Value) -> bool + Send + 'static>,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("sion-transcript-publish".into())
        .spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                let line = match pending.recv_timeout(Duration::from_millis(100)) {
                    Ok(line) => line,
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                };
                for attempt in 1..=PUBLISH_ATTEMPTS {
                    // `stopped` ne ferme la publication qu'à l'arrêt réel.
                    let Some(delivery) = deliver_segment(
                        &line,
                        &origin,
                        publish_allowed.load(Ordering::Acquire),
                        stopped.load(Ordering::Acquire),
                        |room, event_type, payload| send(room, event_type, payload),
                    ) else {
                        break;
                    };
                    if delivery.delivered {
                        break;
                    }
                    if attempt == PUBLISH_ATTEMPTS {
                        let _ = events.send_blocking(Event::Failed {
                            id: None,
                            message: "Publication de la transcription impossible ou trop lente"
                                .into(),
                        });
                        break;
                    }
                    // 1 s puis 2 s, interrompus par l'arrêt.
                    let until = std::time::Instant::now() + Duration::from_secs(1 << (attempt - 1));
                    while std::time::Instant::now() < until && !stopped.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            }
        })
}

impl Session {
    #[allow(clippy::too_many_arguments)]
    pub async fn start(
        core: Arc<sion_matrix::CoeurMatrix>,
        runtime: Arc<crate::runtime::Runtime>,
        events: async_channel::Sender<Event>,
        directory: PathBuf,
        session_id: String,
        voice_room: String,
        session_room: String,
        model: String,
        language: String,
    ) -> Result<Self> {
        anyhow::ensure!(
            !session_id.trim().is_empty(),
            "session de transcription sans identifiant"
        );
        let vad = directory.join("models/silero-vad-v6.2-F32.gguf");
        // Le récepteur sort du même appel que le démarrage : le moteur a déjà
        // arrêté le précédent et vidé ses anciens diffuseurs, donc le lecteur
        // n'est plus déconnecté par `OUTPUT.senders.clear()`.
        let (_port, receiver) = tokio::task::spawn_blocking(move || {
            if !vad.is_file() {
                crate::config::private_write(
                    &vad,
                    include_bytes!("../../src-tauri/resources/silero-vad-v6.2-F32.gguf"),
                )
                .map_err(|error| error.to_string())?;
            }
            // Capture fermée : `refresh_capture_gate` puis la revalidation du
            // service ouvrent le micro et la publication.
            sion_asr::start_native_with_output(model, language, Some(vad))
        })
        .await?
        .map_err(anyhow::Error::msg)?;
        let stopped = Arc::new(AtomicBool::new(false));
        let publish_allowed = Arc::new(AtomicBool::new(false));
        let origin = SegmentOrigin {
            voice_room,
            session_room,
            session: session_id,
        };
        let send: Box<dyn Fn(&str, &'static str, Value) -> bool + Send> =
            Box::new(move |room, event_type, payload| {
                let sent = runtime.block_on(async {
                    tokio::time::timeout(
                        Duration::from_secs(15),
                        core.envoyer_evenement(room, event_type, payload),
                    )
                    .await
                });
                match sent {
                    Ok(Ok(_)) => true,
                    Ok(Err(error)) => {
                        log::warn!(
                            "[Sion][transcribe] envoi du segment refusé par Matrix : {error}"
                        );
                        false
                    }
                    Err(_) => {
                        log::warn!("[Sion][transcribe] envoi du segment expiré après 15 s");
                        false
                    }
                }
            });
        let reader = spawn_reader(
            receiver,
            origin,
            events,
            publish_allowed.clone(),
            stopped.clone(),
            send,
        )?;
        Ok(Self {
            stopped,
            publish_allowed,
            reader: Some(reader),
        })
    }

    /// Ouvre la publication après revalidation complète côté service vocal.
    /// Séparé de `start` : le moteur peut charger plusieurs secondes et le
    /// salon, la génération, la session ou le mute ont pu changer entre-temps.
    pub fn allow_publication(&self) {
        self.publish_allowed.store(true, Ordering::Release);
    }

    /// Ferme la publication sans arrêter le lecteur : utilisé dès qu'un lien
    /// v2 remplace le legacy, pour qu'aucun segment ne parte plus dans le
    /// salon vocal pendant la bascule.
    pub fn suspend_publication(&self) {
        self.publish_allowed.store(false, Ordering::Release);
    }

    pub fn stop(mut self) {
        self.publish_allowed.store(false, Ordering::Release);
        self.stopped.store(true, Ordering::Release);
        sion_asr::shutdown();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Participation locale : cycle de vie de session et décision du moteur.
//
// Ces règles sont pures (aucun audio, aucun réseau) pour être testables avec
// des événements synthétiques. Elles reprennent le contrat de Tauri
// (`src/services/transcriptionService.ts`) et la reconstruction d'historique
// de `ui/transcripts.rs` : le `start` le plus ancien gagne, l'id le plus petit
// départage, un id terminé ne ressuscite jamais, et un `start` de plus de
// 12 h appartient à l'historique.
// ---------------------------------------------------------------------------

/// Même fenêtre que `SESSION_FRESHNESS_MS` (Tauri) et `FRESHNESS_MS`
/// (`ui/transcripts.rs`) : au-delà, un `start` ne devient pas la session
/// courante.
pub const SESSION_FRESHNESS_MS: i64 = 12 * 3600 * 1000;

/// Session `com.sion.transcript.session` adoptée pour le salon vocal courant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveSession {
    pub id: String,
    pub start: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionAction {
    Start,
    End,
}

/// Événement de session déjà validé (action, id non vide, horodatage).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionEvent {
    pub action: SessionAction,
    pub id: String,
    pub ts: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionChange {
    /// Doublon, start périmé, ou fin d'une autre session : rien à faire.
    Ignored,
    /// `current` est devenue cette session : le moteur peut démarrer.
    Started,
    /// `current` vient de se terminer : le moteur doit s'arrêter.
    Ended,
}

/// Sessions vues dans LE salon vocal courant. `ended` conserve les ids
/// terminés pour qu'un `start` rejoué (écho Matrix, reconnexion, historique)
/// ne ressuscite jamais une session close. Vidé au changement de salon.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sessions {
    current: Option<LiveSession>,
    ended: HashSet<String>,
}

impl Sessions {
    pub fn current(&self) -> Option<&LiveSession> {
        self.current.as_ref()
    }

    pub fn current_id(&self) -> Option<String> {
        self.current.as_ref().map(|session| session.id.clone())
    }

    /// Changement de salon ou fin d'appel : aucune session ni id terminé ne
    /// doit survivre à la session vocale.
    pub fn clear(&mut self) {
        self.current = None;
        self.ended.clear();
    }

    pub fn absorb(&mut self, event: &SessionEvent, now: i64) -> SessionChange {
        if event.id.trim().is_empty() {
            return SessionChange::Ignored;
        }
        match event.action {
            SessionAction::Start => self.adopt_start(&event.id, event.ts, now),
            SessionAction::End => self.adopt_end(&event.id),
        }
    }

    fn adopt_start(&mut self, id: &str, ts: i64, now: i64) -> SessionChange {
        // Un start périmé nourrit l'historique mais ne rejoint rien ; un id
        // déjà terminé ne revient pas (même règle que `rebuild`).
        if now.saturating_sub(ts) > SESSION_FRESHNESS_MS || self.ended.contains(id) {
            return SessionChange::Ignored;
        }
        if let Some(current) = &self.current {
            if current.id == id {
                return SessionChange::Ignored;
            }
            // Course entre deux propositions : la plus ancienne gagne, puis
            // le plus petit uuid, quel que soit l'ordre d'arrivée.
            if ts > current.start || (ts == current.start && id > current.id.as_str()) {
                return SessionChange::Ignored;
            }
        }
        self.current = Some(LiveSession {
            id: id.to_owned(),
            start: ts,
        });
        SessionChange::Started
    }

    fn adopt_end(&mut self, id: &str) -> SessionChange {
        self.ended.insert(id.to_owned());
        if self.current.as_ref().is_some_and(|session| session.id == id) {
            self.current = None;
            SessionChange::Ended
        } else {
            SessionChange::Ignored
        }
    }
}

/// Vrai si NOTRE moteur doit tourner. Une session v2 n'autorise l'ASR
/// qu'une fois un salon de session lié (`session_room` non vide) : sans lui,
/// un segment partirait avant même que le salon existe (plan 4.1.7). Le
/// legacy v1 reste accepté dans le salon vocal quand aucun lien v2 n'existe.
/// Sans session, un pair armé ne démarre rien : `should_propose` publie une
/// proposition et le moteur attend l'écho Matrix durable du `start`.
pub fn engine_should_run(
    armed: bool,
    linked_session_room: Option<&str>,
    legacy: Option<&LiveSession>,
) -> bool {
    armed && (linked_session_room.is_some_and(|room| !room.trim().is_empty()) || legacy.is_some())
}

/// Vrai si nous devons publier une proposition de `start` : armés, aucune
/// session active (v2 liée ou legacy adoptée), au moins un pair armé, aucune
/// proposition déjà en vol, et aucun `start` de pair encore actif. Ce dernier
/// point évite deux propositions concurrentes : on attend son `link`, puis
/// la demande de join (point 2) suffit à participer.
pub fn should_propose(
    armed: bool,
    session: Option<&LiveSession>,
    v2_linked: bool,
    remote_armed: usize,
    proposed: bool,
    foreign_start: bool,
) -> bool {
    armed
        && !v2_linked
        && session.is_none()
        && remote_armed > 0
        && !proposed
        && !foreign_start
}

/// Revalidation finale après le chargement du modèle : le moteur n'est
/// installé que si le consentement, le salon, la génération et l'identifiant
/// de session attendus sont encore ceux du démarrage. Un `start` concurrent
/// est déjà sérialisé par le verrou de `update_transcription` ; cette garde
/// couvre les changements survenus pendant un chargement long.
pub fn start_is_current(
    armed: bool,
    expected_room: &str,
    current_room: Option<&str>,
    expected_session: &str,
    current_session: Option<&str>,
    expected_generation: u64,
    current_generation: u64,
) -> bool {
    armed
        && current_room == Some(expected_room)
        && current_session == Some(expected_session)
        && expected_generation == current_generation
}

/// Action d'un marqueur vocal v2 (`com.sion.transcript.session.v2`).
#[allow(dead_code)] // Contrat du lot 0, consommé par l'élection au lot 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum V2Action {
    Start,
    Link,
    End,
}

/// Marqueur v2 validé. `start` n'a ni salon ni parent ; `link` exige les deux ;
/// `end` porte au moins son salon.
#[allow(dead_code)] // Contrat du lot 0, consommé par l'élection au lot 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct V2Marker {
    pub action: V2Action,
    pub id: String,
    pub room: Option<String>,
    pub parent: Option<String>,
    pub ts: i64,
    pub reason: Option<String>,
}

/// Demande de join d'un retardataire (`com.sion.transcript.request`).
#[allow(dead_code)] // Contrat du lot 0, consommé au lot 2.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JoinRequest {
    pub id: String,
    pub room: String,
    pub ts: i64,
}

#[allow(dead_code)] // Contrat du lot 0, consommé par les parseurs ci-dessous.
fn champ_texte(contenu: &Value, cle: &str) -> Option<String> {
    contenu
        .get(cle)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|valeur| !valeur.is_empty())
        .map(str::to_owned)
}

/// Parse strict d'un marqueur v2 : `v == 1`, action connue, identifiant non
/// vide, et `link` avec salon **et** parent. Tout le reste est ignoré — un
/// ancien client ne doit jamais prendre ce type pour une session v1.
#[allow(dead_code)] // Contrat du lot 0, consommé par l'élection au lot 1.
pub fn parse_v2_marker(event: &EvenementSion) -> Option<V2Marker> {
    if event.type_ != V2_MARKER_EVENT_TYPE {
        return None;
    }
    let contenu = &event.content;
    if contenu.get("v").and_then(Value::as_i64) != Some(1) {
        return None;
    }
    let action = match contenu.get("action").and_then(Value::as_str) {
        Some("start") => V2Action::Start,
        Some("link") => V2Action::Link,
        Some("end") => V2Action::End,
        _ => return None,
    };
    let id = champ_texte(contenu, "id")?;
    let room = champ_texte(contenu, "room");
    let parent = champ_texte(contenu, "parent");
    if action == V2Action::Link && (room.is_none() || parent.is_none()) {
        return None;
    }
    Some(V2Marker {
        action,
        id,
        room,
        parent,
        ts: contenu
            .get("ts")
            .and_then(Value::as_i64)
            .unwrap_or(event.ts),
        reason: champ_texte(contenu, "reason"),
    })
}

/// Parse strict d'une demande de join : `action == "join"`, `v == 1`, id et
/// salon non vides.
#[allow(dead_code)] // Contrat du lot 0, consommé au lot 2.
pub fn parse_join_request(event: &EvenementSion) -> Option<JoinRequest> {
    if event.type_ != JOIN_REQUEST_EVENT_TYPE {
        return None;
    }
    let contenu = &event.content;
    if contenu.get("v").and_then(Value::as_i64) != Some(1) {
        return None;
    }
    if contenu.get("action").and_then(Value::as_str) != Some("join") {
        return None;
    }
    Some(JoinRequest {
        id: champ_texte(contenu, "id")?,
        room: champ_texte(contenu, "room")?,
        ts: contenu
            .get("ts")
            .and_then(Value::as_i64)
            .unwrap_or(event.ts),
    })
}

/// Ordre serveur d'un marqueur : `(origin_server_ts, event_id)`. Il départage
/// l'élection, jamais le `ts` client (plan 4.1.3).
pub type MarkerOrder = (i64, String);

// ── Lot 2 : demande de join, consentement, auto-acceptation ────────────────

/// Durée de vie d'un consentement local (plan 3.4, critère 0).
pub const CONSENT_TTL_MS: i64 = 10 * 60 * 1000;
/// Réémissions de `com.sion.transcript.request` : 5 s, 15 s, 45 s (plan 4.3).
pub const JOIN_REQUEST_BACKOFF_MS: [i64; 3] = [5_000, 15_000, 45_000];
/// Fenêtre pendant laquelle une demande de l'historique reste traitable.
pub const JOIN_REQUEST_FRESHNESS_MS: i64 = 10 * 60 * 1000;

/// Payload de `com.sion.transcript.request` (plan 3.3.4) : aucun texte.
pub fn join_request_payload(session: &str, room: &str, ts: i64) -> Value {
    json!({ "action": "join", "id": session, "room": room, "ts": ts, "v": 1 })
}

/// Délai avant la réémission `attempt` (0 = 5 s), `None` quand la demande
/// cesse d'être réémise et attend un clic « Redemander ».
pub fn join_request_delay_ms(attempt: usize) -> Option<i64> {
    JOIN_REQUEST_BACKOFF_MS.get(attempt).copied()
}

/// Barème de réémission épuisé sans invitation : plus aucun membre dans le
/// salon de session, donc personne pour inviter ni transcrire. Le lien v2
/// est mort et doit être terminé (`stale`) plutôt que de faire boucler
/// « Redemander » sur un salon vide.
pub fn dead_transcript_link(
    waiting: bool,
    still_linked: bool,
    session_room_member: bool,
    other_members: usize,
) -> bool {
    waiting && still_linked && !session_room_member && other_members == 0
}

/// Consentement local émis par le clic « Rejoindre » (plan 3.4, critère 0).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingConsent {
    pub session: String,
    pub session_room: String,
    pub voice_room: String,
    pub expires: i64,
}

impl PendingConsent {
    pub fn new(session: &str, session_room: &str, voice_room: &str, now: i64) -> Self {
        Self {
            session: session.to_owned(),
            session_room: session_room.to_owned(),
            voice_room: voice_room.to_owned(),
            expires: now.saturating_add(CONSENT_TTL_MS),
        }
    }

    pub fn valid(&self, now: i64) -> bool {
        now < self.expires
    }

    pub fn matches(&self, session: &str, room: &str, voice_room: &str) -> bool {
        self.session == session && self.session_room == room && self.voice_room == voice_room
    }
}

/// Consentements en attente, au plus un par couple `(session, room)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PendingConsents {
    entries: Vec<PendingConsent>,
}

impl PendingConsents {
    pub fn remember(&mut self, consent: PendingConsent) {
        self.entries
            .retain(|entry| !(entry.session == consent.session && entry.session_room == consent.session_room));
        self.entries.push(consent);
    }

    pub fn get(&self, session: &str, room: &str, voice_room: &str, now: i64) -> Option<&PendingConsent> {
        self.entries
            .iter()
            .find(|entry| entry.valid(now) && entry.matches(session, room, voice_room))
    }

    pub fn forget(&mut self, session: &str, room: &str) {
        self.entries
            .retain(|entry| !(entry.session == session && entry.session_room == room));
    }

    /// Oublie tous les consentements d'une session, quel que soit le salon :
    /// une fin de session v2 ne doit laisser aucun accord derrière elle.
    pub fn forget_session(&mut self, session: &str) {
        self.entries.retain(|entry| entry.session != session);
    }

    pub fn prune(&mut self, now: i64) {
        self.entries.retain(|entry| entry.valid(now));
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Vue lecture seule, pour la persistance JSON du profil.
    pub fn entries(&self) -> &[PendingConsent] {
        &self.entries
    }
}

/// Faits d'une invitation, lus dans l'état dépouillé avant tout `join`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InviteFacts<'a> {
    pub room_type: Option<&'a str>,
    pub custom_v: Option<i64>,
    pub custom_parent: Option<&'a str>,
    pub custom_session: Option<&'a str>,
    pub encryption: Option<&'a str>,
    /// `None` = `m.room.join_rules` absent de l'état d'invitation.
    pub join_rule: Option<&'a str>,
    pub inviter: Option<&'a str>,
    pub inviter_joined_voice: bool,
    pub inviter_in_call: bool,
}

/// État local nécessaire à la règle 3.4.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalInviteState<'a> {
    pub now: i64,
    pub voice_room: Option<&'a str>,
    pub linked_session: Option<&'a LinkedSession>,
    pub session_ended: bool,
    pub consent: Option<&'a PendingConsent>,
}

/// Motif de refus pré-join, journalisé et jamais montré (plan 3.4.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoAcceptRefusal {
    NoConsent,
    ConsentExpired,
    WrongType,
    WrongCustomVersion,
    WrongParent,
    WrongSession,
    SessionEnded,
    MissingEncryption,
    JoinRulesNotInvite,
    MissingInviter,
    InviterNotMember,
    InviterNotInCall,
}

impl AutoAcceptRefusal {
    pub fn label(self) -> &'static str {
        match self {
            Self::NoConsent => "noConsent",
            Self::ConsentExpired => "consentExpired",
            Self::WrongType => "wrongType",
            Self::WrongCustomVersion => "wrongCustomVersion",
            Self::WrongParent => "wrongParent",
            Self::WrongSession => "wrongSession",
            Self::SessionEnded => "sessionEnded",
            Self::MissingEncryption => "missingEncryption",
            Self::JoinRulesNotInvite => "joinRulesNotInvite",
            Self::MissingInviter => "missingInviter",
            Self::InviterNotMember => "inviterNotMember",
            Self::InviterNotInCall => "inviterNotInCall",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoAcceptDecision {
    Accept,
    Decline(AutoAcceptRefusal),
    /// État local encore incomplet (pas dans l'appel, lien pas encore vu) :
    /// l'invitation reste en attente et sera réévaluée.
    Wait,
}

/// Règle 3.4, pure : critères 0 à 5. `Wait` seulement quand l'état vocal
/// manque ; un fait d'invitation invalide est toujours un refus.
pub fn auto_accept_decision(
    facts: &InviteFacts<'_>,
    local: &LocalInviteState<'_>,
) -> AutoAcceptDecision {
    let Some(voice_room) = local.voice_room.filter(|room| !room.trim().is_empty()) else {
        return AutoAcceptDecision::Wait;
    };
    // 3 (fin) : une session déjà terminée ne se rejoint jamais, même si la
    // fin a déjà retiré le lien.
    if local.session_ended {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::SessionEnded);
    }
    let Some(link) = local.linked_session else {
        return AutoAcceptDecision::Wait;
    };
    // 0. Consentement local pour CE couple (session, room), non expiré.
    let Some(consent) = local.consent else {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::NoConsent);
    };
    if !consent.valid(local.now) {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::ConsentExpired);
    }
    // 1-2. Type de création.
    if facts.room_type != Some(TRANSCRIPT_ROOM_TYPE) {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongType);
    }
    // 3. Clé non standard de `m.room.create`.
    if facts.custom_v != Some(1) {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongCustomVersion);
    }
    if facts.custom_parent != Some(voice_room) {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongParent);
    }
    let Some(session) = facts.custom_session else {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongSession);
    };
    if session != link.id || !consent.matches(session, link.room.as_str(), voice_room) {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongSession);
    }
    // 4. Chiffrement Megolm obligatoire.
    if facts.encryption != Some("m.megolm.v1.aes-sha2") {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::MissingEncryption);
    }
    // 4b. `join_rules` présent doit valoir `invite`.
    if facts.join_rule.is_some_and(|rule| rule != "invite") {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::JoinRulesNotInvite);
    }
    // 5. Invitant membre du vocal et présent dans l'appel.
    if facts.inviter.filter(|id| !id.trim().is_empty()).is_none() {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::MissingInviter);
    }
    if !facts.inviter_joined_voice {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::InviterNotMember);
    }
    if !facts.inviter_in_call {
        return AutoAcceptDecision::Decline(AutoAcceptRefusal::InviterNotInCall);
    }
    AutoAcceptDecision::Accept
}

/// Motif de sortie après `join` (plan 3.4.7-8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostJoinRefusal {
    WrongParent,
    WrongSession,
    HistoryNotJoined,
    JoinRuleNotInvite,
    NotEncrypted,
}

impl PostJoinRefusal {
    pub fn label(self) -> &'static str {
        match self {
            Self::WrongParent => "postWrongParent",
            Self::WrongSession => "postWrongSession",
            Self::HistoryNotJoined => "postHistoryNotJoined",
            Self::JoinRuleNotInvite => "postJoinRuleNotInvite",
            Self::NotEncrypted => "postNotEncrypted",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PostJoinFacts<'a> {
    pub parent: Option<&'a str>,
    pub session: Option<&'a str>,
    pub expected_parent: &'a str,
    pub expected_session: &'a str,
    pub history_visibility: Option<&'a str>,
    pub join_rule: Option<&'a str>,
    pub encrypted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostJoinDecision {
    Keep,
    LeaveAndForget(PostJoinRefusal),
}

/// Vérifications post-join, pures. Tout champ inconnu est un échec.
pub fn post_join_decision(facts: &PostJoinFacts<'_>) -> PostJoinDecision {
    if facts.parent != Some(facts.expected_parent) {
        return PostJoinDecision::LeaveAndForget(PostJoinRefusal::WrongParent);
    }
    if facts.session != Some(facts.expected_session) {
        return PostJoinDecision::LeaveAndForget(PostJoinRefusal::WrongSession);
    }
    if facts.history_visibility != Some("joined") {
        return PostJoinDecision::LeaveAndForget(PostJoinRefusal::HistoryNotJoined);
    }
    if facts.join_rule != Some("invite") {
        return PostJoinDecision::LeaveAndForget(PostJoinRefusal::JoinRuleNotInvite);
    }
    if !facts.encrypted {
        return PostJoinDecision::LeaveAndForget(PostJoinRefusal::NotEncrypted);
    }
    PostJoinDecision::Keep
}

/// Réponse à une demande de join (plan 4.2.3) : le demandeur doit être un
/// participant courant, pas déjà membre, et une seule invitation par
/// `(session, user)`.
pub fn should_invite_requester(
    same_voice_room: bool,
    link_matches: bool,
    sender_is_self: bool,
    sender_in_call: bool,
    sender_membership: Option<&str>,
    already_attempted: bool,
) -> bool {
    same_voice_room
        && link_matches
        && !sender_is_self
        && sender_in_call
        && !matches!(sender_membership, Some("join") | Some("invite"))
        && !already_attempted
}

/// Idempotence des invitations émises par CE client, par `(session, user)`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResponderBook {
    attempted: HashSet<(String, String)>,
}

impl ResponderBook {
    /// Réserve la tentative ; `false` si elle a déjà eu lieu (écho, historique
    /// rejoué, deux demandes rapprochées).
    pub fn begin(&mut self, session: &str, user: &str) -> bool {
        self.attempted.insert((session.to_owned(), user.to_owned()))
    }

    pub fn contains(&self, session: &str, user: &str) -> bool {
        self.attempted
            .contains(&(session.to_owned(), user.to_owned()))
    }

    pub fn forget_session(&mut self, session: &str) {
        self.attempted.retain(|(known, _)| known != session);
    }

    /// Libère une tentative dont l'invitation a échoué (erreur transitoire) :
    /// une demande réémise pourra être retentée.
    pub fn forget(&mut self, session: &str, user: &str) {
        self.attempted
            .remove(&(session.to_owned(), user.to_owned()));
    }
}

/// Session v2 liée : le `link` est autoritaire. `parent` est le salon vocal
/// d'origine, `room` le salon de session où partent les segments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedSession {
    pub id: String,
    pub room: String,
    pub parent: String,
    pub order: MarkerOrder,
}

/// Raison d'un `end` v2 publié pour un lien retrouvé dans l'historique ou
/// resté sans aucun membre : ce n'est pas une fin d'appel, c'est un résidu.
pub const V2_END_REASON_STALE: &str = "stale";

/// Sort d'un `link` v2 connu seulement par l'historique au moment d'armer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveredLink {
    /// Session encore vivante : l'adopter.
    Adopt,
    /// Session d'un appel terminé : publier `end` (`stale`) et l'oublier.
    EndStale,
}

/// Un `link` présent dans l'historique n'est repris que s'il est vivant :
/// vu en direct pendant l'appel, assez récent et encore couvert par un pair
/// armé. Sinon tout le monde a quitté l'appel sans terminer la session et
/// republier dedans créerait une transcription dans le salon de la veille.
pub fn recovered_link_decision(
    link_ts: i64,
    now: i64,
    remote_armed: bool,
    seen_live: bool,
) -> RecoveredLink {
    if seen_live {
        return RecoveredLink::Adopt;
    }
    if now.saturating_sub(link_ts) > SESSION_FRESHNESS_MS {
        return RecoveredLink::EndStale;
    }
    if remote_armed {
        RecoveredLink::Adopt
    } else {
        RecoveredLink::EndStale
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum V2Change {
    /// Doublon, start périmé/terminé, ou second `link` non autoritaire.
    Ignored,
    /// Nouveau candidat de démarrage enregistré.
    Start,
    /// Ce `link` devient la session courante (premier par ordre serveur).
    Linked,
    /// Fin de la session liée : le moteur doit s'arrêter.
    Ended,
}

/// Décision d'élection pour NOTRE proposition de `start`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElectionDecision {
    /// Nous sommes le plus ancien `start` actif : créer le salon et publier
    /// le `link`.
    Create,
    /// Un autre `start` est plus ancien : attendre son `link`.
    Wait,
    /// Un `link` existe déjà et ne porte pas notre id : publier `end`
    /// (`superseded`) et ne rien créer.
    Superseded,
}

/// Fraîcheur d'un `start` : au-delà, il est tenu pour un résidu (crash, jour
/// précédent) et ne doit plus bloquer une nouvelle proposition.
pub const V2_START_FRESHNESS_MS: i64 = 120_000;

/// Marqueurs v2 vus dans LE salon vocal courant. Pur et sans horloge : les
/// tests injectent les ordres serveur. `starts` garde le plus ancien ordre
/// par id (vidé dès qu'un `link` tranche), `ends` empêche toute résurrection,
/// `link` autoritaire tranche.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct V2Sessions {
    starts: BTreeMap<String, MarkerOrder>,
    ends: HashSet<String>,
    link: Option<LinkedSession>,
    /// Every non-ended `link` seen, by id. Two proposals can each create a
    /// room: the authoritative one is re-chosen when an order changes, so a
    /// foreign link first compared against our provisional order is not lost.
    links: BTreeMap<String, LinkedSession>,
}

/// Ordre posé localement avant l'écho serveur (`~id` pour un start,
/// `$local-link-id` pour un link). Il vient de l'horloge du PC, pas de
/// `origin_server_ts` : le comparer aux ordres serveur des pairs laisserait
/// une horloge en retard gagner l'élection chez nous seulement.
fn provisional(order: &MarkerOrder) -> bool {
    order.1.starts_with('~') || order.1.starts_with("$local-")
}

/// Ordre retenu pour un même id : le plus ancien, sauf qu'un ordre serveur
/// remplace toujours l'ordre local provisoire (même s'il est plus récent).
/// Entre ids différents, l'ordre provisoire sert d'intérim ; son écho corrige
/// la décision puisque les liens concurrents restent connus.
fn replaces(next: &MarkerOrder, current: &MarkerOrder) -> bool {
    match (provisional(current), provisional(next)) {
        (true, false) => true,
        (false, true) => false,
        _ => next < current,
    }
}

impl V2Sessions {
    pub fn link(&self) -> Option<&LinkedSession> {
        self.link.as_ref()
    }

    /// Un `end` a-t-il déjà clos cet id ? (critère « session non terminée »).
    pub fn is_ended(&self, id: &str) -> bool {
        self.ends.contains(id)
    }

    pub fn clear(&mut self) {
        self.starts.clear();
        self.ends.clear();
        self.link = None;
        self.links.clear();
    }

    /// Absorbe un marqueur déjà validé, avec son ordre serveur. Un `link`
    /// arrivé après un `end` du même id est ignoré, comme un `start` après
    /// son `end`.
    pub fn absorb(&mut self, marker: &V2Marker, order: MarkerOrder) -> V2Change {
        if marker.id.trim().is_empty() {
            return V2Change::Ignored;
        }
        match marker.action {
            V2Action::Start => {
                if self.link.is_some() || self.ends.contains(&marker.id) {
                    return V2Change::Ignored;
                }
                match self.starts.entry(marker.id.clone()) {
                    std::collections::btree_map::Entry::Occupied(mut entry) => {
                        if replaces(&order, entry.get()) {
                            entry.insert(order);
                            return V2Change::Start;
                        }
                        return V2Change::Ignored;
                    }
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert(order);
                        return V2Change::Start;
                    }
                };
            }
            V2Action::Link => {
                let (Some(room), Some(parent)) = (marker.room.as_ref(), marker.parent.as_ref())
                else {
                    return V2Change::Ignored;
                };
                if self.ends.contains(&marker.id) {
                    return V2Change::Ignored;
                }
                let candidate = LinkedSession {
                    id: marker.id.clone(),
                    room: room.clone(),
                    parent: parent.clone(),
                    order,
                };
                match self.links.get_mut(&marker.id) {
                    Some(known) if !replaces(&candidate.order, &known.order) => {}
                    Some(known) => known.order = candidate.order,
                    None => {
                        self.links.insert(marker.id.clone(), candidate);
                    }
                }
                // Premier `link` par (origin_server_ts, event_id) : un lien
                // plus ancien, même arrivé plus tard, reste autoritaire.
                let best = self
                    .links
                    .values()
                    .min_by(|a, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)))
                    .cloned();
                let switched = match (&self.link, &best) {
                    (Some(current), Some(best)) => current.id != best.id,
                    (None, Some(_)) => true,
                    _ => false,
                };
                self.link = best;
                if !switched {
                    return V2Change::Ignored;
                }
                // Un lien tranche l'élection : les starts en attente ne
                // servent plus (un start absorbé après un link est déjà
                // `Ignored`). Sans cela, le start d'un perdant qui n'a jamais
                // publié son `end` bloquerait tout redémarrage après la
                // session, chez tous les pairs.
                self.starts.clear();
                V2Change::Linked
            }
            V2Action::End => {
                self.ends.insert(marker.id.clone());
                self.starts.remove(&marker.id);
                self.links.remove(&marker.id);
                if self.link.as_ref().is_some_and(|link| link.id == marker.id) {
                    // Les liens perdants restants sont abandonnés par leurs
                    // créateurs : aucun ne devient la session après la fin.
                    self.link = None;
                    self.links.clear();
                    V2Change::Ended
                } else {
                    V2Change::Ignored
                }
            }
        }
    }

    /// `start` actif le plus ancien au sens `(origin_server_ts, event_id)`.
    pub fn oldest_start(&self) -> Option<(&str, &MarkerOrder)> {
        self.starts
            .iter()
            .min_by(|(id_a, ordre_a), (id_b, ordre_b)| {
                ordre_a.cmp(ordre_b).then_with(|| id_a.cmp(id_b))
            })
            .map(|(id, ordre)| (id.as_str(), ordre))
    }

    pub fn is_oldest(&self, id: &str) -> bool {
        self.oldest_start().is_some_and(|(oldest, _)| oldest == id)
    }

    /// Un `start` actif d'un autre id que le nôtre existe-t-il ? `local_id`
    /// vaut `None` avant toute création : tout start vu est alors un pair.
    pub fn has_foreign_start(&self, local_id: Option<&str>) -> bool {
        self.starts
            .keys()
            .any(|id| Some(id.as_str()) != local_id)
    }

    /// Oublie les starts plus vieux que `V2_START_FRESHNESS_MS` : un start
    /// jamais terminé (crash, session d'un jour précédent) ne doit ni bloquer
    /// une proposition ni fausser l'élection. À appeler avant toute décision.
    pub fn prune_stale_starts(&mut self, now: i64) {
        let cutoff = now.saturating_sub(V2_START_FRESHNESS_MS);
        self.starts.retain(|_, order| order.0 >= cutoff);
    }
}

/// Décision après la fenêtre d'élection. `link` autoritaire d'abord, puis le
/// plus ancien `start`; un start d'un id non lié est ignoré dès qu'un lien
/// existe (plan 4.1.6).
pub fn election_decision(v2: &V2Sessions, local_id: &str) -> ElectionDecision {
    if let Some(link) = v2.link() {
        return if link.id == local_id {
            ElectionDecision::Wait
        } else {
            ElectionDecision::Superseded
        };
    }
    if v2.is_oldest(local_id) {
        ElectionDecision::Create
    } else {
        ElectionDecision::Wait
    }
}

/// Un `start` v1 (ancien client) n'est adopté que tant qu'aucune session v2
/// n'est liée : sinon le moteur basculerait dans le salon vocal (plan 4.8.4).
pub fn legacy_session_allowed(v2: &V2Sessions) -> bool {
    v2.link().is_none()
}

/// Payload v2 `start` (plan 3.3.1) : aucun salon, aucun texte.
pub fn v2_start_payload(id: &str, ts: i64) -> Value {
    json!({ "action": "start", "id": id, "ts": ts, "v": 1 })
}

/// Payload v2 `link` (plan 3.3.2).
pub fn v2_link_payload(id: &str, room: &str, parent: &str, ts: i64) -> Value {
    json!({ "action": "link", "id": id, "room": room, "parent": parent, "ts": ts, "v": 1 })
}

/// Payload v2 `end` (plan 3.3.3) ; `room` absent pour un id jamais lié.
pub fn v2_end_payload(id: &str, room: Option<&str>, reason: &str, ts: i64) -> Value {
    let mut payload = json!({ "action": "end", "id": id, "reason": reason, "ts": ts, "v": 1 });
    if let Some(room) = room {
        payload["room"] = json!(room);
    }
    payload
}

/// Traduction d'un marqueur v2 en événement v1 pour le cache d'affichage du
/// salon vocal : le `link` devient le `start` que la bannière « X transcrit
/// cet appel » sait déjà lire, le `end` sa fin. Aucun moteur ne consomme cet
/// événement : c'est une projection d'interface, pas une session publiée.
pub fn marker_as_session_event(event: &EvenementSion) -> Option<EvenementSion> {
    let marker = parse_v2_marker(event)?;
    let action = match marker.action {
        V2Action::Link => "start",
        V2Action::End => "end",
        V2Action::Start => return None,
    };
    let mut content = json!({ "action": action, "id": marker.id, "ts": marker.ts, "v": 1 });
    if action == "start" {
        content["com.sion.transcript.room"] = json!(marker.room?);
    }
    Some(EvenementSion {
        salon: event.salon.clone(),
        event_id: event.event_id.clone(),
        type_: SESSION_EVENT_TYPE.into(),
        sender: event.sender.clone(),
        ts: event.ts,
        content,
    })
}

/// Fin v2 : un `end` dans le salon vocal et, seulement si nous sommes membres
/// du salon de session, un `end` v1 dans ce salon (plan 4.6 / 3.3.8). Le
/// marqueur vocal est autoritaire ; sans adhésion, écrire dans le salon de
/// session échouerait (« salon inconnu ») et l'échec ne doit pas bloquer la
/// fin locale. `None` si la session n'est plus celle liée.
pub fn end_v2_requests(
    voice_room: &str,
    current_voice_room: Option<&str>,
    session: &str,
    link: Option<&LinkedSession>,
    session_room_member: bool,
    ts: i64,
) -> Option<Vec<(String, &'static str, Value)>> {
    if voice_room.is_empty() || current_voice_room != Some(voice_room) {
        return None;
    }
    let link = link.filter(|link| link.id == session && !link.room.is_empty())?;
    let mut requetes = vec![(
        voice_room.to_owned(),
        V2_MARKER_EVENT_TYPE,
        v2_end_payload(session, Some(&link.room), "call_ended", ts),
    )];
    if session_room_member {
        requetes.push((
            link.room.clone(),
            SESSION_EVENT_TYPE,
            json!({ "action": "end", "id": session, "ts": ts, "v": 1 }),
        ));
    }
    Some(requetes)
}

/// Faut-il abandonner le salon de session que NOTRE proposition a créé ?
/// Seul un salon jamais adopté comme lien et non terminé est un perdant
/// (`end superseded` puis sortie). Un salon qui a été autoritaire, ou déjà
/// terminé, porte l'historique : on ne le quitte jamais tout seul.
pub fn should_abandon_created(
    created_id: &str,
    winning_id: &str,
    ended: bool,
    was_linked: bool,
) -> bool {
    created_id != winning_id && !ended && !was_linked
}

/// Une fin de session v2 doit-elle encore publier un désarmement ? Faux une
/// fois l'état retombé : un écho Matrix tardif après une fin locale ne
/// rejoue rien (idempotence).
pub fn end_requires_disarm(armed: bool, waiting: bool, retry: bool) -> bool {
    armed || waiting || retry
}

/// « Retirer ma participation » qui laisse le salon de session sans aucun
/// autre membre joint : quitter sans publier `end` laisserait un lien v2
/// actif dans le vocal, avec personne pour inviter ni transcrire. La session
/// doit être terminée avant le leave quand elle est encore le lien courant.
pub fn last_member_should_end_session(
    linked_id: Option<&str>,
    linked_room: Option<&str>,
    session: &str,
    session_room: &str,
    other_members: usize,
) -> bool {
    !session.is_empty()
        && !session_room.is_empty()
        && linked_id == Some(session)
        && linked_room == Some(session_room)
        && other_members == 0
}

#[cfg(test)]
mod delivery_tests {
    use super::{
        LiveSession, SEGMENT_EVENT_TYPE, SESSION_EVENT_TYPE, SegmentOrigin, deliver_segment,
        end_session_request, outgoing_segment,
    };
    use serde_json::json;
    use std::cell::RefCell;

    const ROOM: &str = "!vocal:sion.test";
    const SESSION_ROOM: &str = "!session:sion.test";
    const SESSION: &str = "session-a";

    fn origin() -> SegmentOrigin {
        SegmentOrigin {
            voice_room: ROOM.into(),
            session_room: SESSION_ROOM.into(),
            session: SESSION.into(),
        }
    }

    /// Ligne exacte émise par `crates/sion-asr/src/lib.rs` (worker ASR).
    fn segment_line() -> String {
        r#"{"type":"segment","text":"Bonjour tout le monde","t0":1000,"t1":2500}"#.to_owned()
    }

    #[test]
    fn un_segment_vivant_est_livre_avec_le_payload_v1() {
        // Le cas rapporté : la porte est ouverte et la session vit. Un arrêt
        // qui n'a pas eu lieu (`stopped = false`) ne doit rien rejeter.
        let segment = outgoing_segment(&segment_line(), &origin(), true, false)
            .expect("un segment vivant doit être publié");
        assert_eq!(segment.room, SESSION_ROOM);
        assert_eq!(segment.text_chars, 21);
        assert_eq!(segment.duration_ms, 1500);
        assert_eq!(
            segment.payload,
            json!({
                "text": "Bonjour tout le monde",
                "t0": 1000,
                "t1": 2500,
                "session": SESSION,
                "v": 1,
            })
        );
    }

    #[test]
    fn la_livraison_appelle_le_transport_au_point_de_envoyer_evenement() {
        let sent = RefCell::new(Vec::new());
        let delivery = deliver_segment(&segment_line(), &origin(), true, false, |room, event_type, payload| {
            sent.borrow_mut()
                .push((room.to_owned(), event_type.to_owned(), payload));
            true
        })
        .expect("segment livrable");
        assert!(delivery.delivered);
        assert_eq!(delivery.text_chars, 21);
        assert_eq!(delivery.duration_ms, 1500);
        let sent = sent.borrow();
        assert_eq!(sent.len(), 1, "le transport doit être appelé une fois");
        let (room, event_type, payload) = &sent[0];
        assert_eq!(room, SESSION_ROOM);
        assert_eq!(event_type, SEGMENT_EVENT_TYPE);
        assert_eq!(payload["session"], SESSION);
        assert_eq!(payload["v"], 1);
    }

    #[test]
    fn un_echec_du_transport_est_rendu_sans_texte() {
        let delivery = deliver_segment(&segment_line(), &origin(), true, false, |_, _, _| false)
            .expect("la décision reste livrable");
        assert!(!delivery.delivered);
        assert_eq!(delivery.text_chars, 21);
    }

    #[test]
    fn porte_fermee_ou_arret_reel_ne_livrent_rien() {
        let called = RefCell::new(0);
        for (allowed, stopped) in [(false, false), (true, true), (false, true)] {
            let delivery = deliver_segment(&segment_line(), &origin(), allowed, stopped, |_, _, _| {
                *called.borrow_mut() += 1;
                true
            });
            assert!(
                delivery.is_none(),
                "porte={allowed}, arrêt={stopped} ne doit rien livrer"
            );
        }
        assert_eq!(*called.borrow(), 0, "le transport ne doit jamais être invoqué");
    }

    #[test]
    fn texte_vide_autre_type_ligne_illisible_et_sans_session_sont_rejetes() {
        let cases = [
            r#"{"type":"segment","text":"   ","t0":0,"t1":1}"#.to_owned(),
            r#"{"type":"segment","text":"","t0":0,"t1":1}"#.to_owned(),
            r#"{"type":"ready"}"#.to_owned(),
            r#"{"type":"error","message":"boom"}"#.to_owned(),
            r#"{"type":"unknown"}"#.to_owned(),
            "pas du json".to_owned(),
        ];
        for line in cases {
            assert!(
                outgoing_segment(&line, &origin(), true, false).is_none(),
                "ligne acceptée à tort : {line}"
            );
        }
        // Identifiant de session absent : jamais de publication anonyme.
        for session in ["", "   "] {
            let origin = SegmentOrigin {
                voice_room: ROOM.into(),
                session_room: SESSION_ROOM.into(),
                session: session.into(),
            };
            assert!(outgoing_segment(&segment_line(), &origin, true, false).is_none());
        }
        // Salon de session absent : même refus. Le salon vocal seul ne suffit
        // jamais (destination = session_room uniquement).
        for room in [String::new(), "   ".into()] {
            let origin = SegmentOrigin {
                voice_room: ROOM.into(),
                session_room: room,
                session: SESSION.into(),
            };
            assert!(outgoing_segment(&segment_line(), &origin, true, false).is_none());
        }
        let origin = SegmentOrigin {
            voice_room: ROOM.into(),
            session_room: SESSION_ROOM.into(),
            session: SESSION.into(),
        };
        assert_ne!(origin.session_room, origin.voice_room);
    }

    #[test]
    fn le_texte_est_nettoye_mais_jamais_tronque() {
        let line = r#"{"type":"segment","text":"  Salut  ","t0":10,"t1":20}"#;
        let segment = outgoing_segment(line, &origin(), true, false).expect("segment");
        assert_eq!(segment.payload["text"], "Salut");
        assert_eq!(segment.text_chars, 5);
    }

    #[test]
    fn une_fin_nest_envoyee_que_pour_la_session_exacte_du_salon() {
        let live = LiveSession {
            id: SESSION.into(),
            start: 1_000,
        };
        let (room, event_type, payload) =
            end_session_request(ROOM, Some(ROOM), SESSION, Some(&live), 5_000)
                .expect("la session exacte est envoyable");
        assert_eq!(room, ROOM);
        assert_eq!(event_type, SESSION_EVENT_TYPE);
        assert_eq!(
            payload,
            json!({ "action": "end", "id": SESSION, "ts": 5_000, "v": 1 })
        );

        // Id périmé : la session courante porte un autre id.
        let other = LiveSession {
            id: "session-b".into(),
            start: 2_000,
        };
        assert!(end_session_request(ROOM, Some(ROOM), SESSION, Some(&other), 5_000).is_none());
        // Session terminée ou perdue : plus de session courante.
        assert!(end_session_request(ROOM, Some(ROOM), SESSION, None, 5_000).is_none());
        // Mauvais salon ou vocal quitté.
        assert!(
            end_session_request(ROOM, Some("!autre:sion.test"), SESSION, Some(&live), 5_000)
                .is_none()
        );
        assert!(end_session_request(ROOM, None, SESSION, Some(&live), 5_000).is_none());
        // Identifiant ou salon vide.
        assert!(end_session_request(ROOM, Some(ROOM), "  ", Some(&live), 5_000).is_none());
        assert!(end_session_request("", Some(""), SESSION, Some(&live), 5_000).is_none());
    }
}

#[cfg(test)]
mod participation_tests {
    use super::{
        LiveSession, SESSION_FRESHNESS_MS, SessionAction, SessionChange, SessionEvent, Sessions,
        engine_should_run, should_propose, start_is_current,
    };

    const NOW: i64 = 1_800_000_000_000;

    fn event(action: SessionAction, id: &str, ts: i64) -> SessionEvent {
        SessionEvent {
            action,
            id: id.into(),
            ts,
        }
    }

    fn live(id: &str, start: i64) -> LiveSession {
        LiveSession {
            id: id.into(),
            start,
        }
    }

    #[test]
    fn une_session_active_suffit_sans_pair_arme() {
        let session = live("aaa", NOW - 60_000);
        let room = "!session:sion.test";
        assert!(engine_should_run(true, Some(room), None));
        assert!(engine_should_run(true, None, Some(&session)));
        // Sans consentement local, même une session active ne lance rien.
        assert!(!engine_should_run(false, Some(room), Some(&session)));
        // Un start v2 seul, sans lien, n'autorise jamais le moteur.
        assert!(!engine_should_run(true, None, None));
        assert!(!engine_should_run(true, Some("   "), None));
    }

    #[test]
    fn sans_session_un_pair_arme_propose_mais_ne_demarre_pas() {
        // Le moteur n'a aucune session à transcrire : il ne tourne pas.
        assert!(!engine_should_run(true, None, None));
        // En revanche, le pair armé justifie une proposition unique.
        assert!(should_propose(true, None, false, 1, false, false));
        assert!(!should_propose(true, None, false, 0, false, false));
        assert!(!should_propose(true, None, false, 1, true, false));
        assert!(!should_propose(false, None, false, 1, false, false));
        assert!(!should_propose(true, Some(&live("aaa", NOW)), false, 1, false, false));
        // Une session v2 liée coupe toute nouvelle proposition.
        assert!(!should_propose(true, None, true, 1, false, false));
        // Un start de pair déjà actif : on attend son lien, pas de doublon.
        assert!(!should_propose(true, None, false, 1, false, true));
    }

    #[test]
    fn le_start_le_plus_ancien_gagne_et_lid_departage() {
        let mut sessions = Sessions::default();
        assert_eq!(
            sessions.absorb(&event(SessionAction::Start, "bbb", NOW - 1_000), NOW),
            SessionChange::Started
        );
        // Plus récent : ignoré.
        assert_eq!(
            sessions.absorb(&event(SessionAction::Start, "zzz", NOW - 500), NOW),
            SessionChange::Ignored
        );
        assert_eq!(sessions.current_id().as_deref(), Some("bbb"));
        // Plus ancien : remplace.
        assert_eq!(
            sessions.absorb(&event(SessionAction::Start, "aaa", NOW - 5_000), NOW),
            SessionChange::Started
        );
        assert_eq!(sessions.current_id().as_deref(), Some("aaa"));

        let mut tie = Sessions::default();
        assert_eq!(
            tie.absorb(&event(SessionAction::Start, "bbb", NOW - 1_000), NOW),
            SessionChange::Started
        );
        assert_eq!(
            tie.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW),
            SessionChange::Started
        );
        assert_eq!(tie.current_id().as_deref(), Some("aaa"));
        // Le même start, rejoué, ne change rien.
        assert_eq!(
            tie.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW),
            SessionChange::Ignored
        );
    }

    #[test]
    fn un_start_perime_ou_deja_termine_ne_ressuscite_pas() {
        let mut sessions = Sessions::default();
        assert_eq!(
            sessions.absorb(
                &event(SessionAction::Start, "old", NOW - SESSION_FRESHNESS_MS - 1),
                NOW
            ),
            SessionChange::Ignored
        );
        assert!(sessions.current().is_none());

        // Borne inclusive : exactement 12 h est encore frais (Tauri compare
        // avec `>`), une milliseconde de plus ne l'est plus.
        let mut boundary = Sessions::default();
        assert_eq!(
            boundary.absorb(
                &event(SessionAction::Start, "edge", NOW - SESSION_FRESHNESS_MS),
                NOW
            ),
            SessionChange::Started
        );

        assert_eq!(
            sessions.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW),
            SessionChange::Started
        );
        assert_eq!(
            sessions.absorb(&event(SessionAction::End, "aaa", NOW - 500), NOW),
            SessionChange::Ended
        );
        assert!(sessions.current().is_none());
        // Écho tardif ou historique : jamais de résurrection.
        assert_eq!(
            sessions.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW),
            SessionChange::Ignored
        );
        assert!(sessions.current().is_none());
    }

    #[test]
    fn un_end_pour_une_autre_session_ne_touche_pas_la_courante() {
        let mut sessions = Sessions::default();
        sessions.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW);
        assert_eq!(
            sessions.absorb(&event(SessionAction::End, "autre", NOW - 500), NOW),
            SessionChange::Ignored
        );
        assert_eq!(sessions.current_id().as_deref(), Some("aaa"));
    }

    #[test]
    fn le_changement_de_salon_efface_session_et_ids_termines() {
        let mut sessions = Sessions::default();
        sessions.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW);
        sessions.absorb(&event(SessionAction::End, "aaa", NOW - 500), NOW);
        sessions.absorb(&event(SessionAction::Start, "bbb", NOW - 400), NOW);
        sessions.clear();
        assert!(sessions.current().is_none());
        // Après clear, un start frais est de nouveau adoptable.
        assert_eq!(
            sessions.absorb(&event(SessionAction::Start, "aaa", NOW - 1_000), NOW),
            SessionChange::Started
        );
    }

    #[test]
    fn un_demarrage_devenu_perime_est_abandonne_avant_installation() {
        // Toutes les conditions du démarrage sont encore vraies.
        assert!(start_is_current(
            true,
            "!vocal:sion.test",
            Some("!vocal:sion.test"),
            "session-a",
            Some("session-a"),
            7,
            7
        ));
        // Désarmement pendant le chargement du modèle.
        assert!(!start_is_current(
            false,
            "!vocal:sion.test",
            Some("!vocal:sion.test"),
            "session-a",
            Some("session-a"),
            7,
            7
        ));
        // Changement de salon.
        assert!(!start_is_current(
            true,
            "!vocal:sion.test",
            Some("!autre:sion.test"),
            "session-a",
            Some("session-a"),
            7,
            7
        ));
        // Session terminée ou remplacée.
        assert!(!start_is_current(
            true,
            "!vocal:sion.test",
            Some("!vocal:sion.test"),
            "session-a",
            None,
            7,
            7
        ));
        assert!(!start_is_current(
            true,
            "!vocal:sion.test",
            Some("!vocal:sion.test"),
            "session-a",
            Some("session-b"),
            7,
            7
        ));
        // Nouvelle génération (départ, reconnexion, changement de compte).
        assert!(!start_is_current(
            true,
            "!vocal:sion.test",
            Some("!vocal:sion.test"),
            "session-a",
            Some("session-a"),
            7,
            8
        ));
    }
}

#[cfg(test)]
mod election_tests {
    use super::{
        ElectionDecision, LinkedSession, RecoveredLink, SESSION_FRESHNESS_MS, SegmentOrigin,
        V2Action, V2Change, V2Marker, V2Sessions, dead_transcript_link, deliver_segment,
        election_decision, end_v2_requests, engine_should_run, last_member_should_end_session,
        legacy_session_allowed, recovered_link_decision, v2_end_payload, v2_link_payload,
        v2_start_payload,
    };
    use serde_json::json;

    const VOICE: &str = "!vocal:sion.test";
    const SESSION_ROOM: &str = "!session:sion.test";

    fn marker(action: V2Action, id: &str, room: Option<&str>) -> V2Marker {
        V2Marker {
            action,
            id: id.into(),
            room: room.map(str::to_owned),
            parent: room.map(|_| VOICE.to_owned()),
            ts: 0,
            reason: None,
        }
    }

    fn start(id: &str) -> V2Marker {
        marker(V2Action::Start, id, None)
    }

    fn link(id: &str) -> V2Marker {
        marker(V2Action::Link, id, Some(SESSION_ROOM))
    }

    fn end(id: &str) -> V2Marker {
        marker(V2Action::End, id, None)
    }

    fn order(ts: i64, event_id: &str) -> (i64, String) {
        (ts, event_id.into())
    }

    /// Horloge du PC en retard : notre start local (`~a`, 900) précède le
    /// start serveur d'un pair (1000) alors que le serveur a reçu le nôtre
    /// après (1100). L'écho doit remplacer l'ordre local, sinon nous créons
    /// pendant que le pair crée aussi.
    #[test]
    fn l_echo_serveur_remplace_l_ordre_local_d_un_start() {
        let mut v2 = V2Sessions::default();
        v2.absorb(&start("a"), order(900, "~a"));
        v2.absorb(&start("b"), order(1000, "$b"));
        assert_eq!(election_decision(&v2, "a"), ElectionDecision::Create, "intérim local");
        assert_eq!(v2.absorb(&start("a"), order(1100, "$a")), V2Change::Start);
        assert_eq!(election_decision(&v2, "a"), ElectionDecision::Wait);
        assert_eq!(election_decision(&v2, "b"), ElectionDecision::Create);
    }

    /// Deux salons créés : notre lien local (horloge en retard) masquait le
    /// lien du pair arrivé avant notre écho. L'écho serveur doit faire
    /// basculer vers le lien le plus ancien côté serveur, comme chez le pair,
    /// sinon chacun publie ses segments dans un salon différent.
    #[test]
    fn deux_liens_concurrents_convergent_sur_l_ordre_serveur() {
        let other = "!autre:sion.test";
        let mut v2 = V2Sessions::default();
        assert_eq!(v2.absorb(&link("a"), order(950, "$local-link-a")), V2Change::Linked);
        let foreign = V2Marker { room: Some(other.into()), ..link("b") };
        assert_eq!(v2.absorb(&foreign, order(1000, "$lb")), V2Change::Ignored, "intérim local");
        assert_eq!(v2.absorb(&link("a"), order(1010, "$la")), V2Change::Linked);
        let linked = v2.link().unwrap();
        assert_eq!((linked.id.as_str(), linked.room.as_str()), ("b", other));

        // Notre lien était vraiment le premier : l'écho le confirme sans bascule.
        let mut v2 = V2Sessions::default();
        v2.absorb(&link("a"), order(950, "$local-link-a"));
        v2.absorb(&foreign, order(1000, "$lb"));
        assert_eq!(v2.absorb(&link("a"), order(990, "$la")), V2Change::Ignored);
        assert_eq!(v2.link().map(|link| link.id.as_str()), Some("a"));

        // La fin du lien autoritaire ne promeut pas un perdant.
        assert_eq!(v2.absorb(&end("a"), order(2000, "$ea")), V2Change::Ended);
        assert!(v2.link().is_none());
        assert_eq!(v2.absorb(&link("c"), order(3000, "$lc")), V2Change::Linked);
    }

    #[test]
    fn deux_starts_concurrents_le_plus_ancien_gagne_et_le_perdant_ne_cree_pas() {
        let mut v2 = V2Sessions::default();
        // `ancien` arrive après dans le désordre : l'ordre serveur tranche.
        assert_eq!(v2.absorb(&start("recent"), order(200, "$b")), V2Change::Start);
        assert_eq!(v2.absorb(&start("ancien"), order(100, "$a")), V2Change::Start);
        assert_eq!(v2.oldest_start().map(|(id, _)| id), Some("ancien"));
        assert_eq!(election_decision(&v2, "ancien"), ElectionDecision::Create);
        assert_eq!(election_decision(&v2, "recent"), ElectionDecision::Wait);

        // Le gagnant publie son lien : le perdant ne crée pas, il termine son
        // propre id en `superseded`.
        assert_eq!(v2.absorb(&link("ancien"), order(300, "$c")), V2Change::Linked);
        assert_eq!(election_decision(&v2, "recent"), ElectionDecision::Superseded);
        assert_eq!(
            v2_end_payload("recent", None, "superseded", 400),
            json!({ "action": "end", "id": "recent", "reason": "superseded", "ts": 400, "v": 1 })
        );
        assert_eq!(v2.link().map(|link| link.id.as_str()), Some("ancien"));
    }

    #[test]
    fn le_link_est_autoritaire_sur_un_start_non_lie() {
        let mut v2 = V2Sessions::default();
        v2.absorb(&start("non-lie"), order(100, "$a"));
        assert_eq!(election_decision(&v2, "non-lie"), ElectionDecision::Create);
        // Le premier link, même d'un id sans start vu, devient la session.
        assert_eq!(v2.absorb(&link("lie"), order(500, "$b")), V2Change::Linked);
        assert_eq!(v2.link().map(|link| link.id.as_str()), Some("lie"));
        assert_eq!(election_decision(&v2, "non-lie"), ElectionDecision::Superseded);
        // Un start d'id non lié est ignoré dès qu'un link existe.
        assert_eq!(v2.absorb(&start("tardif"), order(600, "$c")), V2Change::Ignored);
        assert!(!v2.is_oldest("tardif"));
        // Un second link arrivé plus tard ne remplace pas le premier.
        let mut autre = link("autre");
        autre.room = Some("!autre-session:sion.test".into());
        assert_eq!(v2.absorb(&autre, order(700, "$d")), V2Change::Ignored);
        assert_eq!(v2.link().map(|link| link.room.as_str()), Some(SESSION_ROOM));
    }

    #[test]
    fn le_moteur_ne_demarre_qu_apres_le_lien() {
        let mut v2 = V2Sessions::default();
        v2.absorb(&start("s1"), order(100, "$a"));
        // Un start v2 seul ne suffit pas : aucune destination de segment.
        assert!(!engine_should_run(true, v2.link().map(|link| link.room.as_str()), None));
        v2.absorb(&link("s1"), order(200, "$b"));
        assert!(engine_should_run(true, v2.link().map(|link| link.room.as_str()), None));
        assert_eq!(v2.link().map(|link| link.room.as_str()), Some(SESSION_ROOM));
    }

    #[test]
    fn un_end_v2_arrete_la_session() {
        let mut v2 = V2Sessions::default();
        v2.absorb(&link("s1"), order(100, "$a"));
        assert_eq!(v2.absorb(&end("s1"), order(200, "$b")), V2Change::Ended);
        assert!(v2.link().is_none());
        assert!(!engine_should_run(true, v2.link().map(|link| link.room.as_str()), None));
        // Ni résurrection par start, ni lien tardif.
        assert_eq!(v2.absorb(&start("s1"), order(300, "$c")), V2Change::Ignored);
        assert_eq!(v2.absorb(&link("s1"), order(400, "$d")), V2Change::Ignored);
    }

    #[test]
    fn un_start_v1_est_ignore_quand_v2_est_lie() {
        let mut v2 = V2Sessions::default();
        assert!(legacy_session_allowed(&v2));
        v2.absorb(&link("s1"), order(100, "$a"));
        assert!(!legacy_session_allowed(&v2));
    }

    #[test]
    fn un_segment_ne_part_jamais_dans_le_salon_vocal() {
        let origin = SegmentOrigin {
            voice_room: VOICE.into(),
            session_room: SESSION_ROOM.into(),
            session: "s1".into(),
        };
        let sent = std::cell::RefCell::new(Vec::new());
        let delivery = deliver_segment(
            r#"{"type":"segment","text":"Bonjour","t0":10,"t1":20}"#,
            &origin,
            true,
            false,
            |room, event_type, payload| {
                sent.borrow_mut()
                    .push((room.to_owned(), event_type.to_owned(), payload));
                true
            },
        )
        .expect("segment livrable");
        assert!(delivery.delivered);
        let sent = sent.borrow();
        assert_eq!(sent.len(), 1);
        let (room, event_type, payload) = &sent[0];
        assert_eq!(room, SESSION_ROOM);
        assert_ne!(room, VOICE);
        assert_eq!(*event_type, "com.sion.transcript");
        assert_eq!(
            *payload,
            json!({ "text": "Bonjour", "t0": 10, "t1": 20, "session": "s1", "v": 1 })
        );
    }

    #[test]
    fn la_fin_v2_ecrit_dans_le_vocal_et_dans_le_salon_de_session() {
        let link = LinkedSession {
            id: "s1".into(),
            room: SESSION_ROOM.into(),
            parent: VOICE.into(),
            order: (100, "$a".into()),
        };
        let requetes = end_v2_requests(VOICE, Some(VOICE), "s1", Some(&link), true, 5_000)
            .expect("fin envoyable");
        assert_eq!(requetes.len(), 2);
        assert_eq!(requetes[0].0, VOICE);
        assert_eq!(requetes[0].1, "com.sion.transcript.session.v2");
        assert_eq!(
            requetes[0].2,
            json!({
                "action": "end", "id": "s1", "room": SESSION_ROOM,
                "reason": "call_ended", "ts": 5_000, "v": 1
            })
        );
        assert_eq!(requetes[1].0, SESSION_ROOM);
        assert_eq!(requetes[1].1, "com.sion.transcript.session");
        assert_eq!(
            requetes[1].2,
            json!({ "action": "end", "id": "s1", "ts": 5_000, "v": 1 })
        );
        // Pas membre du salon de session : seul le marqueur vocal part.
        let sans_adhesion = end_v2_requests(VOICE, Some(VOICE), "s1", Some(&link), false, 5_000)
            .expect("fin envoyable sans adhésion");
        assert_eq!(sans_adhesion.len(), 1);
        assert_eq!(sans_adhesion[0].0, VOICE);
        assert_eq!(sans_adhesion[0].1, "com.sion.transcript.session.v2");
        // Mauvaise session, mauvais vocal ou lien absent : rien n'est envoyé.
        assert!(end_v2_requests(VOICE, Some(VOICE), "autre", Some(&link), true, 1).is_none());
        assert!(end_v2_requests(VOICE, Some("!autre:hs"), "s1", Some(&link), true, 1).is_none());
        assert!(end_v2_requests(VOICE, Some(VOICE), "s1", None, true, 1).is_none());
    }

    #[test]
    fn un_salon_de_session_deja_utilise_nest_jamais_abandonne() {
        use super::should_abandon_created;
        // Perdant jamais lié : abandon légitime.
        assert!(should_abandon_created("perdant", "gagnant", false, false));
        // Notre salon a déjà été le lien autoritaire : historique, on garde.
        assert!(!should_abandon_created("lie", "plus-ancien", false, true));
        // Session terminée : plus rien à abandonner.
        assert!(!should_abandon_created("finie", "autre", true, false));
        // Le lien gagnant est le nôtre : rien à faire.
        assert!(!should_abandon_created("nous", "nous", false, false));
    }

    #[test]
    fn la_fin_desarme_une_seule_fois() {
        use super::end_requires_disarm;
        // Armé ou en attente : la fin doit publier le désarmement.
        assert!(end_requires_disarm(true, false, false));
        assert!(end_requires_disarm(false, true, false));
        assert!(end_requires_disarm(false, false, true));
        // État déjà retombé (écho tardif) : rien à rejouer.
        assert!(!end_requires_disarm(false, false, false));
    }

    #[test]
    fn un_start_de_pair_actif_bloque_une_seconde_proposition() {
        let mut v2 = V2Sessions::default();
        assert!(!v2.has_foreign_start(None));
        v2.absorb(&start("pair"), order(100, "$a"));
        assert!(v2.has_foreign_start(None));
        assert!(v2.has_foreign_start(Some("nous")));
        assert!(!v2.has_foreign_start(Some("pair")));
        // Une fois le pair terminé, plus aucun start actif.
        v2.absorb(&end("pair"), order(200, "$b"));
        assert!(!v2.has_foreign_start(None));
    }

    #[test]
    fn un_lien_vide_les_starts_et_la_fin_libere_la_proposition() {
        let mut v2 = V2Sessions::default();
        v2.absorb(&start("a"), order(100, "$a"));
        v2.absorb(&start("b"), order(200, "$b"));
        assert!(v2.has_foreign_start(Some("b")));
        // `a` gagne et publie son lien : le start du perdant `b` (jamais
        // terminé) ne doit pas rester et bloquer le prochain démarrage.
        assert_eq!(v2.absorb(&link("a"), order(300, "$c")), V2Change::Linked);
        assert_eq!(v2.oldest_start(), None);
        assert!(!v2.has_foreign_start(Some("b")));
        // Fin de la session : plus rien ne bloque une nouvelle proposition.
        assert_eq!(v2.absorb(&end("a"), order(400, "$d")), V2Change::Ended);
        assert!(!v2.has_foreign_start(None));
        // Le perdant peut redémarrer (son start n'a jamais été terminé).
        assert_eq!(v2.absorb(&start("b"), order(500, "$e")), V2Change::Start);
        assert_eq!(election_decision(&v2, "b"), ElectionDecision::Create);
    }

    #[test]
    fn un_start_perime_ne_bloque_ni_la_proposition_ni_l_election() {
        let now = 1_000_000;
        let mut v2 = V2Sessions::default();
        // Résidu de crash d'il y a 3 min : plus « actif ».
        v2.absorb(&start("vieux"), order(now - 180_000, "$a"));
        v2.absorb(&start("nous"), order(now - 1_000, "$b"));
        v2.prune_stale_starts(now);
        assert!(!v2.has_foreign_start(Some("nous")));
        assert_eq!(election_decision(&v2, "nous"), ElectionDecision::Create);
    }

    #[test]
    fn un_start_de_trente_secondes_bloque_toujours() {
        let now = 1_000_000;
        let mut v2 = V2Sessions::default();
        v2.absorb(&start("pair"), order(now - 30_000, "$a"));
        v2.absorb(&start("nous"), order(now - 1_000, "$b"));
        v2.prune_stale_starts(now);
        assert!(v2.has_foreign_start(Some("nous")));
        assert_eq!(election_decision(&v2, "nous"), ElectionDecision::Wait);
    }

    #[test]
    fn le_lien_v2_devient_le_start_affiche_par_la_banniere() {
        use sion_matrix::EvenementSion;
        let event = |action: &str| EvenementSion {
            salon: VOICE.into(),
            event_id: format!("$v2-{action}"),
            type_: "com.sion.transcript.session.v2".into(),
            sender: "@camille:sion.test".into(),
            ts: 100,
            content: json!({
                "action": action, "id": "s1", "room": SESSION_ROOM,
                "parent": VOICE, "ts": 100, "v": 1
            }),
        };
        let start = super::marker_as_session_event(&event("link")).expect("projection");
        assert_eq!(start.type_, "com.sion.transcript.session");
        assert_eq!(start.content["action"], "start");
        assert_eq!(start.content["id"], "s1");
        assert_eq!(start.content["com.sion.transcript.room"], SESSION_ROOM);
        let end = super::marker_as_session_event(&event("end")).expect("projection fin");
        assert_eq!(end.content["action"], "end");
        // Un start v2 seul n'affiche rien : le lien reste autoritaire.
        assert!(super::marker_as_session_event(&event("start")).is_none());
    }

    #[test]
    fn les_payloads_v2_sont_content_free() {
        assert_eq!(
            v2_start_payload("s1", 7),
            json!({ "action": "start", "id": "s1", "ts": 7, "v": 1 })
        );
        assert_eq!(
            v2_link_payload("s1", SESSION_ROOM, VOICE, 8),
            json!({
                "action": "link", "id": "s1", "room": SESSION_ROOM,
                "parent": VOICE, "ts": 8, "v": 1
            })
        );
    }

    #[test]
    fn un_lien_d_historique_n_est_repris_que_s_il_est_vivant() {
        let now = 1_800_000_000_000;
        // Un pair encore armé couvre la session : on la rejoint.
        assert_eq!(
            recovered_link_decision(now - 60_000, now, true, false),
            RecoveredLink::Adopt
        );
        // Plus personne d'armé : la session a survécu à la fin de l'appel.
        assert_eq!(
            recovered_link_decision(now - 60_000, now, false, false),
            RecoveredLink::EndStale
        );
        // La fenêtre de l'UI (12 h) vaut aussi pour le moteur, même avec un
        // pair armé : c'est un résidu de la veille.
        assert_eq!(
            recovered_link_decision(now - SESSION_FRESHNESS_MS - 1, now, true, false),
            RecoveredLink::EndStale
        );
        // Vu en direct pendant l'appel : jamais un résidu, quelle que soit
        // son ancienneté.
        assert_eq!(
            recovered_link_decision(now - SESSION_FRESHNESS_MS - 1, now, false, true),
            RecoveredLink::Adopt
        );
    }

    #[test]
    fn un_lien_sans_aucun_membre_apres_le_bareme_est_mort() {
        // Barème épuisé, lien toujours courant, aucun membre : mort.
        assert!(dead_transcript_link(true, true, false, 0));
        // Nous sommes membre : la session vit, ce n'est pas un résidu.
        assert!(!dead_transcript_link(true, true, true, 0));
        // Un autre membre joint peut encore inviter.
        assert!(!dead_transcript_link(true, true, false, 1));
        // Plus en attente ou lien remplacé : rien à terminer.
        assert!(!dead_transcript_link(false, true, false, 0));
        assert!(!dead_transcript_link(true, false, false, 0));
    }

    #[test]
    fn retirer_ma_participation_termine_le_lien_si_je_suis_le_dernier() {
        // Dernier membre joint de la session encore liée au vocal : end.
        assert!(last_member_should_end_session(
            Some("s1"),
            Some(SESSION_ROOM),
            "s1",
            SESSION_ROOM,
            0
        ));
        // Un autre membre reste : on ne termine pas sa session.
        assert!(!last_member_should_end_session(
            Some("s1"),
            Some(SESSION_ROOM),
            "s1",
            SESSION_ROOM,
            2
        ));
        // La session n'est plus le lien courant : rien à publier.
        assert!(!last_member_should_end_session(
            Some("autre"),
            Some(SESSION_ROOM),
            "s1",
            SESSION_ROOM,
            0
        ));
        assert!(!last_member_should_end_session(
            None,
            None,
            "s1",
            SESSION_ROOM,
            0
        ));
    }
}

#[cfg(test)]
mod publish_tests {
    use super::{SegmentOrigin, spawn_reader};
    use crate::backend::Event;
    use crate::sync_ext::LockExt;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    fn origin() -> SegmentOrigin {
        SegmentOrigin {
            voice_room: "!vocal:sion.test".into(),
            session_room: "!session:sion.test".into(),
            session: "session".into(),
        }
    }

    fn segment(index: usize) -> String {
        format!(r#"{{"type":"segment","text":"phrase {index}","t0":{index},"t1":{}}}"#, index + 1)
    }

    fn wait_until(deadline: Duration, done: impl Fn() -> bool) {
        let until = Instant::now() + deadline;
        while Instant::now() < until && !done() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Le moteur diffuse comme `broadcast_json` : canal de 32 lignes et
    /// abonné retiré dès qu'un envoi trouve le canal plein. Un Matrix lent ne
    /// doit plus faire décrocher le lecteur ni perdre de segment.
    #[test]
    fn a_slow_transport_never_gets_the_reader_evicted() {
        let (engine, receiver) = std::sync::mpsc::sync_channel::<String>(32);
        let sent = Arc::new(Mutex::new(Vec::<String>::new()));
        let capture = sent.clone();
        let stopped = Arc::new(AtomicBool::new(false));
        let reader = spawn_reader(
            receiver,
            origin(),
            async_channel::unbounded().0,
            Arc::new(AtomicBool::new(true)),
            stopped.clone(),
            Box::new(move |_, _, payload| {
                std::thread::sleep(Duration::from_millis(5));
                capture.lock_or_recover().push(payload["text"].as_str().unwrap().to_owned());
                true
            }),
        )
        .unwrap();
        for index in 0..200 {
            if engine.try_send(segment(index)).is_err() {
                panic!("segment {index}: canal plein, le moteur aurait retiré le lecteur");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        wait_until(Duration::from_secs(10), || sent.lock_or_recover().len() == 200);
        stopped.store(true, Ordering::Release);
        reader.join().unwrap();
        let sent = sent.lock_or_recover();
        let expected: Vec<String> = (0..200).map(|index| format!("phrase {index}")).collect();
        assert_eq!(*sent, expected, "tous les segments, dans l'ordre");
    }

    #[test]
    fn a_refused_send_is_retried_before_being_reported() {
        let (engine, receiver) = std::sync::mpsc::sync_channel::<String>(32);
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let (events, failures) = async_channel::unbounded();
        let stopped = Arc::new(AtomicBool::new(false));
        let reader = spawn_reader(
            receiver,
            origin(),
            events,
            Arc::new(AtomicBool::new(true)),
            stopped.clone(),
            // Refus transitoire : le deuxième envoi passe.
            Box::new(move |_, _, _| counter.fetch_add(1, Ordering::AcqRel) >= 1),
        )
        .unwrap();
        engine.send(segment(0)).unwrap();
        wait_until(Duration::from_secs(5), || calls.load(Ordering::Acquire) >= 2);
        stopped.store(true, Ordering::Release);
        reader.join().unwrap();
        assert_eq!(calls.load(Ordering::Acquire), 2);
        assert!(
            !std::iter::from_fn(|| failures.try_recv().ok())
                .any(|event| matches!(event, Event::Failed { .. })),
            "un envoi rattrapé n'affiche aucune erreur"
        );
    }

    #[test]
    fn a_closed_gate_drops_segments_without_calling_the_transport() {
        let (engine, receiver) = std::sync::mpsc::sync_channel::<String>(32);
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let stopped = Arc::new(AtomicBool::new(false));
        let reader = spawn_reader(
            receiver,
            origin(),
            async_channel::unbounded().0,
            Arc::new(AtomicBool::new(false)),
            stopped.clone(),
            Box::new(move |_, _, _| {
                counter.fetch_add(1, Ordering::AcqRel);
                true
            }),
        )
        .unwrap();
        engine.send(segment(0)).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        stopped.store(true, Ordering::Release);
        reader.join().unwrap();
        assert_eq!(calls.load(Ordering::Acquire), 0);
    }
}

#[cfg(test)]
mod engine_route_tests {
    use super::{SEGMENT_EVENT_TYPE, SegmentOrigin, spawn_reader};
    use crate::sync_ext::LockExt;
    use serde_json::Value;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// Ancien ordre de production : abonnement pris **avant** le démarrage.
    /// Le start vide `OUTPUT.senders`, le récepteur est déconnecté. La route
    /// directe, elle, rend un récepteur qui survit au redémarrage et reçoit
    /// le statut du moteur installé.
    #[test]
    fn direct_route_keeps_its_reader_across_a_restart() {
        // Modèle existant mais invalide : le worker échoue vite et diffuse un
        // statut `error`, sans charger un vrai GGUF.
        let bad = std::env::temp_dir().join(format!(
            "sion-gpui-asr-invalid-{}.gguf",
            std::process::id()
        ));
        std::fs::write(&bad, b"not a gguf").unwrap();
        let model = bad.to_string_lossy().into_owned();

        sion_asr::shutdown();

        // Rouge : l'abonnement d'avant démarrage est détruit par le stop.
        let old = sion_asr::subscribe_output();
        let port = sion_asr::start_engine(model.clone(), "fr".into()).expect("démarrage accepté");
        assert_ne!(port, 0);
        assert!(matches!(
            old.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));

        // Vert : la route directe de `Session::start` rend le récepteur du
        // moteur déjà installé.
        let (port, first) =
            sion_asr::start_native_with_output(model.clone(), "fr".into(), None)
                .expect("démarrage direct");
        assert_ne!(port, 0);
        let status = first
            .recv_timeout(Duration::from_secs(20))
            .expect("statut du moteur");
        assert!(status.contains("\"error\""), "statut inattendu: {status}");

        // Deux démarrages : le premier récepteur est déconnecté, le second
        // reçoit bien le statut du moteur qui vient d'être installé.
        let (_, second) =
            sion_asr::start_native_with_output(model, "fr".into(), None).expect("second démarrage");
        assert!(matches!(
            first.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
        let status = second
            .recv_timeout(Duration::from_secs(20))
            .expect("statut du second moteur");
        assert!(status.contains("\"error\""), "statut inattendu: {status}");

        sion_asr::shutdown();
        let _ = std::fs::remove_file(bad);
    }

    /// E2E réel : `SION_TEST_ASR_MODEL` = GGUF installé, `SION_TEST_ASR_PCM` =
    /// f32le mono 48 kHz. Le test passe par la route directe utilisée par
    /// `Session::start` (tap natif → Silero → Parakeet), puis par le lecteur
    /// partagé avec un transport factice au point `core.envoyer_evenement`.
    /// Ignoré par défaut : modèle lourd, audio synthétique fourni par le
    /// lanceur (`espeak-ng` + rééchantillonnage stdlib).
    #[test]
    #[ignore = "nécessite SION_TEST_ASR_MODEL et SION_TEST_ASR_PCM"]
    fn real_tap_and_parakeet_reach_the_fake_transport_through_the_reader() {
        let model = std::env::var("SION_TEST_ASR_MODEL").expect("SION_TEST_ASR_MODEL");
        let pcm_path = std::env::var("SION_TEST_ASR_PCM").expect("SION_TEST_ASR_PCM");
        let bytes = std::fs::read(&pcm_path).expect("lecture PCM");
        let samples: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        assert!(samples.len() > 48_000, "PCM trop court");
        let vad = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../src-tauri/resources/silero-vad-v6.2-F32.gguf");
        assert!(vad.is_file(), "VAD introuvable: {}", vad.display());

        sion_asr::shutdown();
        let (_port, receiver) =
            sion_asr::start_native_with_output(model, "fr".into(), Some(vad))
                .expect("démarrage direct");

        let stopped = Arc::new(AtomicBool::new(false));
        let publish = Arc::new(AtomicBool::new(false));
        let sent = Arc::new(Mutex::new(Vec::<(&'static str, String, Value)>::new()));
        let events = async_channel::unbounded().0;
        let capture = sent.clone();
        let reader = spawn_reader(
            receiver,
            SegmentOrigin {
                voice_room: "!vocal:sion.test".into(),
                session_room: "!session:sion.test".into(),
                session: "session-e2e".into(),
            },
            events,
            publish.clone(),
            stopped.clone(),
            Box::new(move |room, event_type, payload| {
                capture
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push((event_type, room.to_owned(), payload));
                true
            }),
        )
        .expect("lecteur");

        // Le démarrage direct a laissé la capture fermée : on rejoue la
        // revalidation (salon/session déjà figés ici) puis on ouvre la porte
        // de publication, exactement comme `voice.rs`.
        sion_asr::note_native_mic_enabled(true);
        publish.store(true, Ordering::Release);

        for frame in samples.chunks(480) {
            if frame.len() == 480 {
                let scaled: Vec<f32> = frame.iter().map(|s| s * 32768.0).collect();
                sion_native_audio::transcription_tap::forward(&scaled);
            }
            // Cadence réelle : le tap a un canal borné de 64 trames.
            std::thread::sleep(Duration::from_millis(10));
        }
        // Fin d'élocution : ferme le segment en cours (hangover simulé).
        sion_asr::note_native_mic_enabled(false);

        let deadline = Instant::now() + Duration::from_secs(120);
        while Instant::now() < deadline && sent.lock_or_recover().is_empty() {
            std::thread::sleep(Duration::from_millis(100));
        }
        stopped.store(true, Ordering::Release);
        let _ = reader.join();
        sion_asr::shutdown();

        let sent = sent.lock_or_recover();
        let (event_type, room, payload) = sent
            .first()
            .expect("aucun segment livré au transport par le lecteur réel");
        assert_eq!(*event_type, SEGMENT_EVENT_TYPE);
        assert_eq!(room, "!session:sion.test");
        assert_eq!(payload["session"], "session-e2e");
        assert_eq!(payload["v"], 1);
        let text = payload["text"].as_str().unwrap_or_default();
        assert!(!text.trim().is_empty(), "texte vide");
        assert!(payload["t0"].is_i64() && payload["t1"].is_i64());
        assert!(
            payload["t1"].as_i64().unwrap_or(0) > payload["t0"].as_i64().unwrap_or(0),
            "durée de segment invalide"
        );
    }
}

/// Contrat du lot 0 : constantes et parseurs purs des marqueurs v2.
#[cfg(test)]
mod contract_tests {
    use super::{
        JOIN_REQUEST_EVENT_TYPE, JoinRequest, V2Action, V2Marker, V2_MARKER_EVENT_TYPE,
        parse_join_request, parse_v2_marker,
    };
    use sion_matrix::EvenementSion;
    use serde_json::{Value, json};

    fn event(type_: &str, ts: i64, content: Value) -> EvenementSion {
        EvenementSion {
            salon: "!vocal:sion.test".into(),
            event_id: format!("$evt-{ts}"),
            type_: type_.into(),
            sender: "@alice:sion.test".into(),
            ts,
            content,
        }
    }

    #[test]
    fn les_trois_actions_v2_valides_sont_acceptees() {
        let start = parse_v2_marker(&event(
            V2_MARKER_EVENT_TYPE,
            10,
            json!({"action": "start", "id": "s1", "ts": 10, "v": 1}),
        ))
        .expect("start valide");
        assert_eq!(
            start,
            V2Marker {
                action: V2Action::Start,
                id: "s1".into(),
                room: None,
                parent: None,
                ts: 10,
                reason: None,
            }
        );
        let link = parse_v2_marker(&event(
            V2_MARKER_EVENT_TYPE,
            11,
            json!({"action": "link", "id": "s1", "room": "!session:hs", "parent": "!vocal:hs", "ts": 11, "v": 1}),
        ))
        .expect("link valide");
        assert_eq!(link.action, V2Action::Link);
        assert_eq!(link.room.as_deref(), Some("!session:hs"));
        assert_eq!(link.parent.as_deref(), Some("!vocal:hs"));
        let end = parse_v2_marker(&event(
            V2_MARKER_EVENT_TYPE,
            12,
            json!({"action": "end", "id": "s1", "room": "!session:hs", "reason": "superseded", "ts": 12, "v": 1}),
        ))
        .expect("end valide");
        assert_eq!(end.action, V2Action::End);
        assert_eq!(end.reason.as_deref(), Some("superseded"));
    }

    #[test]
    fn un_marqueur_v2_invalide_est_ignore() {
        let invalides = [
            // Version absente ou différente.
            json!({"action": "start", "id": "s1", "ts": 1}),
            json!({"action": "start", "id": "s1", "ts": 1, "v": 2}),
            // Action inconnue ou absente.
            json!({"action": "pause", "id": "s1", "ts": 1, "v": 1}),
            json!({"id": "s1", "ts": 1, "v": 1}),
            // Identifiant vide.
            json!({"action": "start", "id": "  ", "ts": 1, "v": 1}),
            // `link` sans salon, sans parent, ou les deux.
            json!({"action": "link", "id": "s1", "parent": "!vocal:hs", "ts": 1, "v": 1}),
            json!({"action": "link", "id": "s1", "room": "!session:hs", "ts": 1, "v": 1}),
            json!({"action": "link", "id": "s1", "ts": 1, "v": 1}),
        ];
        for contenu in invalides {
            assert!(
                parse_v2_marker(&event(V2_MARKER_EVENT_TYPE, 1, contenu.clone())).is_none(),
                "payload accepté à tort : {contenu}"
            );
        }
        // Le type v1 ne devient jamais un marqueur v2.
        assert!(
            parse_v2_marker(&event(
                super::SESSION_EVENT_TYPE,
                1,
                json!({"action": "start", "id": "s1", "ts": 1, "v": 1})
            ))
            .is_none()
        );
    }

    #[test]
    fn une_demande_de_join_exige_action_version_et_salon() {
        let valide = parse_join_request(&event(
            JOIN_REQUEST_EVENT_TYPE,
            20,
            json!({"action": "join", "id": "s1", "room": "!session:hs", "ts": 20, "v": 1}),
        ))
        .expect("demande valide");
        assert_eq!(
            valide,
            JoinRequest {
                id: "s1".into(),
                room: "!session:hs".into(),
                ts: 20,
            }
        );
        let invalides = [
            json!({"action": "leave", "id": "s1", "room": "!session:hs", "v": 1}),
            json!({"action": "join", "id": "s1", "room": "!session:hs"}),
            json!({"action": "join", "id": "", "room": "!session:hs", "v": 1}),
            json!({"action": "join", "id": "s1", "v": 1}),
        ];
        for contenu in invalides {
            assert!(
                parse_join_request(&event(JOIN_REQUEST_EVENT_TYPE, 20, contenu.clone())).is_none(),
                "payload accepté à tort : {contenu}"
            );
        }
    }
}

#[cfg(test)]
mod lot2_tests {
    use super::{
        AutoAcceptDecision, AutoAcceptRefusal, CONSENT_TTL_MS, InviteFacts, JOIN_REQUEST_BACKOFF_MS,
        LocalInviteState, LinkedSession, PendingConsent, PendingConsents, PostJoinDecision,
        PostJoinFacts, PostJoinRefusal, ResponderBook, auto_accept_decision, join_request_delay_ms,
        join_request_payload, post_join_decision, should_invite_requester,
    };
    use serde_json::json;

    const NOW: i64 = 1_800_000_000_000;
    const VOICE: &str = "!vocal:sion.test";
    const ROOM: &str = "!session:sion.test";
    const SESSION: &str = "session-a";

    fn link() -> LinkedSession {
        LinkedSession {
            id: SESSION.into(),
            room: ROOM.into(),
            parent: VOICE.into(),
            order: (1, "$link".into()),
        }
    }

    fn consent(now: i64) -> PendingConsent {
        PendingConsent::new(SESSION, ROOM, VOICE, now)
    }

    fn facts<'a>(session: &'a str, parent: &'a str) -> InviteFacts<'a> {
        InviteFacts {
            room_type: Some("com.sion.transcript"),
            custom_v: Some(1),
            custom_parent: Some(parent),
            custom_session: Some(session),
            encryption: Some("m.megolm.v1.aes-sha2"),
            join_rule: Some("invite"),
            inviter: Some("@camille:sion.test"),
            inviter_joined_voice: true,
            inviter_in_call: true,
        }
    }

    fn local<'a>(consent: Option<&'a PendingConsent>, linked: Option<&'a LinkedSession>) -> LocalInviteState<'a> {
        LocalInviteState {
            now: NOW,
            voice_room: Some(VOICE),
            linked_session: linked,
            session_ended: false,
            consent,
        }
    }

    #[test]
    fn une_invitation_valide_est_acceptee() {
        let pending = consent(NOW);
        let linked = link();
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Accept
        );
        // `join_rules` absent de l'état dépouillé reste acceptable.
        let mut sans_regle = facts(SESSION, VOICE);
        sans_regle.join_rule = None;
        assert_eq!(
            auto_accept_decision(&sans_regle, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Accept
        );
    }

    #[test]
    fn type_parent_session_terminee_et_chiffrement_sont_refuses() {
        let pending = consent(NOW);
        let linked = link();
        let mut mauvais_type = facts(SESSION, VOICE);
        mauvais_type.room_type = Some("m.space");
        assert_eq!(
            auto_accept_decision(&mauvais_type, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongType)
        );
        assert_eq!(
            auto_accept_decision(&facts(SESSION, "!autre:sion.test"), &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongParent)
        );
        assert_eq!(
            auto_accept_decision(&facts("session-b", VOICE), &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongSession)
        );
        let mut terminee = local(Some(&pending), Some(&linked));
        terminee.session_ended = true;
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &terminee),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::SessionEnded)
        );
        // La fin a déjà retiré le lien : le refus reste le même.
        let mut terminee_sans_lien = local(Some(&pending), None);
        terminee_sans_lien.session_ended = true;
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &terminee_sans_lien),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::SessionEnded)
        );
        let mut sans_chiffrement = facts(SESSION, VOICE);
        sans_chiffrement.encryption = None;
        assert_eq!(
            auto_accept_decision(&sans_chiffrement, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::MissingEncryption)
        );
        let mut mauvaise_regle = facts(SESSION, VOICE);
        mauvaise_regle.join_rule = Some("public");
        assert_eq!(
            auto_accept_decision(&mauvaise_regle, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::JoinRulesNotInvite)
        );
    }

    #[test]
    fn le_consentement_local_est_la_garde_de_consentement() {
        let linked = link();
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &local(None, Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::NoConsent)
        );
        let expire = PendingConsent {
            expires: NOW - 1,
            ..consent(NOW)
        };
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &local(Some(&expire), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::ConsentExpired)
        );
        // Un consentement pour un autre salon de session ne couvre rien.
        let autre = PendingConsent::new(SESSION, "!autre:sion.test", VOICE, NOW);
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &local(Some(&autre), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::WrongSession)
        );
        // Sans état vocal ou sans lien, on attend : l'invitation reste
        // réévaluable à l'entrée en appel.
        let sans_voix = LocalInviteState {
            voice_room: None,
            ..local(None, None)
        };
        assert_eq!(auto_accept_decision(&facts(SESSION, VOICE), &sans_voix), AutoAcceptDecision::Wait);
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &local(None, None)),
            AutoAcceptDecision::Wait
        );
    }

    #[test]
    fn linvitant_doit_etre_membre_du_vocal_et_present_dans_lappel() {
        let pending = consent(NOW);
        let linked = link();
        let mut absent_appel = facts(SESSION, VOICE);
        absent_appel.inviter_in_call = false;
        assert_eq!(
            auto_accept_decision(&absent_appel, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::InviterNotInCall)
        );
        let mut parti_vocal = facts(SESSION, VOICE);
        parti_vocal.inviter_joined_voice = false;
        assert_eq!(
            auto_accept_decision(&parti_vocal, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::InviterNotMember)
        );
        let mut sans_invitant = facts(SESSION, VOICE);
        sans_invitant.inviter = None;
        assert_eq!(
            auto_accept_decision(&sans_invitant, &local(Some(&pending), Some(&linked))),
            AutoAcceptDecision::Decline(AutoAcceptRefusal::MissingInviter)
        );
    }

    #[test]
    fn les_verifications_post_join_imposent_joined_invite_et_megolm() {
        let valide = PostJoinFacts {
            parent: Some(VOICE),
            session: Some(SESSION),
            expected_parent: VOICE,
            expected_session: SESSION,
            history_visibility: Some("joined"),
            join_rule: Some("invite"),
            encrypted: true,
        };
        assert_eq!(post_join_decision(&valide), PostJoinDecision::Keep);
        for (facts, motif) in [
            (PostJoinFacts { parent: Some("!autre:sion.test"), ..valide.clone() }, PostJoinRefusal::WrongParent),
            (PostJoinFacts { session: Some("session-b"), ..valide.clone() }, PostJoinRefusal::WrongSession),
            (PostJoinFacts { history_visibility: Some("shared"), ..valide.clone() }, PostJoinRefusal::HistoryNotJoined),
            (PostJoinFacts { history_visibility: None, ..valide.clone() }, PostJoinRefusal::HistoryNotJoined),
            (PostJoinFacts { join_rule: Some("public"), ..valide.clone() }, PostJoinRefusal::JoinRuleNotInvite),
            (PostJoinFacts { encrypted: false, ..valide.clone() }, PostJoinRefusal::NotEncrypted),
        ] {
            assert_eq!(post_join_decision(&facts), PostJoinDecision::LeaveAndForget(motif));
        }
    }

    #[test]
    fn le_repondant_deduit_et_ne_invite_quun_participant() {
        assert!(should_invite_requester(true, true, false, true, None, false));
        assert!(!should_invite_requester(false, true, false, true, None, false));
        assert!(!should_invite_requester(true, false, false, true, None, false));
        assert!(!should_invite_requester(true, true, true, true, None, false));
        assert!(!should_invite_requester(true, true, false, false, None, false));
        assert!(!should_invite_requester(true, true, false, true, Some("join"), false));
        assert!(!should_invite_requester(true, true, false, true, Some("invite"), false));
        assert!(!should_invite_requester(true, true, false, true, None, true));
        // Un « leave » n'empêche pas l'invitation.
        assert!(should_invite_requester(true, true, false, true, Some("leave"), false));

        let mut book = ResponderBook::default();
        assert!(book.begin(SESSION, "@lou:sion.test"));
        assert!(!book.begin(SESSION, "@lou:sion.test"));
        assert!(book.begin("session-b", "@lou:sion.test"));
        book.forget_session(SESSION);
        assert!(book.begin(SESSION, "@lou:sion.test"));
    }

    #[test]
    fn la_demande_est_reemise_selon_le_backoff_puis_attend_un_clic() {
        assert_eq!(JOIN_REQUEST_BACKOFF_MS, [5_000, 15_000, 45_000]);
        assert_eq!(join_request_delay_ms(0), Some(5_000));
        assert_eq!(join_request_delay_ms(1), Some(15_000));
        assert_eq!(join_request_delay_ms(2), Some(45_000));
        assert_eq!(join_request_delay_ms(3), None);
        assert_eq!(
            join_request_payload(SESSION, ROOM, 42),
            json!({"action": "join", "id": SESSION, "room": ROOM, "ts": 42, "v": 1})
        );
    }

    #[test]
    fn un_consentement_persiste_survit_a_un_redemarrage() {
        // Le fichier du profil est relu tel quel : une invitation arrivée
        // après le redémarrage est encore couverte (plan 3.4, critère 0).
        let pending = consent(NOW);
        let texte = serde_json::to_string(&pending).expect("consentement sérialisé");
        let relu: PendingConsent = serde_json::from_str(&texte).expect("consentement relu");
        assert_eq!(relu, pending);
        let linked = link();
        assert_eq!(
            auto_accept_decision(&facts(SESSION, VOICE), &local(Some(&relu), Some(&linked))),
            AutoAcceptDecision::Accept
        );
    }

    #[test]
    fn la_fin_dune_session_oublie_tous_ses_consentements() {
        let mut consents = PendingConsents::default();
        consents.remember(consent(NOW));
        consents.remember(PendingConsent::new("session-b", ROOM, VOICE, NOW));
        consents.forget_session(SESSION);
        assert!(consents.get(SESSION, ROOM, VOICE, NOW).is_none());
        assert_eq!(consents.len(), 1);
        assert!(consents.get("session-b", ROOM, VOICE, NOW).is_some());
    }

    #[test]
    fn un_consentement_expire_ou_remplace_ne_sapplique_plus() {
        let mut consents = PendingConsents::default();
        consents.remember(consent(NOW));
        assert!(consents.get(SESSION, ROOM, VOICE, NOW + 1).is_some());
        assert!(consents.get(SESSION, ROOM, VOICE, NOW + CONSENT_TTL_MS).is_none());
        assert!(consents.get(SESSION, ROOM, "!autre:sion.test", NOW).is_none());
        consents.remember(consent(NOW + 5));
        assert_eq!(consents.len(), 1);
        consents.forget(SESSION, ROOM);
        assert!(consents.is_empty());
    }
}
