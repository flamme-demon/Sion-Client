//! Native LiveKit transport. MatrixRTC owns membership and media keys;
//! libwebrtc owns capture/playout and the shared Sion RNNoise processor.
use crate::i18n::t;
use crate::sync_ext::LockExt;
use anyhow::{Context, Result};
use futures_util::StreamExt;
use gpui::RenderImage;
use livekit::{
    e2ee::{
        E2eeOptions, EncryptionType,
        key_provider::{KeyDerivationAlgorithm, KeyProvider, KeyProviderOptions},
    },
    options::TrackPublishOptions,
    prelude::*,
};
use livekit::webrtc::{
    desktop_capturer::{CaptureError, CaptureSource, DesktopCapturer},
    stats::{InboundRtpStats, RtcStats},
    video_source::native::NativeVideoSource,
};
use livekit::track::VideoQuality;
use serde_json::{Value, json};
use sion_matrix::{CoeurMatrix, Meme, Son};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use crate::screenshare_options::{
    ScreenShareConfig, camera_publish_options, fit_screenshare_dimensions, mic_publish_options,
    resolve_share_codec, screenshare_config, screenshare_publish_options_for,
};
use crate::video_budget::{
    FrameClass, PendingFrames, StreamInfo, SubscriptionCommand, VideoAdmission,
};
use crate::video_watchdog::StallAction;
use crate::{backend::Event, config::Preferences};

#[path = "voice_settings.rs"]
mod settings;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoiceSnapshot {
    pub room: Option<String>,
    pub connecting: bool,
    pub reconnecting: bool,
    /// Reprise automatique du salon perdu : `attempt == 0` avant le premier
    /// essai, puis le numéro du dernier essai programmé. `None` hors reprise.
    pub reprise: Option<RepriseVocale>,
    /// Session LiveKit réellement établie : `participants` fait foi pour la
    /// liste des occupants (il est rempli par `RoomEvent::Connected`).
    pub connected: bool,
    /// Identité LiveKit exacte de notre appareil (`@user:serveur:APPAREIL`),
    /// posée à la connexion et effacée à la déconnexion. Elle distingue la
    /// ligne locale de celle d'un autre appareil du même compte ; `None` hors
    /// session ou pendant une jonction, où la liste Matrix agrégée reste la
    /// seule source.
    pub local_identity: Option<String>,
    pub muted: bool,
    pub deafened: bool,
    pub sharing: bool,
    /// Capture d'écran en préparation : le sélecteur système peut durer, l'UI
    /// montre « démarrage… » et un second clic annule.
    pub share_starting: bool,
    /// Le son du partage était demandé mais sa piste n'a pas pu être publiée
    /// (plateforme sans capture système, piste refusée). L'en-tête affiche
    /// alors le badge « Sans son » de Tauri pendant le partage.
    pub share_audio_missing: bool,
    pub camera: bool,
    /// État identifiable de la tentative caméra : phase, périphérique, jeton
    /// de tentative et erreur. `camera` reste le seul indicateur « publiée ».
    /// Contrat JSON : `CameraStatus::json` (camelCase, même forme que Tauri).
    pub camera_state: crate::camera_state::CameraStatus,
    pub participants: Vec<String>,
    /// Participants dont le client a annoncé l'AFK (`sion-afk`), en identités
    /// LiveKit. Sert au badge et au silence des indicateurs de parole ; ne
    /// touche jamais à la vidéo ni aux pistes publiées.
    pub afk: Vec<String>,
    pub speakers: Vec<String>,
    pub local_speaking: bool,
    pub transcription_armed: bool,
    pub transcribing: bool,
    pub armed_peers: Vec<String>,
    /// Lien v2 actif du salon vocal courant et état de notre participation
    /// (plan 3.4 / 4.2) : sert à la bannière « En attente » et à l'heure de
    /// jonction. `None` hors session v2 liée.
    pub transcript_link: Option<crate::transcription::LinkedSession>,
    /// Sommes-nous membre (`join`) du salon de session lié ?
    pub transcript_member: bool,
    /// Demande de join publiée, en attente d'un participant.
    pub transcript_waiting: bool,
    /// Les trois réémissions sont épuisées : l'UI propose « Redemander ».
    pub transcript_wait_retry: bool,
    /// Heure locale de notre jonction au salon de session (plan 4.2.6).
    pub transcript_joined_at: Option<i64>,
    /// Badge « son en cours » de chaque participant, en identités LiveKit
    /// (suffixe d'appareil possible) : emoji du son Soundboard ou 🎬 d'un
    /// mème, et échéance monotone. Miroir de `playingSoundEmoji` /
    /// `badge_deadline_ms` de Tauri (`voice_native.rs`), vidé au changement
    /// de salon et à la déconnexion.
    pub sound_badges: Vec<SoundBadge>,
    /// Catalogue vidéo distant publié, y compris les flux suspendus par le
    /// budget d'images (`receiving == false`). Jamais l'aperçu privé ni un
    /// flux local ; un flux retiré ou une caméra muette n'y figure pas.
    pub video_streams: Vec<StreamInfo>,
}

/// Reprise vocale automatique exposée à l'UI (contrat stable).
#[derive(Clone, Debug, PartialEq)]
pub struct RepriseVocale {
    pub room: String,
    pub attempt: u32,
}

/// Un badge de lecture attaché à une identité LiveKit. L'échéance ne recule
/// jamais : un son tardif allonge le badge, il ne le raccourcit pas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundBadge {
    pub identity: String,
    pub emoji: String,
    pub until: Instant,
}

/// Repli quand la durée n'est pas connue (sonde en échec, métadonnée
/// absente) — `BADGE_DEFAULT_MS` de `voice_native.rs`.
const BADGE_DEFAULT_MS: u64 = 3_000;
/// Plafond de sécurité d'un badge, comme `BADGE_MAX_MS` côté Tauri.
const BADGE_MAX_MS: u64 = 60_000;
/// Un mème n'annonce jamais plus de dix secondes (`MEME_DUREE_MAX_MS`).
const MEME_BADGE_MAX_MS: u64 = 10_000;

/// Même normalisation que `sane_badge_ms` (Tauri) et
/// `resolveBadgeDurationMs` : 0 ou absente → 3 s, au-delà de 60 s → 60 s.
fn sane_badge_ms(raw: u64) -> u64 {
    if raw == 0 {
        BADGE_DEFAULT_MS
    } else {
        raw.min(BADGE_MAX_MS)
    }
}

/// Durée annoncée par un son : la mesure du PCM réellement mis en lecture
/// quand elle existe, sinon la métadonnée du board — puis normalisation
/// (`resolveBadgeDurationMs`). Un mème garde son propre plafond et n'emprunte
/// pas ce chemin.
fn announced_sound_badge_ms(measured: Option<u64>, metadata: u64) -> u64 {
    sane_badge_ms(match measured {
        Some(measured) if measured > 0 => measured,
        _ => metadata,
    })
}

/// Échéance proposée par un nouveau son, sans jamais raccourcir celle d'un
/// son encore en cours (Tauri : `badge_deadline_ms.max(now + duration)`).
fn badge_deadline(now: Instant, current: Option<Instant>, duration_ms: u64) -> Instant {
    let proposed = now + Duration::from_millis(sane_badge_ms(duration_ms));
    current.map_or(proposed, |current| current.max(proposed))
}

/// Pose ou prolonge le badge d'une identité. Rend vrai quand l'échéance a
/// bougé (ou que le badge est nouveau), c'est-à-dire quand une expiration
/// doit être réarmée. L'emoji suit le dernier son, comme `apply_soundboard_badge`.
fn apply_sound_badge(
    badges: &mut Vec<SoundBadge>,
    identity: &str,
    emoji: &str,
    duration_ms: u64,
    now: Instant,
) -> bool {
    if let Some(badge) = badges.iter_mut().find(|badge| badge.identity == identity) {
        let until = badge_deadline(now, Some(badge.until), duration_ms);
        let moved = until > badge.until;
        badge.until = until;
        badge.emoji = emoji.to_owned();
        moved
    } else {
        badges.push(SoundBadge {
            identity: identity.to_owned(),
            emoji: emoji.to_owned(),
            until: badge_deadline(now, None, duration_ms),
        });
        true
    }
}

/// Retire le badge d'une identité s'il est arrivé à échéance. Un minuteur
/// ancien qui se réveille après une prolongation ne retire donc rien.
fn expire_sound_badge(badges: &mut Vec<SoundBadge>, identity: &str, now: Instant) -> bool {
    let before = badges.len();
    badges.retain(|badge| !(badge.identity == identity && badge.until <= now));
    badges.len() != before
}

/// Nouvelle session ou fin d'appel : aucun badge ne survit au changement de
/// salon, quelle que soit l'échéance qui restait.
fn reset_sound_badges(state: &mut VoiceSnapshot) {
    state.sound_badges.clear();
}

/// Emoji du badge visible pour un user id Matrix. Une identité LiveKit peut
/// porter un suffixe d'appareil (`@u:serveur:APPAREIL`) : la comparaison se
/// fait sur l'id réduit. Deux appareils du même compte : le badge qui vit le
/// plus longtemps gagne, jamais un badge expiré.
fn badge_emoji_at<'a>(badges: &'a [SoundBadge], user_id: &str, now: Instant) -> Option<&'a str> {
    badges
        .iter()
        .filter(|badge| badge.until > now && matrix_user_id_of(&badge.identity) == user_id)
        .max_by_key(|badge| badge.until)
        .map(|badge| badge.emoji.as_str())
}

impl VoiceSnapshot {
    /// Emoji du son en cours pour ce participant, s'il est encore valide.
    pub fn sound_emoji(&self, user_id: &str) -> Option<&str> {
        badge_emoji_at(&self.sound_badges, user_id, Instant::now())
    }

    /// Emoji du son en cours pour l'identité LiveKit exacte d'une ligne
    /// d'appareil. Deux appareils du même compte ne portent jamais le badge
    /// l'un de l'autre ; `sound_emoji` reste la lecture agrégée hors appel.
    pub fn sound_emoji_exact(&self, identity: &str) -> Option<&str> {
        self.sound_badges
            .iter()
            .filter(|badge| badge.until > Instant::now() && badge.identity == identity)
            .max_by_key(|badge| badge.until)
            .map(|badge| badge.emoji.as_str())
    }
}

pub enum VoiceEvent {
    State(VoiceSnapshot),
    Frames,
    RemoveVideo(String),
    /// Flux distant toujours publié mais suspendu par le budget d'images :
    /// l'UI retire ses pixels (y compris PiP) et garde son entrée et son choix.
    /// `RemoveVideo` reste réservé à une fin réelle ou à une caméra muette.
    VideoSuspended(String),
    Devices(Value),
    /// Caméras disponibles (requête dédiée, sans dépendre de l'audio).
    CameraDevices(Vec<crate::camera::CameraDevice>),
    /// Configuration d'effets réellement appliquée par le moteur.
    CameraEffectsApplied {
        version: u64,
        settings: sion_camera_effects::Settings,
    },
    /// Échec de configuration : l'ancienne configuration reste active.
    CameraEffectsFailed {
        version: u64,
        error: String,
    },
    /// État de préparation du processeur d'effets (sonde de la modale).
    CameraEffectsStatus {
        ready: bool,
        error: Option<String>,
    },
    AudioLevel(f32),
    MutedSpeak,
    Error(String),
    Played { event: String, meme: bool },
    /// Fin de session publiée et acquittée : l'UI peut peindre l'état terminé
    /// sans attendre l'écho Matrix (lequel ne rejouera rien).
    TranscriptSessionEnded {
        room: String,
        session: String,
        ts: i64,
    },
    /// Témoin de départ qui n'a pas pu être publié : à garder localement pour
    /// que l'affichage cesse de montrer le fantôme.
    TemoinLocal(crate::call_witness::TemoinLocal),
    /// Éjecté du vocal par un modérateur : la session est quittée, l'UI
    /// garde un bandeau avec l'auteur, la raison et « Reconnecter ».
    Kicked {
        room: String,
        by: String,
        reason: Option<String>,
    },
    /// LiveKit revoit l'identité : le cache local n'a plus lieu d'être.
    TemoinOublie {
        salon: String,
        user_id: String,
        device_id: String,
    },
}

pub enum VoiceCommand {
    Join(String),
    /// Essai de reprise automatique : même chemin que `Join`, mais l'état
    /// muet/sourd d'avant la perte est réappliqué et l'échec ne remonte pas
    /// comme une erreur utilisateur.
    RepriseAttempt(String),
    /// Abandon explicite de la reprise (bouton) : ne quitte pas le salon.
    CancelReprise,
    Leave,
    ConnectionLost,
    Mute(bool),
    Deafen(bool),
    Share,
    /// Applique en cours de partage les réglages de la fenêtre d'options
    /// (« Appliquer ») : son sans relance, republication vidéo si la qualité,
    /// le codec, la résolution ou la cadence changent.
    ApplyShare,
    ShareFailed(uuid::Uuid),
    /// Aucune première image après le délai du sélecteur : message distinct
    /// de l'annulation, pour que l'utilisateur sache que le portail n'a pas
    /// répondu plutôt que d'avoir annulé.
    ShareTimedOut(uuid::Uuid),
    /// Première image reçue : le sélecteur d'écran a répondu, la piste vidéo
    /// peut être publiée (le portail Wayland ne l'ouvre qu'à ce moment-là).
    ShareFirstFrame(uuid::Uuid),
    Camera,
    /// Ouvre (ou remplace) un aperçu privé. `None` = périphérique mémorisé,
    /// puis premier disponible. Ne publie jamais.
    #[allow(dead_code)] // API de la modale d'aperçu (lot L2), testée par la machine pure.
    CameraPreview(Option<String>),
    /// Démarrage interne d'une tentative déjà réservée par `dispatch`
    /// (`attempt`/`session` alloués à l'intention). Ignoré si un arrêt ou un
    /// remplacement est survenu entre-temps.
    CameraPreviewStart {
        device: Option<String>,
        attempt: u64,
        session: u64,
    },
    /// Publication explicite de la tentative que l'UI a vue. Le couple
    /// `(attempt, session)` interdit de publier une capture remplacée.
    #[allow(dead_code)] // API de la modale d'aperçu (lot L2).
    CameraPublish { attempt: u64, session: u64 },
    /// Ferme la tentative. `attempt == 0` vise la tentative courante ; une
    /// valeur précise ne peut pas retirer une capture plus récente.
    #[allow(dead_code)] // API de la modale d'aperçu (lot L2).
    CameraStop { attempt: u64 },
    /// Liste dédiée des caméras, indépendante de l'énumération audio (dont
    /// l'échec ne doit pas masquer les caméras).
    CameraDevices,
    /// Applique des effets caméra, hors du fil GPUI, sous une version
    /// croissante : une réponse ou une commande périmée n'écrase jamais une
    /// version plus récente. Le succès seul met à jour la configuration
    /// mémorisée ; un échec laisse la précédente active.
    CameraEffects {
        version: u64,
        settings: sion_camera_effects::Settings,
    },
    /// Sonde l'état prêt/erreur du processeur d'effets.
    CameraEffectsStatus,
    CameraFailed(u64),
    Devices(Preferences),
    Enumerate,
    AudioSettings(bool),
    Sound(Son),
    Meme(Meme),
    /// Intention explicite de participation : salon visé, état voulu et
    /// réglages à appliquer. Deux commandes successives convergent sur le
    /// dernier état au lieu de s'annuler. Le salon est revérifié à
    /// l'exécution, jamais celui du rendu.
    TranscriptionArmed {
        room: String,
        armed: bool,
        preferences: Preferences,
    },
    Push(bool),
    TranscriptSession(sion_matrix::EvenementSion),
    /// Marqueur v2 (`com.sion.transcript.session.v2`) lu dans le salon vocal :
    /// élection, lien autoritaire et fin de la session de session.
    TranscriptMarkerV2(sion_matrix::EvenementSion),
    /// Fin de session demandée par l'UI : salon et id capturés au clic. Le
    /// service revérifie que la session est encore exactement la session
    /// active de ce salon avant de publier ; un échec ne termine rien ici.
    EndTranscriptSession {
        room: String,
        session: String,
    },
    /// Clic « Rejoindre » sur une session v2 liée dont on n'est pas membre :
    /// consentement local puis `com.sion.transcript.request` dans le vocal
    /// (lot 2, plan 4.3). N'arme jamais le micro.
    TranscriptJoinRequest {
        room: String,
        session: String,
    },
    /// Demande de join reçue d'un retardataire : un membre du salon de
    /// session présent dans l'appel peut l'inviter (plan 4.2.3).
    TranscriptJoinOffer(sion_matrix::EvenementSion),
    /// Réévalue les invitations de transcription en attente (entrée en
    /// appel, nouveau lien, synchro de la liste des salons).
    TranscriptInvitesReevaluate,
    ModerationEvent(sion_matrix::EvenementSion),
    ParticipantVolumes(Preferences),
    /// Nouveaux réglages de partage (qualité, codec, overlay) : mémorisés par
    /// le moteur pour la prochaine piste et pour l'overlay des spectateurs,
    /// qui se crée/détruit immédiatement comme dans Tauri.
    SharePreferences(Preferences),
    /// Affiche ou masque la vidéo d'un partage (clé `video_key`). Masquée,
    /// le serveur cesse de l'envoyer : ni données ni décodage, le son reste.
    ShareVideoVisible(String, bool),
}

/// At most one unpresented frame per stream. A slow UI can never accumulate
/// a queue of decoded screen frames behind Matrix events. The policy and byte
/// accounting live in `video_budget::PendingFrames` (testable alone) : this
/// wrapper only adds the GPUI image and the wake-up event.
pub struct FrameMailbox {
    pending: Mutex<PendingFrames<Arc<RenderImage>>>,
    pending_event: AtomicBool,
    events: async_channel::Sender<Event>,
}

impl FrameMailbox {
    fn new(events: async_channel::Sender<Event>) -> Self {
        Self {
            pending: Mutex::new(PendingFrames::new()),
            pending_event: AtomicBool::new(false),
            events,
        }
    }

    fn signal(&self) {
        if !self.pending_event.swap(true, Ordering::AcqRel) {
            if self
                .events
                .try_send(Event::Voice(VoiceEvent::Frames))
                .is_err()
            {
                self.pending_event.store(false, Ordering::Release);
            }
        }
    }

    fn class_of(key: &str) -> FrameClass {
        if key == crate::camera::PREVIEW_KEY {
            FrameClass::Local
        } else {
            FrameClass::Remote
        }
    }

    /// Insertion sans génération : fixtures UI et voie locale publiée. Une
    /// trame distante de production passe par `push_current` et son jeton.
    pub fn push(&self, key: String, frame: Arc<RenderImage>) {
        let bytes = frame.as_bytes(0).map_or(0, |bytes| bytes.len() as u64);
        let inserted =
            self.pending
                .lock_or_recover()
                .insert_fixture(&key, frame, bytes, Self::class_of(&key));
        if inserted {
            self.signal();
        }
    }

    /// Ouvre la génération de la pompe d'une clé. Une pompe précédente ne
    /// peut plus insérer de trame, même après un réabonnement au même SID.
    pub fn begin_stream(&self, key: &str) -> u64 {
        self.pending.lock_or_recover().begin_stream(key)
    }

    pub fn is_current(&self, key: &str, token: u64) -> bool {
        self.pending.lock_or_recover().current_token(key) == Some(token)
    }

    /// Insère une trame seulement si sa génération est courante et si le
    /// budget d'octets de la boîte l'accepte.
    pub fn push_current(&self, key: &str, token: u64, frame: Arc<RenderImage>) -> bool {
        let bytes = frame.as_bytes(0).map_or(0, |bytes| bytes.len() as u64);
        let inserted =
            self.pending
                .lock_or_recover()
                .insert(key, token, frame, bytes, Self::class_of(key));
        if inserted {
            self.signal();
        }
        inserted
    }

    pub fn take(&self) -> HashMap<String, Arc<RenderImage>> {
        let mut pending = self.pending.lock_or_recover();
        self.pending_event.store(false, Ordering::Release);
        pending.take()
    }

    fn clear(&self) {
        self.pending.lock_or_recover().clear();
    }

    /// Retire la trame en attente d'un flux et invalide sa génération : un
    /// mute, une suspension ou un désabonnement ne doit jamais repeindre
    /// l'image précédente, même si elle était déjà dans la boîte aux lettres
    /// au moment de l'événement.
    pub fn remove(&self, key: &str) {
        self.pending.lock_or_recover().remove(key);
    }
}

/// Publication différée jusqu'à la première image : sur Wayland, le portail
/// n'ouvre son sélecteur qu'au premier `capture_frame`, donc la piste vidéo et
/// le son ne doivent être publiés qu'à ce moment-là.
struct PendingPublish {
    /// Plafonds retenus au démarrage (ou révisés par « Appliquer » avant le
    /// choix de l'écran).
    config: ScreenShareConfig,
    codec: &'static str,
    hardware: bool,
    with_audio: bool,
}

struct Capture {
    stop: Arc<AtomicBool>,
    sid: Option<TrackSid>,
    audio_sid: Option<TrackSid>,
    /// Publication en attente : `Some` tant que la première image n'a pas été
    /// reçue, `None` une fois la piste vidéo publiée.
    pending: Option<PendingPublish>,
    id: uuid::Uuid,
    /// Source vidéo de la capture en cours : « Appliquer » en republie une
    /// piste avec les nouvelles options sans rouvrir de sélecteur d'écran.
    video: NativeVideoSource,
    /// Plafonds lus par le fil de capture à chaque image : une republication
    /// change la définition et la cadence sans interrompre le portail.
    limits: Arc<ShareLimits>,
    /// Réglages réellement publiés, pour décider quoi refaire sur « Appliquer ».
    applied: PartageCapturePrefs,
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if self.audio_sid.is_some() {
            std::thread::spawn(crate::system_audio::system_audio_stop);
        }
    }
}

/// Capture caméra locale d'une tentative. L'aperçu reste privé : les images
/// utilisables sont conservées dans `capture.preview`, jamais dans `videos`.
struct Camera {
    attempt: u64,
    session: u64,
    capture: crate::camera::CameraCapture,
    /// Renseigné seulement une fois la piste publiée ; `None` en aperçu.
    sid: Option<TrackSid>,
    track: LocalVideoTrack,
}

struct Session {
    room: Arc<Room>,
    // Ordre volontaire : salle, micro, tâches, ADM audio. Un drop implicite
    // (tâche annulée au dernier moment) garde le même ordre sûr que `fermer`.
    microphone: LocalAudioTrack,
    tasks: SessionTasks,
    audio: PlatformAudio,
    audio_selection: [String; 2],
    audio_quality: String,
    capture: Option<Capture>,
    camera: Option<Camera>,
}

/// Tâches de la session : abandonnées explicitement quand la session est
/// démontée, jamais laissées à un drop implicite.
struct SessionTasks(Vec<tokio::task::JoinHandle<()>>);
impl SessionTasks {
    fn abort(&self) {
        for task in &self.0 {
            task.abort();
        }
    }
}
impl Drop for SessionTasks {
    fn drop(&mut self) {
        self.abort();
    }
}

impl Session {
    /// Ferme la salle jusqu'au bout (plafond de sécurité 30 s), puis libère
    /// les ressources dans l'ordre sûr : salle, micro, ADM audio. Appelée
    /// dans une tâche détachée qui possède toute la session : une annulation
    /// en plein `close()` laisserait l'ADM livrer à un flux détruit.
    async fn fermer(self) {
        let debut = Instant::now();
        match tokio::time::timeout(Duration::from_secs(30), self.room.close()).await {
            Ok(Ok(())) => log::info!(
                "[Sion][vocal] sortie : salle fermée en {}ms",
                debut.elapsed().as_millis()
            ),
            Ok(Err(error)) => log::warn!(
                "[Sion][vocal] sortie : fermeture de salle en erreur ({error:?})"
            ),
            Err(_) => log::warn!(
                "[Sion][vocal] sortie : fermeture de salle toujours en cours après 30 s, libération forcée"
            ),
        }
        let Session {
            room,
            microphone,
            audio,
            tasks,
            capture,
            camera,
            ..
        } = self;
        drop(room);
        drop(microphone);
        drop(capture);
        drop(camera);
        drop(tasks);
        drop(audio);
        log::info!(
            "[Sion][vocal] sortie : audio libéré en {}ms",
            debut.elapsed().as_millis()
        );
    }
}

/// Tokio detaches dropped JoinHandles. Keep ownership even when the room's
/// event loop is itself aborted during leave or reconnect. The number of
/// pumps is decided by `VideoAdmission`, never by a silent count cap here.
struct VideoPump {
    task: tokio::task::JoinHandle<()>,
    /// Le plafond de rendu de cette pompe (2560×1440 en focus, 1920×1080 en
    /// vignette) suit le focus sans redémarrer la pompe.
    focus: Arc<AtomicBool>,
}
#[derive(Default)]
struct VideoTasks(HashMap<String, VideoPump>);
impl VideoTasks {
    fn insert(
        &mut self,
        key: String,
        task: tokio::task::JoinHandle<()>,
        focus: Arc<AtomicBool>,
    ) {
        if let Some(previous) = self.0.remove(&key) {
            previous.task.abort();
        }
        self.0.insert(key, VideoPump { task, focus });
    }
    fn remove(&mut self, key: &str) {
        if let Some(pump) = self.0.remove(key) {
            pump.task.abort();
        }
    }
    fn contains(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }
    fn keys(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }
    fn set_focus(&self, key: &str, focus: bool) -> bool {
        if let Some(pump) = self.0.get(key) {
            return pump.focus.swap(focus, Ordering::AcqRel) != focus;
        }
        false
    }
}
impl Drop for VideoTasks {
    fn drop(&mut self) {
        for pump in self.0.values() {
            pump.task.abort();
        }
    }
}

/// Reprise en cours, interne au service : l'instantané public n'expose que
/// le salon et le numéro d'essai.
#[derive(Clone)]
struct RepriseEnCours {
    room: String,
    attempt: u32,
    debut: Instant,
    muet: bool,
    sourd: bool,
}

pub struct VoiceService {
    core: Arc<CoeurMatrix>,
    events: async_channel::Sender<Event>,
    runtime: Arc<crate::runtime::Runtime>,
    directory: PathBuf,
    session: tokio::sync::Mutex<Option<Session>>,
    /// Fermeture détachée de la session précédente : `connect` l'attend avant
    /// de préparer un nouvel ADM, pour ne jamais en avoir deux vivants.
    pending_close: tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
    transition: tokio::sync::Mutex<()>,
    state: Mutex<VoiceSnapshot>,
    preferences: Mutex<Preferences>,
    controls: Mutex<crate::audio_controls::AudioControls>,
    commands: async_channel::Sender<(u64, VoiceCommand)>,
    generation: AtomicU64,
    capture_generation: AtomicU64,
    /// Jeton du démarrage de partage en cours : incrémenté pour annuler le
    /// portail Wayland sans attendre son retour.
    share_attempt: AtomicU64,
    /// Machine pure de la tentative caméra (aperçu → prête → publiée).
    camera: Mutex<crate::camera_state::CameraMachine>,
    /// Jeton courant de tentative caméra : incrémenté à chaque demande,
    /// remplacement, arrêt, échec et fin d'appel. Un retour asynchrone qui ne
    /// porte pas la valeur courante est ignoré.
    camera_attempt: AtomicU64,
    /// Dernière image utilisable, pour l'aperçu privé L2 : jamais dans
    /// `frames`/`videos`, donc invisible du panneau partagé et du PiP. Le
    /// numéro de tentative évite qu'un arrêt tardif efface l'image d'une
    /// capture plus récente.
    camera_preview: Mutex<Option<(u64, Arc<Mutex<Option<crate::camera::PreviewFrame>>>)>>,
    /// Réveil coalescé de l'aperçu privé et de la tuile locale : un compteur
    /// monotone, jamais une file. Une rafale de copies conformes ne réveille
    /// le consommateur qu'une fois, et une invalidation réveille aussi pour
    /// qu'il s'arrête sans attendre un minuteur.
    camera_preview_wake: tokio::sync::watch::Sender<u64>,
    /// Drapeau d'arrêt de la capture courante, lisible sans verrou asynchrone
    /// pour couper le flux dès l'intention de fermeture.
    camera_stop: Mutex<Option<(u64, Arc<std::sync::atomic::AtomicBool>)>>,
    /// Caméras distantes abonnées : clé `camera:<identité>` -> SID courant et
    /// état mute. Une frame n'est peinte que si ce SID est actif ; un événement
    /// tardif portant l'ancien SID est ignoré.
    camera_tracks: Mutex<crate::camera_reception::CameraTracks>,
    /// Autorité unique des effets caméra : `Settings` réellement installés,
    /// version et révision moteur. Les préférences persistées n'amorcent
    /// qu'au premier besoin ; une capture ne les relit jamais.
    camera_effects: Arc<crate::camera_effects_service::CameraEffectsAuthority>,
    cancel_join: tokio::sync::Notify,
    /// Autorité du cycle de vie de la session du salon courant : adoption du
    /// `start`, fenêtre 12 h, ids terminés. Aucune activation n'est décidée
    /// au rendu ni sur une simple annonce ; tout passe par `update_transcription`.
    #[cfg(feature = "local-inference")]
    transcript_sessions: Mutex<crate::transcription::Sessions>,
    /// Marqueurs v2 du salon vocal courant : élection, lien autoritaire et fin
    /// (plan 4.1). Le lien seul autorise le moteur et fixe sa destination.
    #[cfg(feature = "local-inference")]
    v2_sessions: Mutex<crate::transcription::V2Sessions>,
    /// Salon créé par notre proposition v2 `(session, room)`, pour l'abandonner
    /// si un `link` concurrent gagne.
    #[cfg(feature = "local-inference")]
    v2_created: Mutex<Option<(String, String)>>,
    /// Notre salon créé a-t-il déjà été le lien autoritaire ? Un salon qui a
    /// pu recevoir des segments est de l'historique : plus jamais quitté seul.
    #[cfg(feature = "local-inference")]
    v2_created_linked: AtomicBool,
    /// Demandes de join déjà déclenchées par le clic Démarrer, par session :
    /// une seule demande par session, même si `update` repasse.
    #[cfg(feature = "local-inference")]
    v2_join_requested: Mutex<HashSet<String>>,
    /// Une seule boucle de réémission (5/15/45 s) par session : un clic
    /// « Redemander » ou une reprise de `update` ne doit pas empiler des
    /// boucles qui publieraient plusieurs demandes en parallèle.
    #[cfg(feature = "local-inference")]
    transcript_join_retrying: Mutex<HashSet<String>>,
    /// Une proposition de `start` est en vol : un recompute répété (paquet
    /// d'armement, départ d'un pair) ne la republie pas.
    #[cfg(feature = "local-inference")]
    transcript_proposed: AtomicBool,
    /// Consentements locaux de join (critère 0 du plan 3.4), persistés dans
    /// le dossier de profil pour survivre à un redémarrage.
    #[cfg(feature = "local-inference")]
    pending_consents: Mutex<crate::transcription::PendingConsents>,
    #[cfg(feature = "local-inference")]
    consents_loaded: AtomicBool,
    /// Une seule invitation émise par `(session, demandeur)`.
    #[cfg(feature = "local-inference")]
    responder: Mutex<crate::transcription::ResponderBook>,
    /// Sérialise les passes d'auto-acceptation (réévaluations rapprochées).
    #[cfg(feature = "local-inference")]
    transcript_invites: tokio::sync::Mutex<()>,
    keys: KeyProvider,
    own_key: Mutex<Option<sion_matrix::CleMedia>>,
    pub frames: Arc<FrameMailbox>,
    /// Partages affichés en grand (plein écran, PiP, fenêtre détachée) : pour
    /// ceux-là on garde la trame native. Les tuiles, elles, se contentent de
    /// 1920×1080 au plus, ce qui suffit et coûte dix fois moins de mémoire.
    pub net: Arc<Mutex<std::collections::HashSet<String>>>,
    /// Vidéos masquées par l'utilisateur, réappliquées à chaque
    /// (ré)abonnement et oubliées en quittant le vocal, comme dans Tauri.
    hidden_videos: Mutex<std::collections::HashSet<String>>,
    /// Admission vidéo distante : catalogue publié, focus/visible et budget
    /// d'images. Ne touche jamais LiveKit directement ; l'UI ne fait que
    /// déposer sa préférence, la pompe d'événements applique le plan.
    video: Mutex<VideoAdmission>,
    /// Réveille la pompe d'événements quand la vue visible/focus change.
    /// `send_replace` coalesce les rafales de rendu en une seule passe.
    video_wake: tokio::sync::watch::Sender<u64>,
    /// Chien de garde des partages reçus : sans image décodée pendant 10 s,
    /// il désabonne puis réabonne la piste pour relancer le décodeur. Règles
    /// pures et testées dans `video_watchdog`.
    video_watchdog: Arc<Mutex<crate::video_watchdog::StallWatchdog>>,
    /// Clés dont le `TrackUnsubscribed` attendu vient de NOTRE suspension.
    /// Il peut arriver après un mute (caméra sortie du catalogue) ou après
    /// une promotion : il ne doit jamais passer pour une fin réelle ni
    /// oublier le SID d'une caméra encore publiée.
    suspended_unsubscribes: Mutex<std::collections::HashSet<String>>,
    /// SID courant de chaque clé vidéo publiée. Un `TrackUnpublished` tardif
    /// portant l'ancien SID après un remplacement ne retire pas la nouvelle
    /// piste du catalogue.
    video_sids: Mutex<HashMap<String, String>>,
    /// Suspensions déjà annoncées à l'UI, pour qu'un flux né suspendu reçoive
    /// son `VideoSuspended` une fois sans le répéter à chaque réconciliation.
    video_suspended: Mutex<std::collections::HashSet<String>>,
    meme_times: Mutex<HashMap<String, std::time::Instant>>,
    /// Pseudos Matrix du salon (user id -> nom affiché), pour ne jamais
    /// afficher l'identifiant dans l'overlay des mèmes.
    display_names: Mutex<HashMap<String, String>>,
    cues: Arc<crate::cues::Player>,
    /// Anti-clignotement des reconnexions : un départ de pair est retardé de
    /// `cues::LEAVE_GRACE`, un retour dans la fenêtre annule les deux cues.
    anti_rebond: Mutex<crate::cues::AntiRebond>,
    recent_kicks: Mutex<HashMap<String, std::time::Instant>>,
    /// Coupures en attente du délai de grâce, par identité LiveKit : une
    /// reconnexion de la même identité (user + appareil) annule la publication
    /// différée du témoin.
    temoins_en_attente: Mutex<crate::call_witness::AttentesTemoin>,
    /// Instant local du dernier événement de connexion de NOTRE session
    /// LiveKit (Reconnecting, Reconnected, changement d'état, qualité
    /// perdue). Une coupure locale ne doit jamais produire de témoin contre
    /// les pairs, qui ont seulement disparu de notre vue.
    dernier_evenement_connexion: Mutex<Option<Instant>>,
    /// Déconnexions récentes de pairs (identité LiveKit, instant local) :
    /// deux identités distinctes « parties » à moins de 3 s signent une
    /// coupure locale, pas deux départs réels.
    deconnexions_recentes: Mutex<Vec<(String, Instant)>>,
    /// Reprise vocale automatique en cours (salon perdu, état muet/sourd
    /// d'avant la coupure). `reprise_token` invalide les boucles périmées.
    reprise: Mutex<Option<RepriseEnCours>>,
    reprise_token: AtomicU64,
    /// Résultat du dernier essai de reprise : réveille la boucle sans
    /// attendre un sondage.
    reprise_issue: tokio::sync::Notify,
    reprise_resultat: Mutex<Option<bool>>,
    /// Un Join (manuel ou repris) est enfilé ou s'exécute : la reprise ne
    /// lance jamais un second essai concurrent.
    join_in_flight: AtomicBool,
    settings_meter: Mutex<Option<settings::SettingsMeter>>,
    /// Identité LiveKit locale (`@user:serveur:appareil`), cible des paquets
    /// `sion-cursor` que le partageur redirige vers son overlay.
    own_identity: Mutex<Option<String>>,
    /// Réglage « ma souris est partagée » : garde commune des émissions de
    /// pointeur et de clic des surfaces de partage (panneau, plein écran).
    /// Le PiP a sa propre option et passe par `CursorSource::Pip`.
    share_cursor: AtomicBool,
    /// Génération des émissions de pointeur : incrémentée au passage OFF et
    /// au changement de session. Un paquet déjà enfilé est jeté au dernier
    /// point avant publication s'il ne porte plus la génération courante.
    cursor_generation: AtomicU64,
    /// Cibles ayant reçu une position de la surface partagée, expirées au
    /// passage OFF. Le PiP tient son propre ensemble : couper le réglage du
    /// panneau ne doit pas effacer un pointeur qu'il a activé séparément.
    cursor_targets: Mutex<HashSet<String>>,
    pip_cursor_targets: Mutex<HashSet<String>>,
    #[cfg(feature = "local-inference")]
    transcription: tokio::sync::Mutex<
        Option<(
            crate::transcription::Session,
            crate::transcription::SegmentOrigin,
        )>,
    >,
    /// Transport factice du harnais L7b : clés réellement abonnées, alimentées
    /// par le plan de `VideoAdmission` (aucun appel SFU).
    #[cfg(debug_assertions)]
    preview_transport: Mutex<Vec<String>>,
    /// Dernier plan appliqué, exposé au rapport du harnais.
    #[cfg(debug_assertions)]
    preview_last_plan: Mutex<Vec<SubscriptionCommand>>,
    /// Journal des émissions réellement tentées à la frontière du service,
    /// activé seulement par le harnais de partage (`preview-share-stream`).
    #[cfg(debug_assertions)]
    preview_cursor_entries: Mutex<Vec<Value>>,
    #[cfg(debug_assertions)]
    preview_cursor_active: AtomicBool,
}

static CAMERA_SERVICE: OnceLock<Mutex<Weak<VoiceService>>> = OnceLock::new();

/// Origine d'un pointeur émis vers un partage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CursorSource {
    /// Panneau de partage et plein écran : soumis au réglage utilisateur.
    Share,
    /// Incrustation système : sa propre option, déjà appliquée par la vue.
    Pip,
}

impl CursorSource {
    #[cfg(debug_assertions)]
    fn label(self) -> &'static str {
        match self {
            Self::Share => "share",
            Self::Pip => "pip",
        }
    }
}

/// Décision pure d'émission d'un pointeur. Le PiP garde son option propre ;
/// pour le partage, le réglage doit être actif et le paquet doit appartenir à
/// la génération courante (un OFF survenu après la mise en file le jette).
fn cursor_emission_allowed(
    source: CursorSource,
    enabled: bool,
    queued_generation: u64,
    current_generation: u64,
) -> bool {
    source == CursorSource::Pip || (enabled && queued_generation == current_generation)
}

/// Sort d'un paquet qui devait traverser le verrou de session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LockedEmission {
    /// Aucune session : le harnais de partage n'a pas de transport réel.
    NoSession,
    /// Le verrou a été obtenu, mais le réglage s'est coupé pendant l'attente :
    /// ce paquet n'a jamais atteint `publish_data`.
    Dropped,
    /// `publish_data` a été appelé avec succès : le paquet est soumis.
    Submitted,
}

/// Décision prise **après** la prise du verrou de session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LockedGate {
    NoSession,
    Refused,
    Open,
}

/// Prend le verrou de session, puis seulement revalide la garde. Le verrou
/// reste tenu par l'appelant, qui émet au plus près de `publish_data` : un
/// paquet qui attendait une émission en cours est refusé si le réglage est
/// passé OFF entre-temps. Un paquet déjà soumis n'est jamais rappelé.
async fn gate_under_session_lock<'a, T>(
    lock: &'a tokio::sync::Mutex<Option<T>>,
    allowed: impl FnOnce() -> bool,
) -> (tokio::sync::MutexGuard<'a, Option<T>>, LockedGate) {
    let guard = lock.lock().await;
    // La garde est relue sous le verrou, même sans session : un OFF ne doit
    // jamais être journalisé comme une émission tentée.
    let gate = if !allowed() {
        LockedGate::Refused
    } else if guard.is_none() {
        LockedGate::NoSession
    } else {
        LockedGate::Open
    };
    (guard, gate)
}

/// Applique un paquet `sion-transcribe-arm` d'un pair. L'identité locale
/// n'est jamais un pair : LiveKit ne renvoie pas nos propres paquets, mais une
/// reconnexion ou un test ne doivent pas compter l'utilisateur lui-même. Un
/// autre appareil du même compte reste un pair, comme dans Tauri où
/// `armedTranscribers` est indexé par l'identité LiveKit complète.
fn note_remote_arm(
    local_identity: Option<&str>,
    peer: &str,
    armed: bool,
    peers: &mut Vec<String>,
) -> bool {
    if peer.is_empty() || local_identity == Some(peer) {
        return false;
    }
    let present = peers.iter().any(|known| known == peer);
    if armed == present {
        return false;
    }
    if armed {
        peers.push(peer.to_owned());
    } else {
        peers.retain(|known| known != peer);
    }
    true
}

/// Nombre de participants distants distincts par compte Matrix. Un second
/// appareil du même compte exprime le même consentement : il ne compte pas
/// comme le second participant exigé avant d'ouvrir une session. Plusieurs
/// identités LiveKit d'un même compte ne comptent donc qu'une fois.
fn distinct_remote_users(local_identity: Option<&str>, peers: &[String]) -> usize {
    let local = local_identity.map(matrix_user_id_of);
    let mut users: Vec<&str> = peers
        .iter()
        .map(|peer| matrix_user_id_of(peer))
        .filter(|user| Some(*user) != local)
        .collect();
    users.sort_unstable();
    users.dedup();
    users.len()
}

/// Extrait l'événement de session d'un `com.sion.transcript.session`. Une
/// action inconnue, un id vide ou un horodatage absent sont ignorés : aucune
/// session ne naît d'un contenu partiel. L'horodatage du contenu fait foi,
/// avec `event.ts` en repli comme dans `ui/transcripts.rs`.
#[cfg(feature = "local-inference")]
fn transcript_session_event(
    event: &sion_matrix::EvenementSion,
) -> Option<crate::transcription::SessionEvent> {
    use crate::transcription::{SessionAction, SessionEvent};
    if event.type_ != "com.sion.transcript.session" {
        return None;
    }
    let action = match event.content["action"].as_str()? {
        "start" => SessionAction::Start,
        "end" => SessionAction::End,
        _ => return None,
    };
    let id = event.content["id"].as_str()?.trim();
    if id.is_empty() {
        return None;
    }
    let ts = event.content["ts"].as_i64().unwrap_or(event.ts);
    Some(SessionEvent {
        action,
        id: id.to_owned(),
        ts,
    })
}

pub fn camera_failed(token: u64) {
    if let Some(service) = CAMERA_SERVICE
        .get()
        .and_then(|slot| slot.lock().ok()?.upgrade())
    {
        service.dispatch(VoiceCommand::CameraFailed(token));
    }
}

impl VoiceService {
    pub fn new(
        core: Arc<CoeurMatrix>,
        events: async_channel::Sender<Event>,
        runtime: Arc<crate::runtime::Runtime>,
        preferences: Preferences,
        directory: PathBuf,
    ) -> Arc<Self> {
        let frames = Arc::new(FrameMailbox::new(events.clone()));
        let (commands, receiver) = async_channel::bounded(64);
        let mut controls = crate::audio_controls::AudioControls::default();
        controls.set_push_to_talk(preferences.push_to_talk);
        let camera_effects = Arc::new(
            crate::camera_effects_service::CameraEffectsAuthority::new(
                preferences.camera_settings.clone(),
            ),
        );
        let (video_wake, _) = tokio::sync::watch::channel(0u64);
        let (camera_preview_wake, _) = tokio::sync::watch::channel(0u64);
        let share_cursor = preferences.layout.share_cursor;
        let service = Arc::new(Self {
            core,
            events,
            runtime,
            frames,
            net: Arc::new(Mutex::new(std::collections::HashSet::new())),
            hidden_videos: Mutex::new(std::collections::HashSet::new()),
            video: Mutex::new(VideoAdmission::default()),
            video_wake,
            video_watchdog: Arc::new(Mutex::new(
                crate::video_watchdog::StallWatchdog::default(),
            )),
            suspended_unsubscribes: Mutex::new(std::collections::HashSet::new()),
            video_sids: Mutex::new(HashMap::new()),
            video_suspended: Mutex::new(std::collections::HashSet::new()),
            directory,
            session: tokio::sync::Mutex::new(None),
            pending_close: tokio::sync::Mutex::new(None),
            transition: tokio::sync::Mutex::new(()),
            state: Mutex::new(VoiceSnapshot {
                muted: preferences.push_to_talk,
                ..Default::default()
            }),
            preferences: Mutex::new(preferences),
            controls: Mutex::new(controls),
            commands,
            generation: AtomicU64::new(0),
            capture_generation: AtomicU64::new(0),
            share_attempt: AtomicU64::new(0),
            camera: Mutex::new(crate::camera_state::CameraMachine::default()),
            camera_attempt: AtomicU64::new(0),
            camera_preview: Mutex::new(None),
            camera_preview_wake,
            camera_stop: Mutex::new(None),
            camera_tracks: Mutex::new(crate::camera_reception::CameraTracks::default()),
            camera_effects,
            cancel_join: tokio::sync::Notify::new(),
            #[cfg(feature = "local-inference")]
            transcript_sessions: Mutex::new(crate::transcription::Sessions::default()),
            #[cfg(feature = "local-inference")]
            v2_sessions: Mutex::new(crate::transcription::V2Sessions::default()),
            #[cfg(feature = "local-inference")]
            v2_created: Mutex::new(None),
            #[cfg(feature = "local-inference")]
            v2_created_linked: AtomicBool::new(false),
            #[cfg(feature = "local-inference")]
            v2_join_requested: Mutex::new(HashSet::new()),
            #[cfg(feature = "local-inference")]
            transcript_join_retrying: Mutex::new(HashSet::new()),
            #[cfg(feature = "local-inference")]
            transcript_proposed: AtomicBool::new(false),
            #[cfg(feature = "local-inference")]
            pending_consents: Mutex::new(crate::transcription::PendingConsents::default()),
            #[cfg(feature = "local-inference")]
            consents_loaded: AtomicBool::new(false),
            #[cfg(feature = "local-inference")]
            responder: Mutex::new(crate::transcription::ResponderBook::default()),
            #[cfg(feature = "local-inference")]
            transcript_invites: tokio::sync::Mutex::new(()),
            keys: KeyProvider::new(KeyProviderOptions {
                ratchet_window_size: 10,
                key_ring_size: 256,
                failure_tolerance: 10,
                key_derivation_algorithm: KeyDerivationAlgorithm::HKDF,
                ..Default::default()
            }),
            own_key: Mutex::new(None),
            meme_times: Mutex::new(HashMap::new()),
            display_names: Mutex::new(HashMap::new()),
            cues: Arc::new(crate::cues::Player::default()),
            anti_rebond: Mutex::new(crate::cues::AntiRebond::default()),
            recent_kicks: Mutex::new(HashMap::new()),
            temoins_en_attente: Mutex::new(crate::call_witness::AttentesTemoin::default()),
            dernier_evenement_connexion: Mutex::new(None),
            deconnexions_recentes: Mutex::new(Vec::new()),
            reprise: Mutex::new(None),
            reprise_token: AtomicU64::new(0),
            reprise_issue: tokio::sync::Notify::new(),
            reprise_resultat: Mutex::new(None),
            join_in_flight: AtomicBool::new(false),
            settings_meter: Mutex::new(None),
            own_identity: Mutex::new(None),
            share_cursor: AtomicBool::new(share_cursor),
            cursor_generation: AtomicU64::new(0),
            cursor_targets: Mutex::new(HashSet::new()),
            pip_cursor_targets: Mutex::new(HashSet::new()),
            #[cfg(feature = "local-inference")]
            transcription: tokio::sync::Mutex::new(None),
            #[cfg(debug_assertions)]
            preview_transport: Mutex::new(Vec::new()),
            #[cfg(debug_assertions)]
            preview_last_plan: Mutex::new(Vec::new()),
            #[cfg(debug_assertions)]
            preview_cursor_entries: Mutex::new(Vec::new()),
            #[cfg(debug_assertions)]
            preview_cursor_active: AtomicBool::new(false),
        });
        let weak = Arc::downgrade(&service);
        service.runtime.spawn(async move {
            while let Ok((generation, command)) = receiver.recv().await {
                let Some(service) = weak.upgrade() else { break };
                let est_join = matches!(
                    &command,
                    VoiceCommand::Join(_) | VoiceCommand::RepriseAttempt(_)
                );
                if generation != service.generation.load(Ordering::Acquire)
                    && !matches!(
                        &command,
                        VoiceCommand::AudioSettings(_)
                            | VoiceCommand::CameraEffects { .. }
                            | VoiceCommand::CameraEffectsStatus
                    )
                {
                    continue;
                }
                let result = service.execute(command, generation).await;
                if est_join {
                    service.join_in_flight.store(false, Ordering::Release);
                }
                if let Err(error) = result {
                    service.emit(VoiceEvent::Error(format!("{error:#}"))).await;
                }
            }
        });
        service.refresh_capture_gate();
        service
    }

    /// Remplace les pseudos connus (user id Matrix -> nom du salon). L'UI les
    /// resynchronise à chaque arrivée de détails ou de changement de salon.
    pub fn set_display_names(&self, names: HashMap<String, String>) {
        *self.display_names.lock_or_recover() = names;
    }

    /// Dépose la vue vidéo demandée par l'UI. `room` doit être le salon vocal
    /// courant, sinon la demande est ignorée. `focus = None` et
    /// `visible = None` signifient « tout flux éligible visible » ;
    /// `visible = Some(vec![])` signifie « aucune demande visible ». La vue est
    /// canonisée : un rendu qui répète la même demande ne redéclenche rien.
    /// L'application réelle (abonnements, images) se fait dans la pompe
    /// d'événements, jamais depuis le fil GPUI.
    pub fn set_video_view(
        &self,
        room: &str,
        focus: Option<String>,
        visible: Option<Vec<String>>,
    ) {
        {
            let state = self.state.lock_or_recover();
            if state.room.as_deref() != Some(room) {
                return;
            }
        }
        let changed = self
            .video
            .lock_or_recover()
            .set_view(focus.as_deref(), visible.as_deref());
        if changed {
            self.video_wake
                .send_modify(|epoch| *epoch = epoch.wrapping_add(1));
        }
    }

    /// Chemin de production pour décider si une trame peut encore être
    /// affichée. Un flux distant suspendu, retiré ou jamais admis répond
    /// faux ; la voie locale publiée répond vrai seulement quand la caméra
    /// est réellement publiée. L'appelant conserve ses propres gardes
    /// (tentative caméra, SID, mute).
    pub fn video_frame_allowed(&self, key: &str) -> bool {
        if key == crate::camera::PREVIEW_KEY {
            return self.camera_status().published();
        }
        self.video.lock_or_recover().is_admitted(key)
    }

    fn video_listed(&self, key: &str) -> bool {
        self.video.lock_or_recover().is_listed(key)
    }

    fn video_add(&self, key: &str, camera: bool) -> bool {
        self.video.lock_or_recover().add_stream(key, camera)
    }

    fn video_remove(&self, key: &str) -> bool {
        self.video.lock_or_recover().remove_stream(key)
    }

    fn video_replace_catalog(&self, streams: Vec<(String, bool)>) -> bool {
        self.video.lock_or_recover().replace_catalog(streams)
    }

    fn mark_suspended_unsubscribe(&self, key: &str) {
        self.suspended_unsubscribes
            .lock_or_recover()
            .insert(key.to_owned());
    }

    /// Rend vrai si ce désabonnement est celui de notre suspension, et
    /// consomme la marque. Une promotion retire la marque : une clé encore
    /// listée est de toute façon protégée par `video_listed`.
    fn take_suspended_unsubscribe(&self, key: &str) -> bool {
        self.suspended_unsubscribes.lock_or_recover().remove(key)
    }

    fn remember_video_sid(&self, key: &str, sid: &str) {
        self.video_sids
            .lock_or_recover()
            .insert(key.to_owned(), sid.to_owned());
    }

    /// Une clé sans SID mémorisé accepte l'événement (course au tout début de
    /// session) ; sinon seul le SID courant peut retirer la piste.
    fn video_sid_is_current(&self, key: &str, sid: &str) -> bool {
        self.video_sids
            .lock_or_recover()
            .get(key)
            .map_or(true, |current| current.as_str() == sid)
    }

    fn forget_video_sid(&self, key: &str) {
        self.video_sids.lock_or_recover().remove(key);
    }

    /// Pseudo à afficher pour un participant LiveKit : nom du salon, puis nom
    /// LiveKit s'il n'est pas un identifiant, puis partie locale du user id.
    fn display_name(&self, identity: &str, livekit_name: &str) -> String {
        resolve_display_name(
            &self.display_names.lock_or_recover(),
            identity,
            livekit_name,
        )
    }

    /// Coupe immédiatement le flux local d'une tentative, sans attendre la
    /// boucle de commandes : le drapeau d'arrêt est partagé avec les fils de
    /// capture et aucun verrou asynchrone n'est pris sur le fil GPUI.
    fn signal_camera_stop(&self, attempt: u64) {
        let mut slot = self.camera_stop.lock_or_recover();
        if let Some((current, flag)) = slot.as_ref() {
            if *current == attempt {
                flag.store(true, Ordering::Release);
            }
        }
        if slot.as_ref().is_some_and(|(current, _)| *current == attempt) {
            slot.take();
        }
    }

    /// Efface l'image d'aperçu seulement si elle appartient à `attempt` : un
    /// arrêt tardif ne doit pas vider la capture qui l'a remplacée. Toute
    /// invalidation réveille le consommateur, même sans copie installée, pour
    /// qu'une tentative échouée avant la première image ne laisse pas sa
    /// boucle endormie.
    fn forget_camera_preview(&self, attempt: u64) {
        {
            let mut slot = self
                .camera_preview
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if slot.as_ref().is_some_and(|(current, _)| *current == attempt) {
                if let Some((_, frame)) = slot.take() {
                    *frame.lock_or_recover() = None;
                }
            }
        }
        self.notify_camera_preview();
    }

    /// Réveille les consommateurs de l'aperçu privé/tuile locale. `watch`
    /// coalesce les rafales : seule la dernière version compte.
    pub(crate) fn notify_camera_preview(&self) {
        self.camera_preview_wake
            .send_modify(|version| *version = version.wrapping_add(1));
    }

    fn spawn_emit_camera(self: &Arc<Self>, status: crate::camera_state::CameraStatus) {
        let service = self.clone();
        self.runtime.spawn(async move {
            service.emit_camera(status).await;
        });
    }

    fn spawn_camera_teardown(self: &Arc<Self>, attempt: u64) {
        let service = self.clone();
        self.runtime.spawn(async move {
            service.teardown_camera(Some(attempt)).await;
        });
    }

    /// Intention d'arrêt : invalide la tentative **avant** toute file
    /// d'attente, coupe le flux local tout de suite, puis libère la capture et
    /// retire la piste sur une tâche asynchrone. Un arrêt visant une tentative
    /// ancienne ne touche jamais une capture plus récente.
    pub fn camera_stop_intent(self: &Arc<Self>, requested_attempt: u64) {
        let status = self.camera_status();
        if requested_attempt != 0 {
            if status.attempt != requested_attempt {
                return;
            }
        } else if status.attempt == 0 && !status.phase.active() {
            return;
        }
        let attempt = status.attempt;
        self.next_camera_attempt();
        self.signal_camera_stop(attempt);
        self.forget_camera_preview(attempt);
        let status = {
            let mut machine = self.camera.lock_or_recover();
            machine.stop()
        };
        self.spawn_emit_camera(status);
        if attempt != 0 {
            self.spawn_camera_teardown(attempt);
        }
    }

    /// Intention d'aperçu : réserve la tentative que l'UI verra, invalide
    /// l'ancienne et signale son arrêt immédiatement. Le démarrage bloquant
    /// (énumération, ouverture du périphérique) part ensuite dans la boucle de
    /// commandes avec ce couple `(attempt, session)`.
    pub fn camera_preview_intent(self: &Arc<Self>, device: Option<String>) {
        let connected = self.state.lock_or_recover().room.is_some();
        if !connected {
            let _ = self.events.try_send(Event::Voice(VoiceEvent::Error(
                t("gpui.ui.join_a_voice_channel_before_enabling_the_camera").into(),
            )));
            return;
        }
        let session = self.generation.load(Ordering::Acquire);
        let previous = self.camera_status();
        let attempt = self.next_camera_attempt();
        if previous.phase.active() {
            self.signal_camera_stop(previous.attempt);
            self.forget_camera_preview(previous.attempt);
            self.spawn_camera_teardown(previous.attempt);
        }
        let status = {
            let mut machine = self.camera.lock_or_recover();
            machine.preview(attempt, session, device.clone())
        };
        self.spawn_emit_camera(status);
        if self
            .commands
            .try_send((
                session,
                VoiceCommand::CameraPreviewStart {
                    device,
                    attempt,
                    session,
                },
            ))
            .is_err()
        {
            let message = t(
                "gpui.ui.a_voice_operation_is_already_in_progress_try_again_in_a_moment",
            )
            .to_owned();
            let changed = {
                let mut machine = self.camera.lock_or_recover();
                machine.fail(attempt, session, message)
            };
            if changed {
                self.spawn_emit_camera(self.camera_status());
            }
        }
    }

    pub fn dispatch(self: &Arc<Self>, command: VoiceCommand) {
        if let VoiceCommand::CancelReprise = &command {
            self.arreter_reprise("abandon demandé");
            return;
        }
        if matches!(&command, VoiceCommand::RepriseAttempt(_))
            && self.reprise_courante().is_none()
        {
            return;
        }
        // Les intentions caméra ne passent jamais par la file : une fermeture
        // doit invalider et couper le flux même quand une publication occupe
        // la boucle ou que la file est pleine.
        if let VoiceCommand::CameraStop { attempt } = &command {
            self.camera_stop_intent(*attempt);
            return;
        }
        if let VoiceCommand::CameraPreview(device) = &command {
            self.camera_preview_intent(device.clone());
            return;
        }
        let updates_capture = matches!(
            &command,
            VoiceCommand::Mute(_)
                | VoiceCommand::Deafen(_)
                | VoiceCommand::Push(_)
                | VoiceCommand::Join(_)
                | VoiceCommand::RepriseAttempt(_)
                | VoiceCommand::Leave
                | VoiceCommand::Devices(_)
                | VoiceCommand::TranscriptionArmed { .. }
        );
        let mut feedback = None;
        {
            let mut controls = self.controls.lock_or_recover();
            let previous = *controls;
            match &command {
                VoiceCommand::Mute(value) => controls.muted = *value,
                VoiceCommand::Deafen(value) => controls.deafened = *value,
                VoiceCommand::Push(value) => controls.push(*value),
                VoiceCommand::Join(room) => {
                    let autre = self
                        .reprise_courante()
                        .is_some_and(|reprise| reprise.room != *room);
                    if autre {
                        self.arreter_reprise("autre salon rejoint");
                    }
                    controls.release();
                    if self.preferences.lock_or_recover().join_muted {
                        controls.muted = true;
                    }
                }
                VoiceCommand::RepriseAttempt(_) => {
                    if let Some(reprise) = self.reprise.lock_or_recover().as_ref() {
                        controls.release();
                        controls.muted = reprise.muet;
                        controls.deafened = reprise.sourd;
                    }
                }
                VoiceCommand::Leave => {
                    self.arreter_reprise("départ volontaire");
                    controls.release();
                }
                VoiceCommand::Devices(preferences)
                | VoiceCommand::TranscriptionArmed { preferences, .. } => {
                    controls.set_push_to_talk(preferences.push_to_talk);
                    *self.preferences.lock_or_recover() = preferences.clone();
                }
                VoiceCommand::ParticipantVolumes(preferences) => {
                    *self.preferences.lock_or_recover() = preferences.clone();
                }
                VoiceCommand::SharePreferences(preferences) => {
                    *self.preferences.lock_or_recover() = preferences.clone();
                    // L'ouverture de l'overlay peut attendre l'hôte natif
                    // (jusqu'à 5 s) : jamais sur le fil GPUI.
                    let service = self.clone();
                    self.runtime.spawn(async move {
                        service.sync_cursor_overlay();
                    });
                }
                _ => {}
            }
            feedback = match &command {
                VoiceCommand::Mute(value) if previous.muted != *value => Some(if *value {
                    crate::cues::Cue::Mute
                } else {
                    crate::cues::Cue::Unmute
                }),
                VoiceCommand::Deafen(value) if previous.deafened != *value => Some(if *value {
                    crate::cues::Cue::Deafen
                } else {
                    crate::cues::Cue::Undeafen
                }),
                _ => feedback,
            };
            if matches!(
                &command,
                VoiceCommand::Mute(_) | VoiceCommand::Deafen(_) | VoiceCommand::Push(_)
            ) && previous == *controls
            {
                return;
            }
        }
        if matches!(
            &command,
            VoiceCommand::Join(_) | VoiceCommand::RepriseAttempt(_) | VoiceCommand::Leave
        ) {
            self.cues.cancel_automatic();
            self.reset_anti_rebond();
        }
        if let Some(cue) = feedback {
            self.play_cue(cue);
        }
        if matches!(&command, VoiceCommand::Leave) && self.state.lock_or_recover().room.is_some() {
            self.play_cue(crate::cues::Cue::Leave);
        }
        if matches!(
            &command,
            VoiceCommand::Join(_)
                | VoiceCommand::RepriseAttempt(_)
                | VoiceCommand::Leave
                | VoiceCommand::ConnectionLost
                | VoiceCommand::Deafen(true)
        ) || matches!(
            &command,
            VoiceCommand::Devices(p)
                | VoiceCommand::TranscriptionArmed { preferences: p, .. }
                if !p.memeboard_enabled
        )
        {
            crate::meme_overlay::arreter();
        }
        let est_join = matches!(
            command,
            VoiceCommand::Join(_) | VoiceCommand::RepriseAttempt(_)
        );
        let generation = if matches!(
            command,
            VoiceCommand::Join(_) | VoiceCommand::RepriseAttempt(_) | VoiceCommand::Leave
        ) {
            let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
            self.cancel_join.notify_waiters();
            generation
        } else {
            self.generation.load(Ordering::Acquire)
        };
        if matches!(command, VoiceCommand::Leave) {
            self.join_in_flight.store(false, Ordering::Release);
        }
        if est_join {
            self.join_in_flight.store(true, Ordering::Release);
        }
        if updates_capture {
            self.refresh_capture_gate();
        }
        if !self.enqueue(generation, command) && est_join {
            self.join_in_flight.store(false, Ordering::Release);
        }
    }

    fn enqueue(&self, generation: u64, command: VoiceCommand) -> bool {
        if self.commands.try_send((generation, command)).is_err() {
            let _ = self.events.try_send(Event::Voice(VoiceEvent::Error(
                t("gpui.ui.a_voice_operation_is_already_in_progress_try_again_in_a_moment").into(),
            )));
            false
        } else {
            true
        }
    }

    fn refresh_capture_gate(&self) {
        let controls = self.controls.lock_or_recover();
        let active = self.capture_generation.load(Ordering::Acquire);
        let allowed = active != 0
            && active == self.generation.load(Ordering::Acquire)
            && !controls.capture_muted();
        sion_native_audio::set_device_capture_allowed(allowed);
        #[cfg(feature = "local-inference")]
        sion_asr::note_native_mic_enabled(allowed);
        let mut state = self.state.lock_or_recover();
        state.muted = controls.capture_muted();
        state.deafened = controls.deafened;
        if !allowed {
            state.local_speaking = false;
        }
        let _ = self
            .events
            .try_send(Event::Voice(VoiceEvent::State(state.clone())));
    }

    pub fn play_cue(&self, cue: crate::cues::Cue) {
        self.play_cue_detail(cue, None);
    }

    /// Comme [`Self::play_cue`], en ajoutant l'identité du pair et/ou la raison
    /// LiveKit aux lignes « demandé » / « refusé ».
    pub fn play_cue_detail(&self, cue: crate::cues::Cue, detail: Option<&str>) {
        let deafened = self
            .controls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .deafened;
        let preferences = self.preferences.lock().unwrap_or_else(|e| e.into_inner());
        self.cues.play_with_detail(cue, &preferences, deafened, detail);
    }

    /// Quitte le salon (commande locale, éjection, déconnexion) : plus aucun
    /// départ de pair n'est en attente.
    fn reset_anti_rebond(&self) {
        self.anti_rebond.lock_or_recover().reset();
    }

    /// L'overlay des curseurs des spectateurs n'existe que si le réglage est
    /// actif **et** qu'un partage tourne chez nous : aucune fenêtre
    /// permanente (contrainte mémoire du projet). Appelé à chaque transition
    /// (début/arrêt de partage, changement du réglage en cours de partage).
    fn sync_cursor_overlay(&self) {
        #[cfg(all(feature = "native-voice", not(target_os = "android")))]
        {
            let enabled = self
                .preferences
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .share_cursor_overlay;
            let sharing = self
                .state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .sharing;
            if overlay_visible(enabled, sharing) {
                if crate::cursor_overlay::cursor_overlay_open() {
                    log::info!("[Sion][partage] overlay des curseurs ouvert");
                } else {
                    log::warn!(
                        "[Sion][partage] overlay des curseurs demandé mais hôte indisponible"
                    );
                }
            } else {
                #[cfg(all(feature = "native-voice", not(target_os = "android")))]
                if crate::cursor_overlay::cursor_overlay_is_open() {
                    log::info!("[Sion][partage] overlay des curseurs fermé");
                }
                crate::cursor_overlay::cursor_overlay_close();
            }
        }
    }

    /// `rejoindre_voix` publie l'appartenance avec muet et sourd à faux. Un
    /// micro déjà coupé en entrant (sourdine gardée d'un appel à l'autre,
    /// retour automatique au démarrage) n'était annoncé qu'au changement
    /// suivant : les autres voyaient un micro ouvert, le nôtre affichait muet.
    /// La reprise après coupure fait déjà la même chose ; l'AFK, lui, part
    /// déjà de `connect` avec l'état réel.
    async fn announce_controls_after_join(&self) {
        let (muted, deafened) = {
            let controls = self.controls.lock_or_recover();
            (controls.capture_muted(), controls.deafened)
        };
        if muted || deafened {
            log::info!("[Sion][vocal] entrée dans l'appel : muet={muted} sourd={deafened} annoncés");
            self.apply_controls().await;
        }
    }

    /// L'AFK (`sion-afk`) nous décrit : coupé pour nous-mêmes (les pistes
    /// audio ne sont plus reçues), jamais la vidéo ni nos publications. Tauri
    /// l'annonce à la connexion, à chaque bascule et par battement de 30 s.
    async fn publish_afk(&self, changed: bool) {
        let deafened = self.controls.lock_or_recover().deafened;
        if changed {
            log::info!("[Sion][vocal] AFK tx deafened={deafened}");
        } else {
            log::debug!("[Sion][vocal] AFK tx (battement) deafened={deafened}");
        }
        let _ = self
            .publish("sion-afk", json!({ "deafened": deafened }))
            .await;
    }

    /// Paquets de spectateur reçus : ceux qui visent NOTRE partage alimentent
    /// l'overlay natif du partageur, comme `forward_cursor_to_overlay` du
    /// client Tauri. Un masquage sans cible efface tout.
    #[cfg(all(feature = "native-voice", not(target_os = "android")))]
    fn push_cursor_to_overlay(
        &self,
        topic: &str,
        data: &Value,
        sender: &str,
        name: Option<&str>,
        coords: Option<(f32, f32)>,
    ) {
        if !crate::cursor_overlay::cursor_overlay_is_open() {
            return;
        }
        let untargeted_expire = topic == "sion-cursor"
            && data["expire"] == true
            && data["t"].as_str().is_none();
        let cible = data["t"].as_str();
        if !untargeted_expire && !self.overlay_target_is_me(cible) {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if data["expire"] == true {
            crate::cursor_overlay::cursor_overlay_clear(sender.to_owned());
            return;
        }
        if topic == "sion-cursor-click" && data["click"] == true {
            if let Some((x, y)) = coords {
                crate::cursor_overlay::cursor_overlay_push_click(
                    sender.to_owned(),
                    x,
                    y,
                    now + 800,
                );
            }
            return;
        }
        if let (Some((x, y)), Some(name)) = (coords, name) {
            crate::cursor_overlay::cursor_overlay_push(
                sender.to_owned(),
                name.to_owned(),
                x,
                y,
                now + 5_000,
            );
        }
    }

    #[cfg(all(feature = "native-voice", not(target_os = "android")))]
    fn overlay_target_is_me(&self, target: Option<&str>) -> bool {
        let Some(target) = target else {
            return false;
        };
        self.own_identity.lock_or_recover().as_deref() == Some(target)
    }

    async fn emit(&self, event: VoiceEvent) {
        let _ = self.events.send(Event::Voice(event)).await;
    }

    /// Enregistre une coupure en attente du délai de grâce pour cette identité
    /// LiveKit et rend son jeton. Appelé synchroniquement à la réception de
    /// `ParticipantDisconnected`, avant toute lecture réseau : ainsi une
    /// reconnexion immédiate ne peut pas passer avant l'enregistrement.
    fn ouvrir_attente_temoin(&self, identite: &str) -> u64 {
        self.temoins_en_attente.lock_or_recover().ouvrir(identite)
    }

    /// La même identité (user + appareil) est réapparue dans LiveKit : annule
    /// la publication différée de son témoin. Un autre appareil du même
    /// utilisateur ne touche pas l'attente.
    fn annuler_attente_temoin(&self, identite: &str) {
        let annulee = self.temoins_en_attente.lock_or_recover().annuler(identite);
        if annulee {
            log::info!("[Sion][vocal] témoin annulé : {identite} est revenue pendant la grâce");
        }
    }

    /// Vrai si cette coupure attend encore son délai de grâce (ni annulée par
    /// une reconnexion, ni remplacée par une coupure plus récente).
    fn attente_temoin_ouverte(&self, identite: &str, jeton: u64) -> bool {
        self.temoins_en_attente
            .lock_or_recover()
            .en_attente(identite, jeton)
    }

    /// Retire l'attente si c'est encore celle de ce jeton.
    fn clore_attente_temoin(&self, identite: &str, jeton: u64) {
        self.temoins_en_attente
            .lock_or_recover()
            .clore(identite, jeton);
    }

    /// Annule toutes les attentes de témoin : une coupure locale probable
    /// (plusieurs pairs partis ensemble) rend tous les « départs » suspects.
    fn annuler_toutes_attentes_temoin(&self, raison: &str) {
        let n = self.temoins_en_attente.lock_or_recover().vider();
        if n > 0 {
            log::info!("[Sion][vocal] {n} témoin(s) annulé(s) : {raison}");
        }
    }

    /// Note un événement de connexion de NOTRE session LiveKit. Il bloque
    /// toute publication de témoin dans sa fenêtre : les pairs qui ont
    /// « disparu » à ce moment-là sont partis de notre vue, pas de l'appel.
    fn noter_evenement_connexion(&self) {
        *self.dernier_evenement_connexion.lock_or_recover() = Some(Instant::now());
    }

    /// Vrai si notre session a connu un événement de connexion dans la
    /// fenêtre `[coupure - 10 s, maintenant]`.
    fn coupure_locale_recente(&self, debut_coupure: Instant) -> bool {
        let dernier = *self.dernier_evenement_connexion.lock_or_recover();
        crate::call_witness::evenement_local_dans_fenetre(dernier, debut_coupure)
    }

    /// Note la déconnexion d'un pair et rend `true` si elle complète la
    /// signature d'une coupure locale (au moins deux pairs distincts partis à
    /// moins de 3 s d'intervalle).
    fn noter_deconnexion_pair(&self, identite: &str) -> bool {
        let maintenant = Instant::now();
        let mut recentes = self.deconnexions_recentes.lock_or_recover();
        recentes.retain(|(_, instant)| {
            maintenant.duration_since(*instant) <= crate::call_witness::FENETRE_COUPURE_LOCALE
        });
        recentes.push((identite.to_owned(), maintenant));
        crate::call_witness::coupure_locale_signature(&recentes)
    }

    /// Un pair est revenu : sa déconnexion ne compte plus dans la signature
    /// d'une coupure locale pour les départs suivants.
    fn oublier_deconnexion_pair(&self, identite: &str) {
        self.deconnexions_recentes
            .lock_or_recover()
            .retain(|(id, _)| id != identite);
    }

    /// Un pair vient d'être coupé par LiveKit : publie un témoin qui invalide
    /// sa déclaration `call.member`, après le délai de grâce `GRACE_TEMOIN`.
    /// Une reconnexion de la même identité ou la fin de la session vocale
    /// pendant ce délai annule la publication. Les non-élus attendent
    /// `ATTENTE_AUTRE_PUBLIEUR` de plus, puis relisent l'état. Échec de
    /// publication (droits, réseau) : cache local, sans erreur utilisateur.
    #[allow(clippy::too_many_arguments)]
    async fn observer_deconnexion(
        self: &Arc<Self>,
        identite: &str,
        raison: &str,
        connectes: &[String],
        mon_identite: &str,
        left_ts: i64,
        generation: u64,
        jeton: u64,
        room: Arc<Room>,
        debut_coupure: Instant,
        pairs_partis_ensemble: bool,
    ) {
        let Some((user_id, device_id)) = crate::call_witness::identite_decomposee(identite) else {
            self.clore_attente_temoin(identite, jeton);
            return;
        };
        let Some(salon) = self.state.lock_or_recover().room.clone() else {
            self.clore_attente_temoin(identite, jeton);
            return;
        };
        let declarations = match self.core.declarations_appel(&salon).await {
            Ok(declarations) => declarations,
            Err(error) => {
                log::warn!("[Sion][vocal] témoin : déclarations illisibles dans {salon} : {error}");
                self.clore_attente_temoin(identite, jeton);
                return;
            }
        };
        // Plusieurs appareils : viser celui dont l'identité LiveKit porte l'id.
        let Some(declaration) = declarations
            .iter()
            .find(|d| d.user_id == user_id && d.device_id == device_id)
        else {
            self.clore_attente_temoin(identite, jeton);
            return;
        };
        // Heure de la coupure, prise à la réception de l'événement — pas après
        // la lecture des déclarations : un B reconnecté entre-temps aurait
        // réécrit sa déclaration APRÈS ce `left_ts` et ne doit pas être masqué.
        let temoin = crate::call_witness::TemoinLocal {
            salon: salon.clone(),
            state_key: declaration.state_key.clone(),
            user_id: user_id.clone(),
            device_id: device_id.clone(),
            membership_ts: declaration.membership_ts,
            left_ts,
        };
        let contenu = json!({
            "user_id": temoin.user_id.clone(),
            "device_id": temoin.device_id.clone(),
            "membership_ts": temoin.membership_ts,
            "left_ts": temoin.left_ts,
            "reason": raison,
        });
        // Élection figée à la coupure : l'élu publie après la grâce, les autres
        // lui laissent en plus le temps de publier avant de relire l'état.
        let est_elu = crate::call_witness::elu(connectes, mon_identite)
            .is_some_and(|elu| elu == mon_identite);
        let delai = if est_elu {
            crate::call_witness::GRACE_TEMOIN
        } else {
            crate::call_witness::GRACE_TEMOIN + crate::call_witness::ATTENTE_AUTRE_PUBLIEUR
        };
        tokio::time::sleep(delai).await;
        let reconnecte = !self.attente_temoin_ouverte(identite, jeton);
        let session_active = generation == self.generation.load(Ordering::Acquire);
        let coupure_locale = pairs_partis_ensemble || self.coupure_locale_recente(debut_coupure);
        match crate::call_witness::suite_apres_grace(reconnecte, session_active, coupure_locale) {
            crate::call_witness::SuiteTemoin::Publier => {}
            crate::call_witness::SuiteTemoin::AnnulerReconnexion => {
                if pairs_partis_ensemble || self.coupure_locale_recente(debut_coupure) {
                    log::info!(
                        "[Sion][vocal] témoin non publié pour {} ({}) : coupure locale de notre session LiveKit (attente annulée)",
                        temoin.user_id,
                        temoin.device_id
                    );
                } else {
                    log::info!(
                        "[Sion][vocal] témoin non publié pour {} ({}) : revenue pendant la grâce",
                        temoin.user_id,
                        temoin.device_id
                    );
                }
                self.clore_attente_temoin(identite, jeton);
                return;
            }
            crate::call_witness::SuiteTemoin::AnnulerCoupureLocale => {
                log::info!(
                    "[Sion][vocal] témoin non publié pour {} ({}) : coupure locale de notre session LiveKit (reconnexion/reprise ou pairs partis ensemble)",
                    temoin.user_id,
                    temoin.device_id
                );
                self.clore_attente_temoin(identite, jeton);
                return;
            }
            crate::call_witness::SuiteTemoin::AnnulerSession => {
                log::info!(
                    "[Sion][vocal] témoin non publié pour {} ({}) : session vocale quittée",
                    temoin.user_id,
                    temoin.device_id
                );
                self.clore_attente_temoin(identite, jeton);
                return;
            }
        }
        // Source de vérité directe : si l'identité est revenue dans le SFU
        // pendant la grâce sans que `ParticipantConnected` nous soit parvenu
        // (reprise de session LiveKit), il n'y a rien à masquer.
        if room
            .remote_participants()
            .keys()
            .any(|presente| presente.as_str() == identite)
        {
            log::info!(
                "[Sion][vocal] témoin non publié pour {} ({}) : présent dans LiveKit à la fin de la grâce",
                temoin.user_id,
                temoin.device_id
            );
            self.clore_attente_temoin(identite, jeton);
            return;
        }
        // La déclaration porte `com.sion.delayed_leave` : son client a déposé
        // un départ différé MSC4140, le serveur écrira `{}` lui-même. Publier
        // un témoin en plus masquerait une déclaration que le serveur va
        // retirer de toute façon — et donnerait à un tiers un droit qu'il n'a
        // pas. Le cache local garde, lui, son effet immédiat pour l'affichage.
        if !crate::call_witness::doit_temoigner(declaration.depart_differe) {
            log::info!(
                "[Sion][vocal] témoin non publié pour {} ({}) : départ différé MSC4140 déposé",
                temoin.user_id,
                temoin.device_id
            );
            self.emit(VoiceEvent::TemoinLocal(temoin.clone())).await;
            self.clore_attente_temoin(identite, jeton);
            return;
        }
        // Dernière barrière : un événement de connexion local peut être arrivé
        // pendant la lecture de l'état existant (publication des non-élus).
        if pairs_partis_ensemble || self.coupure_locale_recente(debut_coupure) {
            log::info!(
                "[Sion][vocal] témoin non publié pour {} ({}) : coupure locale de notre session LiveKit (avant publication)",
                temoin.user_id,
                temoin.device_id
            );
            self.clore_attente_temoin(identite, jeton);
            return;
        }
        if est_elu {
            self.publier_temoin(&temoin, contenu).await;
        } else {
            let existant = self.temoin_existant(&temoin.salon, &temoin.state_key).await;
            if crate::call_witness::doit_publier(existant.as_ref(), temoin.left_ts) {
                self.publier_temoin(&temoin, contenu).await;
            }
        }
        self.clore_attente_temoin(identite, jeton);
    }

    /// Un témoin de départ publié contre NOTRE déclaration, après sa dernière
    /// écriture, la masque partout : on la réécrit aussitôt par le même chemin
    /// que le renouvellement périodique (`Etat::annoncer`). Une fois par
    /// témoin (`deja`), depuis le runtime Tokio du service.
    async fn reparer_temoin(
        &self,
        salon: &str,
        user_id: &str,
        device_id: &str,
        deja: &mut Option<i64>,
    ) {
        let Ok(declarations) = self.core.declarations_appel(salon).await else {
            return;
        };
        let Some(ma) = declarations
            .iter()
            .find(|d| d.user_id == user_id && d.device_id == device_id)
        else {
            return;
        };
        let Ok(temoins) = self
            .core
            .etats(salon, sion_matrix::TYPE_TEMOIN_APPEL)
            .await
        else {
            return;
        };
        let Some(left_ts) = crate::call_witness::reparation_necessaire(
            &ma.state_key,
            ma.origin_server_ts,
            &temoins,
            *deja,
        ) else {
            return;
        };
        if self.core.annoncer_voix().await {
            *deja = Some(left_ts);
            log::info!("[Sion][vocal] témoin contre moi, déclaration réécrite");
        }
    }

    /// Contenu du témoin déjà écrit à cette clé, s'il existe.
    async fn temoin_existant(&self, salon: &str, cle: &str) -> Option<Value> {
        self.core
            .etats(salon, sion_matrix::TYPE_TEMOIN_APPEL)
            .await
            .ok()?
            .into_iter()
            .find(|etat| etat.state_key == cle)
            .map(|etat| etat.content)
    }

    /// Publie le témoin ; en cas d'échec (403, réseau…), le garde en local.
    async fn publier_temoin(&self, temoin: &crate::call_witness::TemoinLocal, contenu: Value) {
        match self
            .core
            .envoyer_etat(
                &temoin.salon,
                sion_matrix::TYPE_TEMOIN_APPEL,
                &temoin.state_key,
                contenu,
            )
            .await
        {
            Ok(()) => log::info!(
                "[Sion][vocal] témoin publié pour {} ({}) dans {}",
                temoin.user_id,
                temoin.device_id,
                temoin.salon
            ),
            Err(error) => {
                log::warn!(
                    "[Sion][vocal] témoin non publié pour {} ({}) dans {} : {error} — repli cache local",
                    temoin.user_id,
                    temoin.device_id,
                    temoin.salon
                );
                self.emit(VoiceEvent::TemoinLocal(temoin.clone())).await;
            }
        }
    }
    /// Rétracte les témoins qui masquent un pair POURTANT présent dans
    /// LiveKit : le porteur est dans l'appel, la déclaration est valide, le
    /// témoin est faux (il vise une coupure qui n'en était pas une). N'importe
    /// quel client GPUI connecté peut le faire ; l'élection est celle de la
    /// publication (plus petit user id), les autres attendent puis relisent.
    /// Le contenu de rétractation n'a PAS de `left_ts` : le moteur l'ignore,
    /// et les clients Tauri (qui ne s'auto-réparent pas) redeviennent corrects.
    /// Une seule écriture par témoin (`deja` : clé d'état -> left_ts).
    async fn retracter_temoins(
        &self,
        salon: &str,
        mon_identite: &str,
        room: &Room,
        deja: &mut HashMap<String, i64>,
    ) {
        let presentes: Vec<String> = room
            .remote_participants()
            .keys()
            .map(|identite| identite.as_str().to_owned())
            .collect();
        if presentes.is_empty() {
            return;
        }
        let Ok(declarations) = self.core.declarations_appel(salon).await else {
            return;
        };
        let Ok(temoins) = self
            .core
            .etats(salon, sion_matrix::TYPE_TEMOIN_APPEL)
            .await
        else {
            return;
        };
        let Some((moi, _)) = crate::call_witness::identite_decomposee(mon_identite) else {
            return;
        };
        let retractations = crate::call_witness::retractations_necessaires(
            &declarations,
            &temoins,
            &presentes,
            &moi,
        );
        let elu = crate::call_witness::elu(&presentes, mon_identite);
        for retractation in retractations {
            if deja.get(&retractation.state_key) == Some(&retractation.left_ts) {
                continue;
            }
            if elu.as_deref() != Some(mon_identite) {
                // L'élu a la priorité : on lui laisse le temps d'écrire, puis
                // on relit l'état avant d'agir à sa place.
                tokio::time::sleep(crate::call_witness::ATTENTE_AUTRE_PUBLIEUR).await;
                let Ok(actuels) = self
                    .core
                    .etats(salon, sion_matrix::TYPE_TEMOIN_APPEL)
                    .await
                else {
                    continue;
                };
                let encore = actuels.iter().any(|etat| {
                    crate::call_witness::temoin_encore_actif(
                        etat,
                        &retractation.state_key,
                        retractation.left_ts,
                    )
                });
                if !encore {
                    deja.insert(retractation.state_key.clone(), retractation.left_ts);
                    continue;
                }
            }
            let contenu = json!({
                "retracted": true,
                "retracted_ts": self.core.maintenant_serveur(),
                "retracted_by": moi,
                "user_id": retractation.user_id,
                "device_id": retractation.device_id,
            });
            match self
                .core
                .envoyer_etat(
                    salon,
                    sion_matrix::TYPE_TEMOIN_APPEL,
                    &retractation.state_key,
                    contenu,
                )
                .await
            {
                Ok(()) => {
                    deja.insert(retractation.state_key.clone(), retractation.left_ts);
                    log::info!(
                        "[Sion][vocal] témoin rétracté pour {} ({}) dans {}",
                        retractation.user_id,
                        retractation.device_id,
                        salon
                    );
                    // Le cache local de secours ne doit pas continuer à masquer
                    // ce pair si notre propre publication avait échoué.
                    self.emit(VoiceEvent::TemoinOublie {
                        salon: salon.to_owned(),
                        user_id: retractation.user_id,
                        device_id: retractation.device_id,
                    })
                    .await;
                }
                Err(error) => log::warn!(
                    "[Sion][vocal] témoin non rétracté pour {} ({}) dans {} : {error}",
                    retractation.user_id,
                    retractation.device_id,
                    salon
                ),
            }
        }
    }

    async fn change<T>(&self, apply: impl FnOnce(&mut VoiceSnapshot) -> T) -> T {
        let (snapshot, result) = {
            let mut state = self.state.lock_or_recover();
            let previous = state.clone();
            let result = apply(&mut state);
            // LiveKit can report audio levels repeatedly while the same people
            // keep speaking. The UI displays identities, not those levels.
            if *state == previous {
                return result;
            }
            (state.clone(), result)
        };
        self.emit(VoiceEvent::State(snapshot)).await;
        result
    }

    async fn execute(self: &Arc<Self>, command: VoiceCommand, generation: u64) -> Result<()> {
        match command {
            VoiceCommand::ParticipantVolumes(_) => self.apply_participant_volumes().await,
            VoiceCommand::SharePreferences(_) => self.sync_cursor_overlay(),
            VoiceCommand::ApplyShare => self.apply_share().await?,
            VoiceCommand::ShareVideoVisible(key, visible) => {
                self.set_video_visible(key, visible).await
            }
            VoiceCommand::ModerationEvent(event) => {
                self.moderation_event(event, generation).await?
            }
            VoiceCommand::Join(room) => {
                let result = self.join(room.clone(), generation).await;
                self.fin_join(&room, generation, &result).await;
                if result.is_ok()
                    && self.state.lock_or_recover().room.as_deref() == Some(room.as_str())
                {
                    self.announce_controls_after_join().await;
                }
                result?
            }
            VoiceCommand::RepriseAttempt(room) => {
                let result = self.join(room.clone(), generation).await;
                let ok = result.is_ok()
                    && self.state.lock_or_recover().room.as_deref() == Some(room.as_str());
                match &result {
                    Ok(()) if ok => {
                        // Tauri remet la sourdine après la reprise ; le micro
                        // a déjà été publié muet par `connect`.
                        self.apply_controls().await;
                        self.publish_afk(true).await;
                        self.arreter_reprise("salon rejoint");
                    }
                    Ok(()) => {}
                    Err(error) => {
                        log::warn!(
                            "[Sion][voix] reconnexion : essai échoué pour {room} ({error:#})"
                        );
                        // Réessayer ne lèverait pas ce refus (service audio
                        // absent, accès refusé) : on le dit une fois.
                        if echec_connexion_definitif(error) {
                            self.arreter_reprise("échec définitif");
                            self.emit(VoiceEvent::Error(format!("{error:#}"))).await;
                        }
                    }
                }
                self.noter_resultat_reprise(ok);
            }
            VoiceCommand::CancelReprise => {}
            VoiceCommand::Leave | VoiceCommand::ConnectionLost => {
                let _transition = self.transition.lock().await;
                self.leave_inner().await;
            }
            VoiceCommand::Deafen(_) => {
                self.apply_controls().await;
                // Annonce AFK immédiate, comme `voice_native_set_deafened`.
                self.publish_afk(true).await;
            }
            VoiceCommand::Mute(_) | VoiceCommand::Push(_) => self.apply_controls().await,
            VoiceCommand::Share => self.toggle_share().await?,
            VoiceCommand::ShareFirstFrame(id) => {
                self.publish_share_after_first_frame(id).await?
            }
            VoiceCommand::ShareFailed(id) | VoiceCommand::ShareTimedOut(id) => {
                let timed_out = matches!(command, VoiceCommand::ShareTimedOut(_));
                let current = self
                    .session
                    .lock()
                    .await
                    .as_ref()
                    .and_then(|session| session.capture.as_ref())
                    .is_some_and(|capture| capture.id == id);
                if current {
                    self.toggle_share().await?;
                    if timed_out {
                        // Sur Linux, le sélecteur est celui du portail : le
                        // message explique comment débloquer un portail muet.
                        #[cfg(target_os = "linux")]
                        anyhow::bail!(t("gpui.ui.share_selector_never_answered_portal"));
                        #[cfg(not(target_os = "linux"))]
                        anyhow::bail!(t("gpui.ui.share_selector_never_answered"));
                    }
                    anyhow::bail!(t("gpui.ui.screen_sharing_was_canceled_or_interrupted"));
                }
            }
            VoiceCommand::Camera => {
                // Alias transitoire pour l'UI encore branchée sur l'ancien
                // geste : ne publie jamais. Une caméra active s'arrête ; sinon
                // on demande l'aperçu privé. Passe par les intentions, donc
                // par le même jeton et le même arrêt immédiat que la modale.
                match crate::camera_state::camera_intent(self.camera_status().phase) {
                    crate::camera_state::CameraIntent::Stop => self.camera_stop_intent(0),
                    crate::camera_state::CameraIntent::Preview => self.camera_preview_intent(None),
                }
            }
            VoiceCommand::CameraPreviewStart {
                device,
                attempt,
                session,
            } => self.camera_preview_start(device, attempt, session).await?,
            VoiceCommand::CameraPublish { attempt, session } => {
                self.camera_publish(attempt, session).await?
            }
            VoiceCommand::CameraDevices => {
                let devices = tokio::task::spawn_blocking(crate::camera::devices).await;
                match devices {
                    Ok(Ok(list)) => {
                        self.emit(VoiceEvent::CameraDevices(list)).await;
                    }
                    Ok(Err(error)) => {
                        self.emit(VoiceEvent::CameraDevices(Vec::new())).await;
                        log::warn!("[Sion][caméra] énumération dédiée échouée : {error:?}");
                    }
                    Err(error) => {
                        self.emit(VoiceEvent::CameraDevices(Vec::new())).await;
                        log::warn!("[Sion][caméra] énumération dédiée interrompue : {error:?}");
                    }
                }
            }
            VoiceCommand::CameraStop { attempt } => {
                // Intercepté dans `dispatch` : jamais mis en file.
                self.camera_stop_intent(attempt);
            }
            VoiceCommand::CameraPreview(device) => {
                // Intercepté dans `dispatch` : jamais mis en file.
                self.camera_preview_intent(device);
            }
            VoiceCommand::CameraEffects { version, settings } => {
                // Le contrôle de version, la configuration et le commit se
                // font sous le verrou de l'autorité, sur un job bloquant :
                // une réponse périmée n'enregistre jamais rien et une
                // capture concurrente relit la même vérité.
                let authority = self.camera_effects.clone();
                let control = crate::camera_effects::control();
                let outcome = tokio::task::spawn_blocking(move || {
                    authority.apply(control.as_ref(), version, settings)
                })
                .await?;
                match outcome {
                    crate::camera_effects_service::ApplyOutcome::Applied(effective) => {
                        // La nouvelle révision est déjà installée : réveiller
                        // l'aperçu sans attendre la prochaine image, sinon une
                        // caméra lente garde une copie de l'ancienne révision.
                        self.notify_camera_preview();
                        self.emit(VoiceEvent::CameraEffectsApplied {
                            version,
                            settings: effective.settings,
                        })
                        .await;
                    }
                    crate::camera_effects_service::ApplyOutcome::Stale
                    | crate::camera_effects_service::ApplyOutcome::Superseded => {}
                    crate::camera_effects_service::ApplyOutcome::Failed(error) => {
                        // Rien n'est enregistré : l'UI revient à la dernière
                        // configuration réellement appliquée.
                        self.emit(VoiceEvent::CameraEffectsFailed { version, error })
                            .await;
                    }
                }
            }
            VoiceCommand::CameraEffectsStatus => {
                let status = tokio::task::spawn_blocking(|| {
                    let control = crate::camera_effects::control();
                    let status = control.status.lock_or_recover();
                    (status.ready, status.error.clone())
                })
                .await?;
                self.emit(VoiceEvent::CameraEffectsStatus {
                    ready: status.0,
                    error: status.1,
                })
                .await;
            }
            VoiceCommand::CameraFailed(token) => self.camera_capture_failed(token).await?,
            VoiceCommand::Devices(_) => {
                let preferences = self.preferences.lock_or_recover().clone();
                configure_processing(&preferences);
                if let Some(session) = self.session.lock().await.as_mut() {
                    let requested = [
                        preferences.input_device.clone(),
                        preferences.output_device.clone(),
                    ];
                    if requested != session.audio_selection {
                        let audio = session.audio.clone();
                        let old = session.audio_selection.clone();
                        let next = preferences.clone();
                        session.audio_selection = tokio::task::spawn_blocking(move || {
                            configure_devices(&audio, &next, Some(&old))
                        })
                        .await??;
                    }
                    settings::update_quality(session, &preferences.audio_quality).await?;
                }
                self.update_meter_devices(&preferences).await?;
                // Les effets caméra ont leur propre commande versionnée
                // (`CameraEffects`) : `Devices` ne les applique plus, pour
                // qu'une seule logique possède la configuration effective.
                self.apply_controls().await;
            }
            VoiceCommand::Enumerate => {
                let devices = tokio::task::spawn_blocking(|| -> Result<Value> {
                    let audio = ouvrir_audio()?;
                    let mut devices = audio_device_list(&audio);
                    devices["camera"] = json!(crate::camera::devices().unwrap_or_default());
                    Ok(devices)
                })
                .await??;
                self.emit(VoiceEvent::Devices(devices)).await;
            }
            VoiceCommand::AudioSettings(active) => self.set_audio_settings(active).await?,
            VoiceCommand::Sound(sound) => {
                let played = self.play_sound(&sound.mxc_url, sound.gain as f32).await?;
                // Durée annoncée : celle réellement lue quand la lecture l'a
                // mesurée, sinon la métadonnée du board (repli 3 s), comme
                // `measuredMs ?? s.duration` puis `resolveBadgeDurationMs`.
                let metadata = sound
                    .duration
                    .and_then(|duration| u64::try_from(duration).ok())
                    .unwrap_or(0);
                let duration = announced_sound_badge_ms(played, metadata);
                let emoji = sound
                    .emoji
                    .clone()
                    .filter(|emoji| !emoji.trim().is_empty())
                    .unwrap_or_else(|| "🔊".to_owned());
                self.publish("sion-soundboard", json!({ "mxc": sound.mxc_url, "emoji": emoji, "duration": duration, "gain": sound.gain })).await?;
                // Badge local après envoi réussi seulement : LiveKit ne renvoie
                // pas le paquet à son émetteur (`voice_native.rs:2890`).
                if let Some(identity) = self.local_identity() {
                    self.show_sound_badge(&identity, &emoji, duration, generation)
                        .await;
                }
                self.emit(VoiceEvent::Played {
                    event: sound.event_id,
                    meme: false,
                })
                .await;
            }
            VoiceCommand::Meme(meme) => {
                if self.allow_meme("local") {
                    let request = self.reserve_meme(generation);
                    let sender = self
                        .session
                        .lock()
                        .await
                        .as_ref()
                        .map(|session| {
                            let local = session.room.local_participant();
                            let identity = local.identity().to_string();
                            self.display_name(&identity, &local.name())
                        })
                        .unwrap_or_else(|| "Moi".into());
                    let service = self.clone();
                    let source = meme.mxc_url.clone();
                    let gain = meme.gain as f32;
                    // Do not hold the command worker during a download. All
                    // receivers can start fetching at the same time as us.
                    if let Some(request) = request {
                        self.runtime.spawn(async move {
                            if let Err(error) = service
                                .play_meme(request, &source, gain, sender, generation)
                                .await
                            {
                                service.emit(VoiceEvent::Error(error.to_string())).await;
                            }
                        });
                    }
                    let announced = meme
                        .duration_ms
                        .unwrap_or(MEME_BADGE_MAX_MS as i64)
                        .min(MEME_BADGE_MAX_MS as i64);
                    self.publish("sion-memeboard", json!({ "mxc": meme.mxc_url, "emoji": "🎬", "duration": announced, "gain": meme.gain })).await?;
                    // Mème local : badge 🎬 après l'envoi réussi, avec la durée
                    // annoncée (plafonnée à 10 s), comme l'écho de Tauri.
                    if let Some(identity) = self.local_identity() {
                        self.show_sound_badge(
                            &identity,
                            "🎬",
                            u64::try_from(announced).unwrap_or(0),
                            generation,
                        )
                        .await;
                    }
                    self.emit(VoiceEvent::Played {
                        event: meme.event_id,
                        meme: true,
                    })
                    .await;
                } else {
                    anyhow::bail!(t("gpui.ui.wait_a_few_seconds_before_playing_another_meme"));
                }
            }
            VoiceCommand::TranscriptionArmed {
                room,
                armed,
                preferences,
            } => {
                self.set_transcription(room, armed, preferences, generation)
                    .await?;
            }
            VoiceCommand::TranscriptSession(_event) => {
                #[cfg(feature = "local-inference")]
                self.apply_transcript_session(_event).await?;
            }
            VoiceCommand::TranscriptMarkerV2(_event) => {
                #[cfg(feature = "local-inference")]
                self.apply_transcript_marker_v2(_event).await?;
            }
            VoiceCommand::EndTranscriptSession { room, session } => {
                #[cfg(feature = "local-inference")]
                self.end_transcript_session(room, session).await?;
                #[cfg(not(feature = "local-inference"))]
                {
                    let _ = (room, session);
                }
            }
            VoiceCommand::TranscriptJoinRequest { room, session } => {
                #[cfg(feature = "local-inference")]
                self.request_transcript_join(room, session, generation).await?;
                #[cfg(not(feature = "local-inference"))]
                {
                    let _ = (room, session);
                }
            }
            VoiceCommand::TranscriptJoinOffer(event) => {
                #[cfg(feature = "local-inference")]
                self.transcript_join_offer(event, generation).await?;
                #[cfg(not(feature = "local-inference"))]
                {
                    let _ = event;
                }
            }
            VoiceCommand::TranscriptInvitesReevaluate => {
                #[cfg(feature = "local-inference")]
                self.reevaluate_transcript_invites().await?;
            }
        }
        Ok(())
    }

    /// Chemin commun d'une session de transcription : écho Matrix authentifié
    /// ou ACK local d'un `end` que nous venons de publier. `Sessions::absorb`
    /// rend `Ignored` sur un id déjà terminé, donc l'arrêt local n'est joué
    /// qu'une fois et un écho ne relance ni envoi ni bascule.
    #[cfg(feature = "local-inference")]
    async fn apply_transcript_session(
        self: &Arc<Self>,
        event: sion_matrix::EvenementSion,
    ) -> Result<()> {
        let room = self.state.lock_or_recover().room.clone();
        // Garde salon : un événement d'un autre salon (ou reçu après un
        // départ) ne touche ni la session ni le moteur.
        if room.as_deref() != Some(&event.salon) {
            return Ok(());
        }
        let Some(parsed) = transcript_session_event(&event) else {
            return Ok(());
        };
        // Une session v2 liée est autoritaire : les marqueurs v1 d'un ancien
        // client ne doivent pas basculer le moteur dans le salon vocal.
        if !crate::transcription::legacy_session_allowed(&self.v2_sessions.lock_or_recover()) {
            log::info!("[Sion][transcribe] marqueur v1 ignoré : session v2 liée");
            return Ok(());
        }
        let now = chrono::Utc::now().timestamp_millis();
        let change = self
            .transcript_sessions
            .lock_or_recover()
            .absorb(&parsed, now);
        match change {
            crate::transcription::SessionChange::Ignored => {}
            crate::transcription::SessionChange::Started => {
                self.transcript_proposed
                    .store(false, Ordering::Release);
                let armed = self
                    .state
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .transcription_armed;
                log::info!(
                    "[Sion][transcribe] session adoptée : armé={armed}, moteur recalculé"
                );
                // Recalcul immédiat : une session active suffit, même sans
                // aucun pair armé (Tauri `startEngine`).
                self.update_transcription().await?;
            }
            crate::transcription::SessionChange::Ended => {
                self.transcript_proposed
                    .store(false, Ordering::Release);
                let was_active = {
                    let state = self
                        .state
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    state.transcription_armed || state.transcribing
                };
                if was_active {
                    self.change(|state| state.transcription_armed = false)
                        .await;
                    if self
                        .publish("sion-transcribe-arm", json!({ "armed": false }))
                        .await
                        .is_err()
                    {
                        log::warn!("[Sion][transcribe] désarmement non publié");
                    }
                }
                log::info!(
                    "[Sion][transcribe] session terminée : participation locale arrêtée"
                );
                // Arrêter le moteur avant de considérer la session close :
                // `stop` ferme aussi la publication et joint le fil, donc
                // aucun segment postérieur à la fin n'est émis.
                self.update_transcription().await?;
            }
        }
        Ok(())
    }

    /// Marqueur v2 du salon vocal : le premier `link` (ordre serveur) devient
    /// la session autoritaire ; un `end` de cet id arrête le moteur. Notre
    /// proposition perdante publie un `end superseded` et n'écrit rien dans
    /// le salon vocal.
    #[cfg(feature = "local-inference")]
    async fn apply_transcript_marker_v2(
        self: &Arc<Self>,
        event: sion_matrix::EvenementSion,
    ) -> Result<()> {
        let room = self.state.lock_or_recover().room.clone();
        if room.as_deref() != Some(event.salon.as_str()) {
            return Ok(());
        }
        let Some(marker) = crate::transcription::parse_v2_marker(&event) else {
            return Ok(());
        };
        let order = (event.ts, event.event_id.clone());
        let change = self.v2_sessions.lock_or_recover().absorb(&marker, order);
        match change {
            crate::transcription::V2Change::Ignored => {}
            crate::transcription::V2Change::Start => {
                log::info!(
                    "[Sion][transcribe] start v2 vu (id {}, salon {})",
                    marker.id,
                    event.salon
                );
            }
            crate::transcription::V2Change::Linked => {
                self.transcript_proposed.store(false, Ordering::Release);
                // Notre proposition a été adoptée comme lien : ce salon porte
                // l'historique et ne sera plus jamais abandonné automatiquement.
                if self
                    .v2_created
                    .lock_or_recover()
                    .as_ref()
                    .is_some_and(|(id, _)| id == &marker.id)
                {
                    self.v2_created_linked.store(true, Ordering::Release);
                }
                // Coupe la publication legacy avant toute bascule : même un
                // segment déjà lu ne doit pas partir dans le salon vocal.
                if let Some((running, _)) = self.transcription.lock().await.as_ref() {
                    running.suspend_publication();
                }
                self.abandon_superseded_room(&event.salon, &marker.id).await;
                log::info!(
                    "[Sion][transcribe] lien v2 adopté : session {} -> {}",
                    marker.id,
                    marker.room.as_deref().unwrap_or_default()
                );
                self.update_transcription().await?;
                // Une invitation déjà reçue peut maintenant être validée
                // (critères 3), et une demande de retardataire attend peut-être
                // une réponse (plan 4.3).
                self.reevaluate_transcript_invites().await?;
                self.respond_to_recent_requests(&event.salon).await;
                // Armé mais pas encore membre : le clic Démarrer vaut
                // consentement, on demande le join sans attendre un nouveau clic.
                self.maybe_request_transcript_join(&event.salon, &marker.id);
            }
            crate::transcription::V2Change::Ended => {
                log::info!("[Sion][transcribe] fin v2 reçue (session {})", marker.id);
                self.responder.lock_or_recover().forget_session(&marker.id);
                // Une fin `stale` vient de la reprise d'un lien mort : elle ne
                // désarme pas le clic qui vient de démarrer et qui va proposer
                // une session neuve.
                let disarm = marker.reason.as_deref() != Some(crate::transcription::V2_END_REASON_STALE);
                self.on_v2_session_ended(&marker.id, disarm).await;
                self.update_transcription().await?;
            }
        }
        Ok(())
    }

    /// Fin d'une session v2, locale ou écho Matrix : parité Tauri, la fin
    /// désarme. Aucun client ne republie de `start` avant un nouveau clic
    /// Démarrer. Idempotent : l'écho d'une fin locale ne rejoue rien.
    /// `disarm` est faux pour une fin `stale`, qui vient de la reprise d'un
    /// lien d'historique et ne doit pas couper le clic en cours.
    #[cfg(feature = "local-inference")]
    async fn on_v2_session_ended(self: &Arc<Self>, session: &str, disarm: bool) {
        self.transcript_proposed.store(false, Ordering::Release);
        {
            let mut created = self.v2_created.lock_or_recover();
            if created.as_ref().is_some_and(|(id, _)| id == session) {
                created.take();
                self.v2_created_linked.store(false, Ordering::Release);
            }
        }
        self.v2_join_requested.lock_or_recover().remove(session);
        self.pending_consents
            .lock_or_recover()
            .forget_session(session);
        self.persist_consents().await;
        let (armed, waiting, retry) = {
            let state = self.state.lock_or_recover();
            (
                state.transcription_armed,
                state.transcript_waiting,
                state.transcript_wait_retry,
            )
        };
        if disarm && crate::transcription::end_requires_disarm(armed, waiting, retry) {
            self.change(|state| {
                state.transcription_armed = false;
                state.transcript_waiting = false;
                state.transcript_wait_retry = false;
            })
            .await;
            if self
                .publish("sion-transcribe-arm", json!({ "armed": false }))
                .await
                .is_err()
            {
                log::warn!("[Sion][transcribe] désarmement de fin v2 non publié");
            }
            log::info!(
                "[Sion][transcribe] session v2 terminée : participation désarmée ({session})"
            );
        }
    }

    /// Un lien v2 est adopté et le micro est armé, mais nous ne sommes pas
    /// encore membre du salon de session : le clic Démarrer vaut consentement.
    /// Une seule demande par session ; `request_transcript_join` gère les
    /// réessais, l'invitation et la jonction effective.
    #[cfg(feature = "local-inference")]
    fn maybe_request_transcript_join(self: &Arc<Self>, voice_room: &str, session: &str) {
        let armed = self.state.lock_or_recover().transcription_armed;
        if !armed {
            return;
        }
        let first = self
            .v2_join_requested
            .lock_or_recover()
            .insert(session.to_owned());
        if !first {
            return;
        }
        log::info!("[Sion][transcribe] armé sans adhésion : demande de join ({session})");
        let service = self.clone();
        let room = voice_room.to_owned();
        let session = session.to_owned();
        let generation = self.generation.load(Ordering::Acquire);
        self.runtime.spawn(async move {
            if let Err(error) = service
                .request_transcript_join(room, session.clone(), generation)
                .await
            {
                log::warn!(
                    "[Sion][transcribe] demande de join automatique échouée ({session}) : {error:#}"
                );
            }
        });
    }

    /// Abandonne le salon que NOTRE proposition a créé si un `link` concurrent
    /// gagne : `end superseded` pour notre id, puis sortie du salon.
    #[cfg(feature = "local-inference")]
    async fn abandon_superseded_room(
        self: &Arc<Self>,
        voice_room: &str,
        winning_id: &str,
    ) {
        let created = self
            .v2_created
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let Some((id, session_room)) = created else {
            return;
        };
        if id == winning_id {
            return;
        }
        let ended = self.v2_sessions.lock_or_recover().is_ended(&id);
        let was_linked = self.v2_created_linked.load(Ordering::Acquire);
        if !crate::transcription::should_abandon_created(&id, winning_id, ended, was_linked) {
            // Salon déjà autoritaire ou terminé : c'est l'historique de la
            // session, on ne le quitte jamais tout seul.
            self.v2_created.lock_or_recover().take();
            self.v2_created_linked.store(false, Ordering::Release);
            log::info!(
                "[Sion][transcribe] salon v2 conservé (session {id}, terminé={ended}, lié={was_linked})"
            );
            return;
        }
        let now = chrono::Utc::now().timestamp_millis();
        let payload = crate::transcription::v2_end_payload(
            &id,
            Some(&session_room),
            "superseded",
            now,
        );
        if let Err(error) = self
            .core
            .envoyer_evenement(
                voice_room,
                crate::transcription::V2_MARKER_EVENT_TYPE,
                payload,
            )
            .await
        {
            log::warn!("[Sion][transcribe] end superseded non publié : {error}");
        }
        if let Err(error) = self.core.quitter(&session_room).await {
            log::warn!("[Sion][transcribe] salon perdant non quitté : {error}");
        }
        self.v2_created.lock_or_recover().take();
        self.v2_created_linked.store(false, Ordering::Release);
        log::info!(
            "[Sion][transcribe] salon v2 perdant abandonné (session {id})"
        );
    }


    /// Clic « Rejoindre » sur une session v2 liée dont on n'est pas membre :
    /// enregistre le consentement local (10 min) et publie la demande dans le
    /// salon vocal. Le micro n'est **pas** armé avant la jonction effective.
    #[cfg(feature = "local-inference")]
    async fn request_transcript_join(
        self: &Arc<Self>,
        room: String,
        session: String,
        generation: u64,
    ) -> Result<()> {
        // Une boucle de réémission est déjà en vol pour cette session : un
        // second clic « Rejoindre/Redemander » ne republie pas une demande.
        if self
            .transcript_join_retrying
            .lock_or_recover()
            .contains(&session)
        {
            return Ok(());
        }
        self.load_consents().await;
        let courant = self.state.lock_or_recover().room.clone();
        if courant.as_deref() != Some(room.as_str()) {
            return Ok(());
        }
        let lien = self.v2_sessions.lock_or_recover().link().cloned();
        let Some(lien) = lien.filter(|lien| lien.id == session && lien.parent == room) else {
            log::info!("[Sion][transcribe] join ignoré : session {session} non liée à ce vocal");
            return Ok(());
        };
        if self.v2_sessions.lock_or_recover().is_ended(&session) {
            log::info!("[Sion][transcribe] join ignoré : session {session} terminée");
            return Ok(());
        }
        if self.core.est_membre(&lien.room).await.unwrap_or(false) {
            self.finish_transcript_join(&room).await;
            return Ok(());
        }
        let now = chrono::Utc::now().timestamp_millis();
        self.pending_consents
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remember(crate::transcription::PendingConsent::new(
                &session,
                &lien.room,
                &room,
                now,
            ));
        self.persist_consents().await;
        self.change(|state| {
            state.transcript_waiting = true;
            state.transcript_wait_retry = false;
        })
        .await;
        if self
            .publish_transcript_request(&room, &session, &lien.room, generation)
            .await
        {
            self.spawn_transcript_request_retries(room, session, generation);
        } else {
            self.change(|state| state.transcript_wait_retry = true).await;
        }
        Ok(())
    }


    /// Réémet la demande selon le barème 5 s / 15 s / 45 s. Une seule boucle
    /// par session : un clic « Redemander » ne doit pas empiler des boucles
    /// qui publieraient plusieurs demandes en parallèle. Barème épuisé sans
    /// invitation : si le salon de session n'a plus aucun membre, le lien est
    /// mort et il est terminé (`stale`) pour laisser la proposition normale
    /// créer une session neuve.
    #[cfg(feature = "local-inference")]
    fn spawn_transcript_request_retries(self: &Arc<Self>, room: String, session: String, generation: u64) {
        {
            let mut retrying = self.transcript_join_retrying.lock_or_recover();
            if !retrying.insert(session.clone()) {
                return;
            }
        }
        let service = self.clone();
        self.runtime.spawn(async move {
            // Le retour quitte ce bloc, pas la tâche : la garde est toujours
            // retirée, même sur abandon (génération, lien, adhésion).
            let completed = async {
                for attempt in 0..crate::transcription::JOIN_REQUEST_BACKOFF_MS.len() {
                    let Some(delay) = crate::transcription::join_request_delay_ms(attempt) else {
                        break;
                    };
                    tokio::time::sleep(Duration::from_millis(delay as u64)).await;
                    if service.generation.load(Ordering::Acquire) != generation {
                        return false;
                    }
                    let (courant, waiting) = {
                        let state = service.state.lock().unwrap_or_else(|error| error.into_inner());
                        (state.room.clone(), state.transcript_waiting)
                    };
                    if courant.as_deref() != Some(room.as_str()) || !waiting {
                        return false;
                    }
                    let lien = service
                        .v2_sessions
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .link()
                        .cloned();
                    let Some(lien) = lien.filter(|lien| lien.id == session && lien.parent == room) else {
                        return false;
                    };
                    if service.core.est_membre(&lien.room).await.unwrap_or(false) {
                        service.finish_transcript_join(&room).await;
                        return false;
                    }
                    let consentement = {
                        let store = service.pending_consents.lock_or_recover();
                        store
                            .get(
                                &session,
                                &lien.room,
                                &room,
                                chrono::Utc::now().timestamp_millis(),
                            )
                            .is_some()
                    };
                    if !consentement {
                        return false;
                    }
                    if !service
                        .publish_transcript_request(&room, &session, &lien.room, generation)
                        .await
                    {
                        return false;
                    }
                }
                true
            }
            .await;
            service
                .transcript_join_retrying
                .lock_or_recover()
                .remove(&session);
            if !completed {
                return;
            }
            service
                .end_dead_transcript_link(&room, &session, generation)
                .await;
            service
                .change(|state| {
                    if state.transcript_waiting {
                        state.transcript_wait_retry = true;
                    }
                })
                .await;
        });
    }

    /// Barème de demande de join épuisé sans invitation : si le salon de
    /// session n'a plus aucun membre (personne pour inviter, rien à
    /// transcrire), le lien est mort. On publie sa fin `stale` dans le vocal
    /// et on l'absorbe localement sans désarmer ; `update_transcription`
    /// repropose alors une session neuve si l'utilisateur est toujours armé.
    #[cfg(feature = "local-inference")]
    async fn end_dead_transcript_link(self: &Arc<Self>, room: &str, session: &str, generation: u64) {
        if self.generation.load(Ordering::Acquire) != generation {
            return;
        }
        let (courant, waiting, armed) = {
            let state = self.state.lock_or_recover();
            (
                state.room.clone(),
                state.transcript_waiting,
                state.transcription_armed,
            )
        };
        if courant.as_deref() != Some(room) || !waiting || !armed {
            return;
        }
        let link = self
            .v2_sessions
            .lock_or_recover()
            .link()
            .filter(|link| link.id == session && link.parent == room)
            .cloned();
        let Some(link) = link else {
            return;
        };
        let membre = self.core.est_membre(&link.room).await.unwrap_or(false);
        let autres = self
            .core
            .membres_a_expulser(&link.room)
            .await
            .map(|membres| membres.len())
            .unwrap_or(0);
        if !crate::transcription::dead_transcript_link(waiting, true, membre, autres) {
            return;
        }
        let now = chrono::Utc::now().timestamp_millis();
        if let Err(error) = self
            .core
            .envoyer_evenement(
                room,
                crate::transcription::V2_MARKER_EVENT_TYPE,
                crate::transcription::v2_end_payload(
                    &link.id,
                    Some(&link.room),
                    crate::transcription::V2_END_REASON_STALE,
                    now,
                ),
            )
            .await
        {
            log::warn!("[Sion][transcribe] fin stale non publiée : {error}");
        }
        let marker = crate::transcription::V2Marker {
            action: crate::transcription::V2Action::End,
            id: link.id.clone(),
            room: Some(link.room.clone()),
            parent: Some(link.parent.clone()),
            ts: now,
            reason: Some(crate::transcription::V2_END_REASON_STALE.into()),
        };
        let ended = {
            let mut v2 = self.v2_sessions.lock_or_recover();
            if v2.link().is_some_and(|current| current.id == link.id) {
                v2.absorb(&marker, (now, format!("$local-v2-stale-{}", link.id)))
            } else {
                crate::transcription::V2Change::Ignored
            }
        };
        if ended == crate::transcription::V2Change::Ended {
            self.on_v2_session_ended(&link.id, false).await;
            log::info!(
                "[Sion][transcribe] lien v2 mort terminé (stale) : session {}",
                link.id
            );
            if let Err(error) = self.update_transcription().await {
                log::warn!("[Sion][transcribe] recalcul après lien mort : {error}");
            }
        }
    }

    /// Jonction effective : le critère de consentement est consommé, l'heure
    /// de jonction est retenue et le moteur est recalculé (la porte
    /// d'appartenance du lot 1 s'ouvre).
    #[cfg(feature = "local-inference")]
    async fn finish_transcript_join(self: &Arc<Self>, room: &str) {
        let now = chrono::Utc::now().timestamp_millis();
        self.change(|state| {
            if state.room.as_deref() == Some(room) {
                state.transcript_waiting = false;
                state.transcript_wait_retry = false;
                // Consentement déjà donné : la jonction autorise le micro.
                state.transcription_armed = true;
                if state.transcript_joined_at.is_none() {
                    state.transcript_joined_at = Some(now);
                }
            }
        })
        .await;
        if let Err(error) = self.update_transcription().await {
            log::warn!("[Sion][transcribe] recalcul après jonction : {error}");
        }
    }


    /// Rejoint une invitation validée par la règle 3.4 puis applique les
    /// vérifications post-join : tout échec quitte et oublie le salon ; un
    /// succès pose la règle push `dont_notify` et ouvre le moteur.
    #[cfg(feature = "local-inference")]
    async fn accept_transcript_invitation(
        self: &Arc<Self>,
        invitation: &sion_matrix::InvitationTranscription,
        session: &str,
        voice_room: &str,
        now: i64,
    ) {
        if let Err(error) = self.core.rejoindre(&invitation.salon).await {
            log::warn!("[Sion][transcribe] join {} échoué : {error}", invitation.salon);
            return;
        }
        // L'état post-join peut arriver avec la synchro : on relit quelques
        // instants ; une valeur qui reste inconnue est un échec (plan 3.4.7).
        let mut etat = None;
        for _ in 0..20 {
            match self.core.etat_transcription(&invitation.salon).await {
                Ok(valeur) if valeur.parent.is_some() && valeur.visibilite.is_some() => {
                    etat = Some(valeur);
                    break;
                }
                Ok(valeur) => etat = Some(valeur),
                Err(error) => log::warn!("[Sion][transcribe] état post-join illisible : {error}"),
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let Some(etat) = etat else {
            let _ = self.core.oublier_salon(&invitation.salon).await;
            return;
        };
        let post = crate::transcription::post_join_decision(&crate::transcription::PostJoinFacts {
            parent: etat.parent.as_deref(),
            session: etat.session.as_deref(),
            expected_parent: voice_room,
            expected_session: session,
            history_visibility: etat.visibilite.as_deref(),
            join_rule: etat.regle_acces.as_deref(),
            encrypted: etat.chiffre,
        });
        match post {
            crate::transcription::PostJoinDecision::Keep => {
                if let Err(error) = self
                    .core
                    .definir_regle_push(
                        "global",
                        "room",
                        &invitation.salon,
                        serde_json::json!({ "actions": ["dont_notify"] }),
                    )
                    .await
                {
                    log::warn!("[Sion][transcribe] règle push du salon rejoint non posée : {error}");
                }
                self.pending_consents
                    .lock_or_recover()
                    .forget(session, &invitation.salon);
                self.persist_consents().await;
                self.change(|state| {
                    if state.room.as_deref() == Some(voice_room) {
                        state.transcript_waiting = false;
                        state.transcript_wait_retry = false;
                        // Le consentement local (critère 0) valait accord :
                        // la jonction ouvre le micro (plan 4.2.5).
                        state.transcription_armed = true;
                        state.transcript_joined_at = Some(now);
                    }
                })
                .await;
                log::info!(
                    "[Sion][transcribe] invitation acceptée : session {session} -> {}",
                    invitation.salon
                );
                if let Err(error) = self.update_transcription().await {
                    log::warn!("[Sion][transcribe] recalcul après auto-acceptation : {error}");
                }
            }
            crate::transcription::PostJoinDecision::LeaveAndForget(motif) => {
                log::warn!(
                    "[Sion][transcribe] vérification post-join échouée ({}), salon {} quitté",
                    motif.label(),
                    invitation.salon
                );
                let _ = self.core.oublier_salon(&invitation.salon).await;
                self.pending_consents
                    .lock_or_recover()
                    .forget(session, &invitation.salon);
                self.persist_consents().await;
            }
        }
    }


    /// Réévalue les invitations de transcription en attente (plan 3.4) :
    /// entrée en appel, adoption d'un lien, synchro des salons. Court quand
    /// l'état vocal manque ; une invitation refusée est quittée et oubliée.
    #[cfg(feature = "local-inference")]
    async fn reevaluate_transcript_invites(self: &Arc<Self>) -> Result<()> {
        let _passe = self.transcript_invites.lock().await;
        self.load_consents().await;
        let (voice_room, connected) = {
            let state = self.state.lock_or_recover();
            (state.room.clone(), state.connected)
        };
        let Some(voice_room) = voice_room.filter(|_| connected) else {
            return Ok(());
        };
        let invitations = self.core.invitations_transcription().await?;
        let now = chrono::Utc::now().timestamp_millis();
        for invitation in invitations {
            let creation = &invitation.creation;
            let custom = creation.get(crate::transcription::TRANSCRIPT_ROOM_TYPE);
            let session = custom
                .and_then(|value| value.get("session"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let (link, ended) = {
                let v2 = self.v2_sessions.lock().unwrap_or_else(|error| error.into_inner());
                (v2.link().cloned(), v2.is_ended(&session))
            };
            let consentement = {
                let store = self.pending_consents.lock().unwrap_or_else(|error| error.into_inner());
                store.get(&session, &invitation.salon, &voice_room, now).cloned()
            };
            let invitant = invitation.invitant.clone();
            let inviter_joined_voice = match invitant.as_deref() {
                Some(id) => self.core.adhesion_dans(&voice_room, id).await.ok().flatten().as_deref() == Some("join"),
                None => false,
            };
            let inviter_in_call = match invitant.as_deref() {
                Some(id) => self.transcript_user_in_call(&voice_room, id).await,
                None => false,
            };
            let facts = crate::transcription::InviteFacts {
                room_type: creation.get("type").and_then(Value::as_str),
                custom_v: custom.and_then(|value| value.get("v")).and_then(Value::as_i64),
                custom_parent: custom.and_then(|value| value.get("parent")).and_then(Value::as_str),
                custom_session: custom.and_then(|value| value.get("session")).and_then(Value::as_str),
                encryption: invitation.chiffrement.as_deref(),
                join_rule: invitation.regle_acces.as_deref(),
                inviter: invitant.as_deref(),
                inviter_joined_voice,
                inviter_in_call,
            };
            let local = crate::transcription::LocalInviteState {
                now,
                voice_room: Some(&voice_room),
                linked_session: link.as_ref(),
                session_ended: ended,
                consent: consentement.as_ref(),
            };
            match crate::transcription::auto_accept_decision(&facts, &local) {
                crate::transcription::AutoAcceptDecision::Wait => {}
                crate::transcription::AutoAcceptDecision::Decline(motif) => {
                    log::info!("[Sion][transcribe] invitation {} refusée : {}", invitation.salon, motif.label());
                    let _ = self.core.oublier_salon(&invitation.salon).await;
                }
                crate::transcription::AutoAcceptDecision::Accept => {
                    self.accept_transcript_invitation(&invitation, &session, &voice_room, now)
                        .await;
                }
            }
        }
        Ok(())
    }


    /// Traite les demandes de join encore récentes de l'historique du salon
    /// vocal (plan 4.3 : un membre qui arrive en ligne plus tard répond).
    #[cfg(feature = "local-inference")]
    async fn respond_to_recent_requests(self: &Arc<Self>, voice_room: &str) {
        let now = chrono::Utc::now().timestamp_millis();
        let events = match self
            .core
            .historique_filtre(
                voice_room,
                &[crate::transcription::JOIN_REQUEST_EVENT_TYPE.to_owned()],
            )
            .await
        {
            Ok(events) => events,
            Err(error) => {
                log::warn!("[Sion][transcribe] historique des demandes illisible : {error}");
                return;
            }
        };
        for event in events.into_iter().filter(|event| {
            now.saturating_sub(event.ts) <= crate::transcription::JOIN_REQUEST_FRESHNESS_MS
        }) {
            let generation = self.generation.load(Ordering::Acquire);
            if let Err(error) = self.transcript_join_offer(event, generation).await {
                log::warn!("[Sion][transcribe] réponse à une demande ancienne : {error}");
            }
        }
    }

    /// Vrai si cet utilisateur participe à l'appel du salon vocal : les
    /// identités LiveKit font foi quand la session est connectée ; sinon on
    /// retombe sur les déclarations `m.call.member` (plan 7.3).
    #[cfg(feature = "local-inference")]
    async fn transcript_user_in_call(&self, voice_room: &str, user: &str) -> bool {
        let (connected, participants) = {
            let state = self.state.lock_or_recover();
            (state.connected, state.participants.clone())
        };
        if connected && !participants.is_empty() {
            return participants.iter().any(|identity| {
                crate::call_witness::identite_decomposee(identity)
                    .is_some_and(|(id, _)| id == user)
            });
        }
        match self.core.declarations_appel(voice_room).await {
            Ok(liste) => liste
                .iter()
                .any(|declaration| declaration.user_id == user && !declaration.depart_differe),
            Err(_) => false,
        }
    }

    /// Demande de join reçue (`com.sion.transcript.request`) : membre du salon
    /// de session et présent dans l'appel, on invite l'émetteur s'il est un
    /// participant courant et pas déjà membre (plan 4.2.3).
    #[cfg(feature = "local-inference")]
    async fn transcript_join_offer(self: &Arc<Self>, event: sion_matrix::EvenementSion, generation: u64) -> Result<()> {
        let Some(demande) = crate::transcription::parse_join_request(&event) else {
            return Ok(());
        };
        let courant = self.state.lock_or_recover().room.clone();
        if courant.as_deref() != Some(event.salon.as_str()) {
            return Ok(());
        }
        let lien = self.v2_sessions.lock_or_recover().link().cloned();
        let Some(lien) = lien.filter(|lien| {
            lien.id == demande.id && lien.room == demande.room && lien.parent == event.salon
        }) else {
            return Ok(());
        };
        // Une session terminée ne reçoit plus d'invitation (plan 4.2.3).
        if self.v2_sessions.lock_or_recover().is_ended(&lien.id) {
            return Ok(());
        }
        if !self.core.est_membre(&lien.room).await.unwrap_or(false) {
            return Ok(());
        }
        let moi = self
            .core
            .client()
            .await
            .and_then(|client| client.user_id().map(ToString::to_string));
        let participant = self
            .transcript_user_in_call(&event.salon, &event.sender)
            .await;
        let adhesion = self
            .core
            .adhesion_dans(&lien.room, &event.sender)
            .await
            .ok()
            .flatten();
        let deja_tente = self
            .responder
            .lock_or_recover()
            .contains(&demande.id, &event.sender);
        if !crate::transcription::should_invite_requester(
            true,
            true,
            moi.as_deref() == Some(event.sender.as_str()),
            participant,
            adhesion.as_deref(),
            deja_tente,
        ) {
            return Ok(());
        }
        if !self
            .responder
            .lock_or_recover()
            .begin(&demande.id, &event.sender)
        {
            return Ok(());
        }
        let service = self.clone();
        let session = demande.id.clone();
        let cible = event.sender.clone();
        let salon_session = lien.room.clone();
        self.runtime.spawn(async move {
            // Petit délai aléatoire : évite N invitations parallèles quand
            // plusieurs membres répondent à la même demande.
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duree| duree.subsec_nanos())
                .unwrap_or(0);
            tokio::time::sleep(Duration::from_millis(u64::from(nanos % 1_500))).await;
            if service.generation.load(Ordering::Acquire) != generation {
                return;
            }
            // Quelqu'un a pu inviter pendant le délai : l'état d'adhésion
            // tranche avant d'émettre une seconde invitation.
            let adhesion = service
                .core
                .adhesion_dans(&salon_session, &cible)
                .await
                .ok()
                .flatten();
            if matches!(adhesion.as_deref(), Some("join") | Some("invite")) {
                log::info!("[Sion][transcribe] {cible} déjà membre/invité, invitation sautée");
                return;
            }
            match service.core.inviter_si_absent(&salon_session, &cible).await {
                Ok(true) => log::info!("[Sion][transcribe] {cible} invité au salon de session"),
                Ok(false) => log::info!("[Sion][transcribe] {cible} déjà présent, invitation idempotente"),
                Err(error) => {
                    log::warn!("[Sion][transcribe] invitation de {cible} refusée : {error}");
                    service.responder.lock_or_recover().forget(&session, &cible);
                }
            }
        });
        Ok(())
    }


    /// Publie `com.sion.transcript.request` si le lien et le salon sont
    /// toujours ceux du clic. Rend vrai si l'événement est parti.
    #[cfg(feature = "local-inference")]
    async fn publish_transcript_request(
        &self,
        room: &str,
        session: &str,
        session_room: &str,
        generation: u64,
    ) -> bool {
        if self.generation.load(Ordering::Acquire) != generation {
            return false;
        }
        let courant = self.state.lock_or_recover().room.clone();
        let lien = self.v2_sessions.lock_or_recover().link().cloned();
        if courant.as_deref() != Some(room)
            || !lien.is_some_and(|lien| {
                lien.id == session && lien.room == session_room && lien.parent == room
            })
        {
            return false;
        }
        let now = chrono::Utc::now().timestamp_millis();
        let payload = crate::transcription::join_request_payload(session, session_room, now);
        match self
            .core
            .envoyer_evenement(room, crate::transcription::JOIN_REQUEST_EVENT_TYPE, payload)
            .await
        {
            Ok(_) => {
                log::info!("[Sion][transcribe] demande de join publiée ({session})");
                true
            }
            Err(error) => {
                log::warn!("[Sion][transcribe] demande de join non publiée : {error}");
                false
            }
        }
    }

    /// Charge une fois les consentements persistés du profil (critère 0).
    #[cfg(feature = "local-inference")]
    async fn load_consents(&self) {
        if self.consents_loaded.swap(true, Ordering::AcqRel) {
            return;
        }
        let Ok(texte) = tokio::fs::read_to_string(self.directory.join("transcript-consent.json")).await else {
            return;
        };
        let Ok(entrees) = serde_json::from_str::<Vec<crate::transcription::PendingConsent>>(&texte) else {
            return;
        };
        let now = chrono::Utc::now().timestamp_millis();
        let mut store = self.pending_consents.lock_or_recover();
        for entree in entrees {
            if entree.valid(now) {
                store.remember(entree);
            }
        }
    }

    /// Écrit les consentements valides dans le dossier de profil : une
    /// invitation reçue après un redémarrage doit encore être acceptée.
    #[cfg(feature = "local-inference")]
    async fn persist_consents(&self) {
        let entrees = {
            let mut store = self.pending_consents.lock_or_recover();
            store.prune(chrono::Utc::now().timestamp_millis());
            store.entries().to_vec()
        };
        let Ok(texte) = serde_json::to_string(&entrees) else {
            return;
        };
        if let Err(error) = tokio::fs::write(self.directory.join("transcript-consent.json"), texte).await {
            log::warn!("[Sion][transcribe] consentement non persisté : {error}");
        }
    }


    /// « Terminer pour tous » : publie `end` pour la session exacte du salon
    /// capturé, puis emprunte le chemin commun pour l'ACK. Rien n'est terminé
    /// localement tant que l'envoi n'a pas réussi ; un refus remonte comme
    /// erreur visible et laisse le geste retentable.
    #[cfg(feature = "local-inference")]
    async fn end_transcript_session(self: &Arc<Self>, room: String, session: String) -> Result<()> {
        let current_room = self.state.lock_or_recover().room.clone();
        let current = self
            .transcript_sessions
            .lock_or_recover()
            .current()
            .cloned();
        let now = chrono::Utc::now().timestamp_millis();
        let link = self.v2_sessions.lock_or_recover().link().cloned();
        if let Some(link) = link.as_ref() {
            // Le marqueur du salon de session n'est envoyable que si nous en
            // sommes membre ; sinon « salon inconnu » ferait échouer la fin.
            let membre = self.core.est_membre(&link.room).await.unwrap_or(false);
            let Some(requetes) = crate::transcription::end_v2_requests(
                &room,
                current_room.as_deref(),
                &session,
                Some(link),
                membre,
                now,
            ) else {
                anyhow::bail!(t("gpui.ui.the_transcription_session_is_no_longer_active"));
            };
            // Marqueur du vocal : autoritaire, son échec est visible.
            let mut requetes = requetes.into_iter();
            let Some((salon, event_type, payload)) = requetes.next() else {
                anyhow::bail!(t("gpui.ui.the_transcription_session_is_no_longer_active"));
            };
            self.core
                .envoyer_evenement(&salon, event_type, payload)
                .await?;
            // Salon de session : best-effort, jamais bloquant pour la fin.
            for (salon, event_type, payload) in requetes {
                if let Err(error) = self
                    .core
                    .envoyer_evenement(&salon, event_type, payload)
                    .await
                {
                    log::warn!(
                        "[Sion][transcribe] fin dans le salon de session non publiée : {error}"
                    );
                }
            }
            let marker = crate::transcription::V2Marker {
                action: crate::transcription::V2Action::End,
                id: session.clone(),
                room: Some(link.room.clone()),
                parent: Some(link.parent.clone()),
                ts: now,
                reason: Some("call_ended".into()),
            };
            self.v2_sessions
                .lock_or_recover()
                .absorb(&marker, (now, format!("$local-v2-end-{session}")));
            log::info!("[Sion][transcribe] fin v2 publiée ({session})");
            self.on_v2_session_ended(&session, true).await;
            self.update_transcription().await?;
            self.emit(VoiceEvent::TranscriptSessionEnded {
                room,
                session,
                ts: now,
            })
            .await;
            return Ok(());
        }
        // Revérification moteur, pas seulement UI : une session perdue,
        // terminée, remplacée ou d'un autre salon n'envoie rien.
        let Some((room, event_type, payload)) = crate::transcription::end_session_request(
            &room,
            current_room.as_deref(),
            &session,
            current.as_ref(),
            now,
        ) else {
            anyhow::bail!(t("gpui.ui.the_transcription_session_is_no_longer_active"));
        };
        self.core
            .envoyer_evenement(&room, event_type, payload.clone())
            .await?;
        log::info!("[Sion][transcribe] fin de session publiée ({session})");
        // ACK authentifié : même chemin que l'écho. `Sessions::absorb` retient
        // l'id terminé, donc l'écho Matrix qui suivra sera `Ignored` et ne
        // rejouera ni l'arrêt ni une publication.
        self.apply_transcript_session(sion_matrix::EvenementSion {
            salon: room.clone(),
            event_id: format!("$local-transcript-end-{session}"),
            type_: event_type.to_owned(),
            sender: String::new(),
            ts: now,
            content: payload,
        })
        .await?;
        self.emit(VoiceEvent::TranscriptSessionEnded {
            room,
            session,
            ts: now,
        })
        .await;
        Ok(())
    }

    /// `set_enabled(false)` garde l'abonnement mais coupe l'envoi par le SFU
    /// et le décodage ; le partage reste listé. Le rétablir redemande une
    /// image clé.
    async fn set_video_visible(&self, key: String, visible: bool) {
        {
            let mut masquees = self.hidden_videos.lock_or_recover();
            if visible {
                masquees.remove(&key);
            } else {
                masquees.insert(key.clone());
            }
        }
        let mut found = false;
        if let Some(session) = self.session.lock().await.as_ref() {
            for participant in session.room.remote_participants().values() {
                let identity = participant.identity().to_string();
                for publication in participant.track_publications().values() {
                    if publication.kind() == TrackKind::Video
                        && video_key(&identity, publication.source()) == key
                    {
                        found = true;
                        // Le masquage utilisateur ne touche que la vidéo déjà
                        // abonnée et réellement présente ; l'audio et une
                        // piste seulement suspendue par le budget restent
                        // intacts.
                        if publication.is_subscribed() && publication.track().is_some() {
                            publication.set_enabled(visible);
                        }
                    }
                }
            }
        }
        log::info!(
            "[Sion][voix] vidéo {key} : {} (piste trouvée : {found})",
            if visible { "affichée" } else { "masquée, plus reçue" }
        );
    }

    async fn apply_controls(&self) {
        let controls = *self.controls.lock_or_recover();
        if let Some(session) = self.session.lock().await.as_ref() {
            for participant in session.room.remote_participants().values() {
                for publication in participant.track_publications().values() {
                    if publication.kind() == TrackKind::Audio {
                        publication.set_subscribed(abonner_audio_apres_afk(controls.deafened));
                    }
                }
            }
            if controls.capture_muted() {
                session.microphone.mute();
            } else {
                session.microphone.unmute();
            }
        }
        // A key release closes the APM capture gate synchronously in dispatch;
        // this slower Matrix update cannot reopen it when it finishes late.
        self.core
            .etat_voix(controls.capture_muted(), controls.deafened)
            .await;
        self.refresh_capture_gate();
    }

    async fn join(self: &Arc<Self>, room_id: String, generation: u64) -> Result<()> {
        let _transition = self.transition.lock().await;
        self.leave_inner().await;
        let cancelled = self.cancel_join.notified();
        tokio::pin!(cancelled);
        cancelled.as_mut().enable();
        if generation != self.generation.load(Ordering::Acquire) {
            return Ok(());
        }
        self.change(|state| state.connecting = true).await;
        let result = tokio::select! {
            result = self.connect(room_id, generation) => result,
            _ = &mut cancelled => Ok(()),
        };
        if result.is_err() || generation != self.generation.load(Ordering::Acquire) {
            self.leave_inner().await;
        }
        result
    }

    async fn connect(self: &Arc<Self>, room_id: String, generation: u64) -> Result<()> {
        // Jamais deux ADM PlatformAudio vivants : la fermeture de la session
        // précédente est détachée par `leave_inner`, on l'attend ici avant de
        // préparer le nouvel audio (reprise ou re-clic rapide).
        let fermeture = self.pending_close.lock().await.take();
        if let Some(fermeture) = fermeture {
            if tokio::time::timeout(Duration::from_secs(35), fermeture)
                .await
                .is_err()
            {
                log::warn!(
                    "[Sion][vocal] connexion : fermeture précédente toujours en cours après 35 s, poursuite"
                );
            }
        }
        // Créer l'ADM de plateforme et choisir les périphériques avant de
        // rejoindre, mais SANS démarrer la capture : WebRTC initialise le
        // moteur vocal à la première PeerConnection
        // (`ConnectionContext::AddRefMediaEngine` -> `adm_helpers::Init` ->
        // `SetRecordingDevice(0)`), et l'ADM PulseAudio refuse ce changement
        // quand `_recIsInitialized` est déjà vrai
        // (`audio_device_pulse_linux.cc`: `SetRecordingDevice` renvoie -1).
        // Démarrer le micro ici produisait « Unable to set recording device »
        // et laissait la sélection sur le périphérique par défaut.
        let preferences = self.preferences.lock_or_recover().clone();
        configure_processing(&preferences);
        let audio_preferences = preferences.clone();
        let audio =
            tokio::task::spawn_blocking(move || prepare_audio(&audio_preferences)).await??;
        let mut key_events = self.core.cles_voix();
        let connection = self.core.rejoindre_voix(&room_id).await.map_err(|error| {
            log::warn!(
                "[Sion][vocal] connexion à {room_id} : jeton ou appartenance refusés ({error})"
            );
            anyhow::Error::new(EchecConnexion {
                message: crate::i18n::args(
                    "gpui.voiceConnectFailed",
                    &[("reason", t("gpui.voiceConnectRejected").to_owned())],
                ),
                definitif: echec_definitif(&error.to_string()),
            })
        })?;
        for key in self.core.cles_voix_connues().await {
            self.import_key(&key, None);
        }
        let mut options = RoomOptions::default();
        options.dynacast = true;
        if connection.chiffre {
            options.encryption = Some(E2eeOptions {
                encryption_type: EncryptionType::Gcm,
                key_provider: self.keys.clone(),
            });
        }
        // Le SDK fait trois essais d'environ 15 s ; couper à 40 s tuait le
        // troisième. Tauri n'a pas de plafond externe : 90 s le laissent
        // aboutir ou échouer proprement.
        let (room, mut events) = match tokio::time::timeout(
            Duration::from_secs(90),
            Room::connect(&connection.url, &connection.jeton, options),
        )
        .await
        {
            Ok(Ok(connexion)) => connexion,
            Ok(Err(error)) => {
                log::warn!("[Sion][vocal] connexion LiveKit à {room_id} échouée : {error}");
                return Err(anyhow::Error::new(EchecConnexion {
                    message: crate::i18n::args(
                        "gpui.voiceConnectFailed",
                        &[("reason", t("gpui.voiceConnectSdk").to_owned())],
                    ),
                    definitif: echec_definitif(&error.to_string()),
                }));
            }
            Err(_) => {
                log::warn!(
                    "[Sion][vocal] connexion LiveKit à {room_id} : délai de 90 s dépassé (essais du SDK épuisés)"
                );
                return Err(anyhow::Error::new(EchecConnexion {
                    message: crate::i18n::args(
                        "gpui.voiceConnectFailed",
                        &[("reason", t("gpui.voiceConnectTimeout").to_owned())],
                    ),
                    definitif: false,
                }));
            }
        };
        let room = Arc::new(room);
        // La PeerConnection existe : le moteur vocal a repris l'ADM et remis le
        // périphérique par défaut. On réapplique le choix de l'utilisateur puis
        // on démarre la capture, juste avant de publier la piste.
        let activate_preferences = preferences.clone();
        let (audio, audio_selection, devices) = tokio::task::spawn_blocking(move || {
            activate_audio(audio, &activate_preferences).map(|(audio, selection)| {
                let devices = audio_device_list(&audio);
                (audio, selection, devices)
            })
        })
        .await??;
        // L'interface enregistre le nom du périphérique utilisé, ou son
        // nouvel identifiant s'il a été retrouvé par son nom.
        self.emit(VoiceEvent::Devices(devices)).await;
        let microphone = LocalAudioTrack::create_audio_track("microphone", audio.rtc_source());
        let desired = self.state.lock_or_recover().clone();
        if desired.muted || desired.deafened {
            microphone.mute();
        }
        room.local_participant()
            .publish_track(
                LocalTrack::Audio(microphone.clone()),
                mic_publish_options(settings::audio_bitrate(&preferences.audio_quality)),
            )
            .await?;
        let identity = room.local_participant().identity().to_string();
        *self.own_identity.lock_or_recover() = Some(identity.clone());
        for key in self.core.cles_voix_connues().await {
            self.import_key(&key, Some(&room));
        }
        let service = self.clone();
        let key_room = room.clone();
        let key_task = self.runtime.spawn(async move {
            loop {
                match key_events.recv().await {
                    Ok(key) => service.import_key(&key, Some(&key_room)),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        for key in service.core.cles_voix_connues().await {
                            service.import_key(&key, Some(&key_room));
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        let service = self.clone();
        let repair_room = room_id.clone();
        let repair_identity = connection.identite.clone();
        let repair_livekit = room.clone();
        let mut synchronisations = self.core.synchronisations_voix();
        let repair_task = self.runtime.spawn(async move {
            let Some((user_id, device_id)) = crate::call_witness::identite_decomposee(&repair_identity) else {
                return;
            };
            let mut deja = None;
            let mut deja_retractations = HashMap::new();
            loop {
                if generation != service.generation.load(Ordering::Acquire) {
                    break;
                }
                service
                    .reparer_temoin(&repair_room, &user_id, &device_id, &mut deja)
                    .await;
                // Les témoins faux (porteur présent dans LiveKit) sont
                // rétractés ici : la synchro vocale réveille la boucle, et un
                // battement de 30 s couvre une rétractation ratée.
                service
                    .retracter_temoins(
                        &repair_room,
                        &repair_identity,
                        &repair_livekit,
                        &mut deja_retractations,
                    )
                    .await;
                match tokio::time::timeout(
                    std::time::Duration::from_secs(30),
                    synchronisations.recv(),
                )
                .await
                {
                    Ok(Ok(())) | Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {}
                    Ok(Err(_)) => break,
                    Err(_) => {}
                }
            }
        });
        let service = self.clone();
        let event_room = room.clone();
        let local_identity = identity.clone();
        let event_task = self.runtime.spawn(async move {
            // Nouvel appel : aucun souvenir des reprises d'une session passée.
            service
                .video_watchdog
                .lock_or_recover()
                .clear();
            let mut videos = VideoTasks::default();
            let mut participants = HashSet::new();
            // Préférence de vue déposée par l'UI : réveil coalescé, une seule
            // réconciliation par rafale, jamais depuis le fil GPUI.
            let mut video_wake = service.video_wake.subscribe();
            // Sondage du chien de garde toutes les 2 s, sans rattraper les
            // battements manqués.
            let mut video_watchdog_tick = tokio::time::interval(Duration::from_secs(2));
            video_watchdog_tick
                .set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            // Relevé des vidéos envoyées : le premier tour pose la référence.
            let mut video_stats_tick = tokio::time::interval(Duration::from_secs(30));
            video_stats_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                let event = tokio::select! {
                    event = events.recv() => match event {
                        Some(event) => event,
                        None => break,
                    },
                    changed = video_wake.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        service.reconcile_videos(&event_room, &mut videos).await;
                        continue;
                    }
                    _ = video_watchdog_tick.tick() => {
                        service
                            .check_video_stalls(&event_room, &mut videos)
                            .await;
                        continue;
                    }
                    _ = video_stats_tick.tick() => {
                        service.log_video_send_stats(&event_room);
                        continue;
                    }
                };
                if generation != service.generation.load(Ordering::Acquire) {
                    break;
                }
                match event {
                    RoomEvent::Connected {
                        participants_with_tracks,
                    } => {
                        for (participant, publications) in participants_with_tracks {
                            participants.insert(participant.identity().to_string());
                            for publication in publications {
                                if publication.source() == TrackSource::Microphone {
                                    if let Some(RemoteTrack::Audio(track)) = publication.track() {
                                        service.apply_participant_gain(
                                            &participant.identity().to_string(),
                                            &track,
                                        );
                                    }
                                }
                                if publication.source() == TrackSource::ScreenshareAudio {
                                    if let Some(RemoteTrack::Audio(track)) = publication.track() {
                                        service.apply_share_gain(
                                            &participant.identity().to_string(),
                                            &track,
                                        );
                                    }
                                }
                                if publication.kind() == TrackKind::Video {
                                    let key = video_key(
                                        &participant.identity().to_string(),
                                        publication.source(),
                                    );
                                    service.remember_video_sid(
                                        &key,
                                        &publication.sid().to_string(),
                                    );
                                    let camera = publication.source() == TrackSource::Camera;
                                    // Une caméra est suivie par SID et par
                                    // état mute : une publication déjà coupée
                                    // à la connexion ne figure pas au
                                    // catalogue et ne peint rien.
                                    let active = if camera {
                                        let active = !publication.is_muted();
                                        service.camera_track(
                                            &key,
                                            &publication.sid().to_string(),
                                            active,
                                        );
                                        active
                                    } else {
                                        true
                                    };
                                    if active {
                                        service.video_add(&key, camera);
                                    } else {
                                        service.video_remove(&key);
                                    }
                                }
                            }
                        }
                        service
                            .change(|state| {
                                state.connected = true;
                                state.participants = participants.iter().cloned().collect()
                            })
                            .await;
                        service.reconcile_videos(&event_room, &mut videos).await;
                        // Entrée en appel : les invitations de transcription
                        // reçues avant la connexion deviennent évaluables, et
                        // les demandes de join récentes peuvent être servies
                        // (plan 4.3). Hors pompe LiveKit : la jointure et la
                        // synchro ne doivent pas la retarder.
                        let eval = service.clone();
                        let runtime = eval.runtime.clone();
                        let _ = runtime.spawn(async move {
                            let salon = eval
                                .state
                                .lock_or_recover()
                                .room
                                .clone();
                            let _ = eval.reevaluate_transcript_invites().await;
                            if let Some(salon) = salon {
                                eval.respond_to_recent_requests(&salon).await;
                            }
                        });
                    }
                    RoomEvent::ParticipantConnected(participant) => {
                        let identite = participant.identity().to_string();
                        if participants.insert(identite.clone())
                            && service
                                .state
                                .lock_or_recover()
                                .room
                                .is_some()
                        {
                            // Un retour dans la fenêtre de grâce d'un départ
                            // annule les deux cues ; un retour en double juste
                            // après un clignotement reste tu aussi. Les deux
                            // décisions sont journalisées par `AntiRebond`.
                            if service
                                .anti_rebond
                                .lock_or_recover()
                                .on_joined(&identite, Instant::now())
                            {
                                service.play_cue_detail(
                                    crate::cues::Cue::Join,
                                    Some(&format!("pair={identite}")),
                                );
                            }
                        }
                        // LiveKit le revoit : le témoin local de secours n'a
                        // plus lieu d'être (il a pu se reconnecter).
                        // La même identité (user + appareil) revenue pendant la
                        // grâce annule aussi la publication différée du témoin ;
                        // un autre appareil du même utilisateur ne la touche pas.
                        service.annuler_attente_temoin(participant.identity().as_str());
                        // Sa déconnexion précédente ne compte plus dans la
                        // signature d'une coupure locale.
                        service.oublier_deconnexion_pair(participant.identity().as_str());
                        // Nouveau pair pendant notre sourdine : il doit
                        // apprendre notre AFK sans attendre le battement.
                        if service
                            .controls
                            .lock_or_recover()
                            .deafened
                        {
                            service.publish_afk(false).await;
                        }
                        if let Some((user_id, device_id)) =
                            crate::call_witness::identite_decomposee(&participant.identity().to_string())
                        {
                            let salon = service
                                .state
                                .lock_or_recover()
                                .room
                                .clone();
                            if let Some(salon) = salon {
                                service
                                    .emit(VoiceEvent::TemoinOublie {
                                        salon,
                                        user_id,
                                        device_id,
                                    })
                                    .await;
                            }
                        }
                        service
                            .change(|state| {
                                state.participants = participants.iter().cloned().collect();
                            })
                            .await;
                    }
                    RoomEvent::ParticipantDisconnected(participant) => {
                        let id = participant.identity().to_string();
                        let raison = participant.disconnect_reason();
                        // Coupure subie (pas un départ propre ni une
                        // éjection) : sa déclaration Matrix va rester
                        // valable une heure, on la neutralise par un témoin.
                        let raison_temoin = match raison {
                            livekit::prelude::DisconnectReason::ConnectionTimeout => Some("timeout"),
                            livekit::prelude::DisconnectReason::SignalClose => Some("signal_close"),
                            livekit::prelude::DisconnectReason::MediaFailure => Some("media_failure"),
                            _ => None,
                        };
                        if participants.remove(&id) {
                            let cue = match raison {
                                livekit::prelude::DisconnectReason::ParticipantRemoved => {
                                    crate::cues::Cue::MemberKicked
                                }
                                livekit::prelude::DisconnectReason::ConnectionTimeout
                                | livekit::prelude::DisconnectReason::SignalClose
                                | livekit::prelude::DisconnectReason::MediaFailure => {
                                    crate::cues::Cue::Timeout
                                }
                                _ => crate::cues::Cue::Leave,
                            };
                            let detail = format!("pair={id} raison={raison:?}");
                            if matches!(cue, crate::cues::Cue::MemberKicked) {
                                // Éjection : annoncée immédiatement, comme avant.
                                if !service.recently_kicked(&id) {
                                    service.play_cue_detail(cue, Some(&detail));
                                }
                            } else {
                                // Ordre de Tauri : dédoublonnage, puis attente,
                                // puis marque de départ — avant la suppression
                                // d'éjection, pour qu'elle s'applique aussi.
                                let jeton = service
                                    .anti_rebond
                                    .lock_or_recover()
                                    .on_left(&id, Instant::now());
                                match jeton {
                                    None => {
                                        log::info!("[Sion][cue] départ {id} en double ignoré")
                                    }
                                    Some(jeton) if service.recently_kicked(&id) => {
                                        // Le cue d'éjection a déjà parlé : on
                                        // retire l'attente sans sonner.
                                        service
                                            .anti_rebond
                                            .lock_or_recover()
                                            .fire(&id, jeton);
                                    }
                                    Some(jeton) => {
                                        log::info!(
                                            "[Sion][cue] départ {id} différé de {} ms (raison={raison:?})",
                                            crate::cues::LEAVE_GRACE_MS
                                        );
                                        let epoque = service.cues.automatic_epoch();
                                        let runtime = service.runtime.clone();
                                        let service = service.clone();
                                        let id = id.clone();
                                        // Tâche détachée : le jeton et l'époque
                                        // décident seuls de la lecture.
                                        drop(runtime.spawn(async move {
                                            tokio::time::sleep(crate::cues::LEAVE_GRACE).await;
                                            let toujours_en_attente = service
                                                .anti_rebond
                                                .lock_or_recover()
                                                .fire(&id, jeton);
                                            if toujours_en_attente
                                                && service.cues.automatic_epoch() == epoque
                                            {
                                                service.play_cue_detail(cue, Some(&detail));
                                            } else {
                                                log::debug!(
                                                    "[Sion][cue] départ {id} abandonné (retour du pair ou changement de session)"
                                                );
                                            }
                                        }));
                                    }
                                }
                            }
                        }
                        if let Some(raison) = raison_temoin {
                            if id != local_identity {
                                // Deux pairs qui « partent » à moins de 3 s
                                // d'intervalle : c'est notre lien au SFU qui a
                                // sauté, pas eux. Aucun témoin permis.
                                let pairs_partis_ensemble = service.noter_deconnexion_pair(&id);
                                if pairs_partis_ensemble {
                                    service.annuler_toutes_attentes_temoin(
                                        "plusieurs pairs partis ensemble (coupure locale probable)",
                                    );
                                } else {
                                    // Enregistré avant toute lecture réseau : une
                                    // reconnexion immédiate de la même identité
                                    // doit annuler la publication différée.
                                    let jeton = service.ouvrir_attente_temoin(&id);
                                    // Jamais depuis le contexte GPUI : ce task
                                    // tourne dans le runtime Tokio du service.
                                    let connectes: Vec<String> = participants.iter().cloned().collect();
                                    let runtime = service.runtime.clone();
                                    let service = service.clone();
                                    let identite = id.clone();
                                    let mon_identite = local_identity.clone();
                                    let left_ts = service.core.maintenant_serveur();
                                    let debut_coupure = Instant::now();
                                    let room = event_room.clone();
                                    runtime.spawn(async move {
                                        service
                                            .observer_deconnexion(
                                                &identite,
                                                raison,
                                                &connectes,
                                                &mon_identite,
                                                left_ts,
                                                generation,
                                                jeton,
                                                room,
                                                debut_coupure,
                                                pairs_partis_ensemble,
                                            )
                                            .await;
                                    });
                                }
                            }
                        }
                        let camera_key = format!("camera:{id}");
                        service.forget_camera_track(&camera_key);
                        for key in [id.clone(), camera_key] {
                            service.take_suspended_unsubscribe(&key);
                            service.forget_video_sid(&key);
                            service.video_remove(&key);
                            videos.remove(&key);
                            service.frames.remove(&key);
                            service.emit(VoiceEvent::RemoveVideo(key)).await;
                        }
                        service.reconcile_videos(&event_room, &mut videos).await;
                        service
                            .change(|state| {
                                state.participants = participants.iter().cloned().collect();
                                state.afk.retain(|peer| peer != &id);
                            })
                            .await;
                        service
                            .change(|state| state.armed_peers.retain(|peer| peer != &id))
                            .await;
                        let _ = service.update_transcription().await;
                    }
                    RoomEvent::ParticipantActive(_) => {
                        let armed = service
                            .state
                            .lock_or_recover()
                            .transcription_armed;
                        if armed {
                            let _ = service
                                .publish("sion-transcribe-arm", json!({ "armed": true }))
                                .await;
                        }
                    }
                    RoomEvent::ActiveSpeakersChanged { speakers } => {
                        service
                            .change(|state| {
                                state.speakers = speakers
                                    .iter()
                                    .map(|speaker| speaker.identity().to_string())
                                    .filter(|speaker| speaker != &local_identity)
                                    .collect()
                            })
                            .await
                    }
                    RoomEvent::TrackPublished {
                        publication,
                        participant,
                    } => {
                        // Le catalogue suit la publication, pas la première
                        // image : un flux publié mais jamais encore abonné est
                        // déjà listé et cliquable, donc réadmissible.
                        if publication.kind() == TrackKind::Video {
                            let key = video_key(
                                &participant.identity().to_string(),
                                publication.source(),
                            );
                            service.remember_video_sid(&key, &publication.sid().to_string());
                            let camera = publication.source() == TrackSource::Camera;
                            let active = if camera {
                                let active = !publication.is_muted();
                                service.camera_track(
                                    &key,
                                    &publication.sid().to_string(),
                                    active,
                                );
                                active
                            } else {
                                true
                            };
                            if active {
                                service.video_add(&key, camera);
                            } else {
                                service.video_remove(&key);
                            }
                            service.reconcile_videos(&event_room, &mut videos).await;
                        }
                    }
                    RoomEvent::TrackSubscribed {
                        track,
                        publication,
                        participant,
                    } => {
                        if let RemoteTrack::Audio(track) = &track {
                            match publication.source() {
                                TrackSource::Microphone => service.apply_participant_gain(
                                    &participant.identity().to_string(),
                                    track,
                                ),
                                TrackSource::ScreenshareAudio => service.apply_share_gain(
                                    &participant.identity().to_string(),
                                    track,
                                ),
                                _ => {}
                            }
                        }
                        if let RemoteTrack::Video(_) = track {
                            let key = video_key(
                                &participant.identity().to_string(),
                                publication.source(),
                            );
                            service.remember_video_sid(&key, &publication.sid().to_string());
                            let camera = publication.source() == TrackSource::Camera;
                            if camera {
                                // Même règle qu'au Connected : SID courant,
                                // mute initial respecté.
                                let sid = publication.sid().to_string();
                                let active = !publication.is_muted();
                                service.camera_track(&key, &sid, active);
                                Self::apply_camera_receive_quality(&publication);
                                if !active {
                                    service.video_remove(&key);
                                }
                            }
                            if !camera || !publication.is_muted() {
                                service.video_add(&key, camera);
                            }
                            // Masquée par l'utilisateur avant ce
                            // (ré)abonnement : elle le reste. On ne touche
                            // `set_enabled` que sur une piste réellement
                            // abonnée et présente, jamais à l'audio.
                            if service
                                .hidden_videos
                                .lock_or_recover()
                                .contains(&key)
                                && publication.is_subscribed()
                                && publication.track().is_some()
                            {
                                publication.set_enabled(false);
                            }
                            service.reconcile_videos(&event_room, &mut videos).await;
                        } else if service
                            .state
                            .lock_or_recover()
                            .deafened
                        {
                            // AFK : le son se coupe, la vidéo ci-dessus reste
                            // publiée et reçue.
                            publication.set_subscribed(abonner_audio_apres_afk(true));
                        }
                    }
                    RoomEvent::TrackUnsubscribed {
                        publication,
                        participant,
                        ..
                    } => {
                        if publication.kind() == TrackKind::Video {
                            let key = video_key(
                                &participant.identity().to_string(),
                                publication.source(),
                            );
                            // Une clé encore listée ET admise est protégée :
                            // c'est le désabonnement de NOTRE suspension, ou
                            // celui d'une suspension déjà promue arrivé en
                            // retard. `TrackUnpublished` gère la fin réelle
                            // d'un flux admis. Une clé listée mais non admise
                            // sans marque est un vrai désabonnement : elle
                            // quitte le catalogue pour ne pas laisser un
                            // fantôme.
                            let listed = service.video_listed(&key);
                            let admitted = service.video_frame_allowed(&key);
                            // Un désabonnement tardif d'une piste remplacée ne
                            // consomme pas notre marque et ne retire jamais la
                            // nouvelle pompe/catalogue, caméra comme partage.
                            let sid = publication.sid().to_string();
                            if !service.video_sid_is_current(&key, &sid) {
                                continue;
                            }
                            let ours = service.take_suspended_unsubscribe(&key);
                            if !(listed && admitted) && !ours {
                                if publication.source() == TrackSource::Camera {
                                    // Nettoyage ciblé par SID, puis oubli.
                                    let _ = service.camera_unsubscribed(&key, &sid);
                                    service.forget_camera_track(&key);
                                }
                                videos.remove(&key);
                                service.frames.remove(&key);
                                service.video_remove(&key);
                                service.forget_video_sid(&key);
                                service.emit(VoiceEvent::RemoveVideo(key)).await;
                                service.reconcile_videos(&event_room, &mut videos).await;
                            }
                        }
                    }
                    RoomEvent::TrackUnpublished {
                        publication,
                        participant,
                    } => {
                        // Fin réelle : le propriétaire a retiré sa piste. Une
                        // caméra comme un partage quittent le catalogue, ce qui
                        // libère une place pour un flux en attente.
                        if publication.kind() == TrackKind::Video {
                            let key = video_key(
                                &participant.identity().to_string(),
                                publication.source(),
                            );
                            let sid = publication.sid().to_string();
                            if !service.video_sid_is_current(&key, &sid) {
                                // Publication remplacée : un `TrackUnpublished`
                                // tardif de l'ancien SID ne retire pas la
                                // nouvelle piste du catalogue.
                                continue;
                            }
                            service.take_suspended_unsubscribe(&key);
                            if publication.source() == TrackSource::Camera {
                                let _ = service.camera_unsubscribed(&key, &sid);
                                service.forget_camera_track(&key);
                            }
                            service.forget_video_sid(&key);
                            videos.remove(&key);
                            service.frames.remove(&key);
                            service.video_remove(&key);
                            service.emit(VoiceEvent::RemoveVideo(key)).await;
                            service.reconcile_videos(&event_room, &mut videos).await;
                        }
                    }
                    RoomEvent::TrackMuted {
                        participant,
                        publication,
                    } => {
                        // Caméra seulement : le mute du micro et du son du
                        // partage garde son traitement actuel.
                        if publication.source() == TrackSource::Camera
                            && publication.kind() == TrackKind::Video
                        {
                            let key = video_key(
                                &participant.identity().to_string(),
                                TrackSource::Camera,
                            );
                            let sid = publication.sid().to_string();
                            if service.video_sid_is_current(&key, &sid) {
                                service.remember_video_sid(&key, &sid);
                            }
                            if service.camera_muted(&key, &sid)
                                == crate::camera_reception::CameraUpdate::Hide
                            {
                                // La frame déjà dans la mailbox et celle en
                                // transit sur l'UI/PiP sont rejetées par le
                                // jeton de pompe et `video_frame_allowed` ;
                                // l'image et la fenêtre sont retirées tout
                                // de suite. La caméra muette quitte le
                                // catalogue (contrat `video_streams`).
                                service.video_remove(&key);
                                videos.remove(&key);
                                service.frames.remove(&key);
                                service.emit(VoiceEvent::RemoveVideo(key.clone())).await;
                                service.reconcile_videos(&event_room, &mut videos).await;
                            }
                        }
                    }
                    RoomEvent::TrackUnmuted {
                        participant,
                        publication,
                    } => {
                        if publication.source() == TrackSource::Camera
                            && publication.kind() == TrackKind::Video
                        {
                            let key = video_key(
                                &participant.identity().to_string(),
                                TrackSource::Camera,
                            );
                            let sid = publication.sid().to_string();
                            if service.video_sid_is_current(&key, &sid) {
                                service.remember_video_sid(&key, &sid);
                            }
                            if service.camera_unmuted(&key, &sid)
                                == crate::camera_reception::CameraUpdate::Show
                            {
                                // Aucune image n'est repeinte ici : la tuile
                                // revient à la première frame courante reçue.
                                // Le catalogue et l'admission décident si une
                                // pompe redémarre (budget inchangé).
                                service.video_add(&key, true);
                                if let TrackPublication::Remote(remote) = &publication {
                                    Self::apply_camera_receive_quality(remote);
                                }
                                log::info!(
                                    "[Sion][caméra] {key} réactivée, attente d'une frame courante"
                                );
                                service.reconcile_videos(&event_room, &mut videos).await;
                            }
                        }
                    }
                    RoomEvent::LocalTrackRepublished {
                        previous_sid,
                        publication,
                        ..
                    } => {
                        // LiveKit a republié notre piste après une reconnexion
                        // complète : le SID mémorisé pour l'arrêt devient
                        // périmé. Caméra seulement — micro, partage, témoin et
                        // reconnexion gardent leur comportement.
                        if publication.source() == TrackSource::Camera {
                            let mut guard = service.session.lock().await;
                            if let Some(camera) = guard
                                .as_mut()
                                .and_then(|session_state| session_state.camera.as_mut())
                            {
                                if camera.sid.as_ref() == Some(&previous_sid) {
                                    camera.sid = Some(publication.sid());
                                    log::info!(
                                        "[Sion][caméra] piste republiée {} -> {}",
                                        previous_sid,
                                        publication.sid()
                                    );
                                }
                            }
                        }
                    }
                    RoomEvent::Reconnecting => {
                        service.noter_evenement_connexion();
                        service.annuler_toutes_attentes_temoin(
                            "notre session LiveKit se reconnecte (coupure locale)",
                        );
                        log::info!("[Sion][vocal] LiveKit : reconnexion en cours (aucun témoin ne sera publié)");
                        service.change(|state| state.reconnecting = true).await
                    }
                    RoomEvent::Reconnected => {
                        service.noter_evenement_connexion();
                        service.annuler_toutes_attentes_temoin(
                            "notre session LiveKit vient de se reconnecter (coupure locale)",
                        );
                        // Une reprise de session ne rejoue pas les
                        // `ParticipantConnected` des pairs déjà présents : on
                        // resynchronise depuis le SFU, source de vérité, et on
                        // annule les attentes de témoin de ceux qui sont là.
                        let presents: Vec<String> = event_room
                            .remote_participants()
                            .keys()
                            .map(|identite| identite.as_str().to_owned())
                            .collect();
                        participants.clear();
                        for identite in &presents {
                            participants.insert(identite.clone());
                            service.annuler_attente_temoin(identite);
                            service.oublier_deconnexion_pair(identite);
                        }
                        // Le catalogue est reconstruit depuis le SFU, source
                        // de vérité, indépendamment des premières images :
                        // caméras actives et partages publiés. Les pompes de
                        // l'ancien moteur RTC sont arrêtées ; chacune sera
                        // recréée avec un nouveau jeton, ce qui rejette toute
                        // trame de l'ancienne génération.
                        let mut catalog = Vec::new();
                        for participant in event_room.remote_participants().values() {
                            let identity = participant.identity().to_string();
                            for publication in participant.track_publications().values() {
                                if publication.kind() != TrackKind::Video {
                                    continue;
                                }
                                let key = video_key(&identity, publication.source());
                                service.remember_video_sid(&key, &publication.sid().to_string());
                                let camera = publication.source() == TrackSource::Camera;
                                let active = if camera {
                                    let active = !publication.is_muted();
                                    service.camera_track(
                                        &key,
                                        &publication.sid().to_string(),
                                        active,
                                    );
                                    if active {
                                        Self::apply_camera_receive_quality(publication);
                                    }
                                    active
                                } else {
                                    true
                                };
                                if active {
                                    catalog.push((key, camera));
                                }
                            }
                        }
                        let catalog_keys: HashSet<String> =
                            catalog.iter().map(|(key, _)| key.clone()).collect();
                        let previous_keys = videos.keys();
                        for key in &previous_keys {
                            videos.remove(key);
                            // Invalide aussi le jeton : une pompe de l'ancien
                            // moteur RTC en pleine conversion ne peut pas
                            // insérer une image après la reconnexion.
                            service.frames.remove(key);
                        }
                        for key in previous_keys {
                            if catalog_keys.contains(&key) {
                                continue;
                            }
                            if key.starts_with("camera:") {
                                service.forget_camera_track(&key);
                            }
                            service.video_remove(&key);
                            service.frames.remove(&key);
                            service.emit(VoiceEvent::RemoveVideo(key)).await;
                        }
                        service.video_replace_catalog(catalog);
                        service.reconcile_videos(&event_room, &mut videos).await;
                        let nombre = presents.len();
                        service
                            .change(|state| {
                                state.participants = participants.iter().cloned().collect();
                                state.reconnecting = false;
                            })
                            .await;
                        log::info!(
                            "[Sion][vocal] LiveKit : session reprise, {nombre} pair(s) resynchronisé(s) depuis le SFU"
                        );
                        service.core.republier_voix().await;
                    }
                    RoomEvent::ConnectionStateChanged(state) => {
                        service.noter_evenement_connexion();
                        log::info!("[Sion][vocal] LiveKit : état de connexion {state:?} (aucun témoin ne sera publié)");
                        if state == ConnectionState::Reconnecting {
                            service.annuler_toutes_attentes_temoin(
                                "état de connexion LiveKit : reconnexion (coupure locale)",
                            );
                            service.change(|etat| etat.reconnecting = true).await;
                        }
                    }
                    RoomEvent::ConnectionQualityChanged {
                        quality,
                        participant,
                    } => {
                        if quality == ConnectionQuality::Lost
                            && participant.identity().as_str() == local_identity
                        {
                            service.noter_evenement_connexion();
                            service.annuler_toutes_attentes_temoin(
                                "qualité de connexion locale perdue (coupure locale)",
                            );
                            log::info!(
                                "[Sion][vocal] LiveKit : qualité de connexion locale perdue (aucun témoin ne sera publié)"
                            );
                        }
                    }
                    RoomEvent::Disconnected { reason } => {
                        if generation != service.generation.load(Ordering::Acquire) {
                            break;
                        }
                        let salon = service
                            .state
                            .lock_or_recover()
                            .room
                            .clone();
                        let (muet, sourd) = {
                            let controls = service
                                .controls
                                .lock_or_recover();
                            (controls.muted, controls.deafened)
                        };
                        service.cues.cancel_automatic();
                        service.reset_anti_rebond();
                        service.play_cue(
                            if reason == livekit::DisconnectReason::ParticipantRemoved {
                                crate::cues::Cue::Kick
                            } else {
                                crate::cues::Cue::Timeout
                            },
                        );
                        // Publie immédiatement un event Matrix de leave vide
                        // pour que les autres clients voient la déconnexion
                        // tout de suite, sans attendre l'expiration du TTL
                        // (jusqu'à 1h de fantôme sinon).
                        if tokio::time::timeout(Duration::from_secs(5), service.core.quitter_voix())
                            .await
                            .is_err()
                        {
                            log::warn!(
                                "[Sion][vocal] coupure : Matrix injoignable, départ non confirmé après 5 s"
                            );
                        }
                        service.capture_generation.store(0, Ordering::Release);
                        service.refresh_capture_gate();
                        // Une coupure de session invalide la tentative caméra ;
                        // l'état publié ne doit pas survivre au départ. Le flux
                        // local est coupé sans attendre la file de commandes.
                        let previous = service.camera_status();
                        service.next_camera_attempt();
                        if previous.attempt != 0 {
                            service.signal_camera_stop(previous.attempt);
                            service.forget_camera_preview(previous.attempt);
                        }
                        service
                            .camera
                            .lock_or_recover()
                            .stop();
                        service
                            .camera_tracks
                            .lock_or_recover()
                            .forget_all();
                        service
                            .change(|state| {
                                state.room = None;
                                state.connected = false;
                                state.local_identity = None;
                                state.reconnecting = false;
                                state.sharing = false;
                                // Plus de partage : le badge « Sans son » ne
                                // doit pas attendre le `Leave` en file.
                                state.share_audio_missing = false;
                                state.camera = false;
                                state.camera_state = Default::default();
                                // Plus de session : aucun badge de son ne doit
                                // survivre à la déconnexion.
                                reset_sound_badges(state);
                            })
                            .await;
                        service
                            .emit(VoiceEvent::Error(crate::i18n::args(
                                "gpui.callInterrupted",
                                &[("reason", format!("{reason:?}"))],
                            )))
                            .await;
                        if session_a_reprendre(reason) {
                            if let Some(salon) = salon {
                                service.demarrer_reprise(&salon, muet, sourd);
                            }
                        } else {
                            service.arreter_reprise("déconnexion non reprise");
                        }
                        service.enqueue(generation, VoiceCommand::ConnectionLost);
                        break;
                    }
                    RoomEvent::DataReceived {
                        payload,
                        topic,
                        participant,
                        ..
                    } => {
                        let data = serde_json::from_slice::<Value>(&payload).unwrap_or_default();
                        // `sion-afk` : sourdine annoncée par un pair (battement
                        // de 30 s). Elle coupe SON son chez lui, pas sa vidéo ;
                        // ici elle alimente le badge AFK et l'indicateur de
                        // parole, jamais un désabonnement vidéo.
                        if topic.as_deref() == Some("sion-afk") {
                            if let Some(participant) = participant.as_ref() {
                                let identity = participant.identity().to_string();
                                let deafened = data["deafened"].as_bool().unwrap_or(false);
                                let present = service
                                    .state
                                    .lock_or_recover()
                                    .afk
                                    .iter()
                                    .any(|id| id == &identity);
                                if present != deafened {
                                    log::info!(
                                        "[Sion][vocal] AFK rx {} deafened={}",
                                        identity,
                                        deafened
                                    );
                                    service
                                        .change(|state| {
                                            appliquer_afk(&mut state.afk, &identity, deafened);
                                        })
                                        .await;
                                }
                            }
                            continue;
                        }
                        if topic.as_deref() == Some("sion-transcribe-arm") {
                            if let Some(participant) = participant {
                                let identity = participant.identity().to_string();
                                let local = service
                                    .state
                                    .lock_or_recover()
                                    .local_identity
                                    .clone();
                                // L'utilisateur lui-même n'est jamais un pair ;
                                // un autre appareil du même compte en est un,
                                // comme dans Tauri. Un paquet inchangé ne
                                // déclenche aucun recompute.
                                let changed = service
                                    .change(|state| {
                                        note_remote_arm(
                                            local.as_deref(),
                                            &identity,
                                            data["armed"] == true,
                                            &mut state.armed_peers,
                                        )
                                    })
                                    .await;
                                if changed {
                                    // Une annonce ne démarre jamais le moteur :
                                    // comme `maybePropose` de Tauri, elle ne peut
                                    // que publier une proposition quand aucune
                                    // session n'existe. Le démarrage attend
                                    // l'écho Matrix durable du `start`.
                                    #[cfg(feature = "local-inference")]
                                    {
                                        // Toujours état puis sessions, jamais
                                        // l'inverse : `recover` et `update`
                                        // suivent le même ordre.
                                        let (armed, in_room, has_peers) = {
                                            let state = service
                                                .state
                                                .lock_or_recover();
                                            (
                                                state.transcription_armed,
                                                state.room.is_some(),
                                                !state.armed_peers.is_empty(),
                                            )
                                        };
                                        let no_session = service
                                            .transcript_sessions
                                            .lock_or_recover()
                                            .current()
                                            .is_none();
                                        let propose =
                                            armed && in_room && has_peers && no_session;
                                        if propose {
                                            // Ne pas bloquer la pompe LiveKit sur
                                            // un envoi Matrix : `maybePropose` de
                                            // Tauri est également différé.
                                            let task_service = service.clone();
                                            service.runtime.spawn(async move {
                                                if let Err(error) =
                                                    task_service.update_transcription().await
                                                {
                                                    task_service
                                                        .emit(VoiceEvent::Error(
                                                            error.to_string(),
                                                        ))
                                                        .await;
                                                }
                                            });
                                        }
                                    }
                                }
                            }
                            continue;
                        }
                        // `sion-cursor` : position normalisée du pointeur d'un
                        // spectateur. Elle ne sert qu'à l'overlay du partageur,
                        // que la capture incruste dans la vidéo : les
                        // spectateurs ne repeignent rien par-dessus.
                        // Traité avant le filtre `mxc://`, qui ne concerne que
                        // les sons et les mèmes.
                        if topic.as_deref() == Some("sion-cursor") {
                            let identity = participant
                                .as_ref()
                                .map(|participant| participant.identity().to_string())
                                .unwrap_or_default();
                            if data["expire"] == true {
                                service.push_cursor_to_overlay(
                                    "sion-cursor",
                                    &data,
                                    &identity,
                                    None,
                                    None,
                                );
                                continue;
                            }
                            if let (Some(x), Some(y)) = (data["x"].as_f64(), data["y"].as_f64()) {
                                let name = data["n"]
                                    .as_str()
                                    .map(str::to_owned)
                                    .filter(|name| !name.trim().is_empty())
                                    .or_else(|| {
                                        participant.as_ref().and_then(|participant| {
                                            let name = participant.name();
                                            (!name.trim().is_empty()).then_some(name)
                                        })
                                    })
                                    .unwrap_or_else(|| identity.clone());
                                service.push_cursor_to_overlay(
                                    "sion-cursor",
                                    &data,
                                    &identity,
                                    Some(&name),
                                    Some((x as f32, y as f32)),
                                );
                            }
                            continue;
                        }
                        // `sion-cursor-click` : clic d'un spectateur sur un
                        // partage. Même protocole que le client Tauri.
                        if topic.as_deref() == Some("sion-cursor-click") {
                            if data["click"] == true {
                                if let (Some(x), Some(y)) = (data["x"].as_f64(), data["y"].as_f64()) {
                                    let identity = participant
                                        .as_ref()
                                        .map(|p| p.identity().to_string())
                                        .unwrap_or_default();
                                    let name = data["n"]
                                        .as_str()
                                        .map(str::to_owned)
                                        .filter(|n| !n.trim().is_empty())
                                        .or_else(|| {
                                            participant.as_ref().and_then(|p| {
                                                let n = p.name();
                                                (!n.trim().is_empty()).then_some(n)
                                            })
                                        })
                                        .unwrap_or_else(|| identity.clone());
                                    service.push_cursor_to_overlay(
                                        "sion-cursor-click",
                                        &data,
                                        &identity,
                                        Some(&name),
                                        Some((x as f32, y as f32)),
                                    );
                                }
                            }
                            continue;
                        }
                        // Badge « son en cours » : Tauri le pose à la réception
                        // (`voice_native.rs:1328`), avant la garde de sourdine ;
                        // la lecture, elle, reste conditionnée par la sourdine
                        // et par le réglage Soundboard. Un paquet sans `mxc`
                        // ou sans emoji ne peint rien, comme `SoundboardPayload`.
                        if topic.as_deref() == Some("sion-soundboard") {
                            if let Some(participant) = participant.as_ref() {
                                let identity = participant.identity().to_string();
                                if let (Some(_), Some(emoji)) =
                                    (data["mxc"].as_str(), data["emoji"].as_str())
                                {
                                    if !identity.is_empty() {
                                        // Un `mxc` vide suffit à Tauri pour
                                        // parser le paquet : le badge est posé,
                                        // seule la lecture vérifie le préfixe.
                                        let duration = data["duration"].as_u64().unwrap_or(0);
                                        service
                                            .show_sound_badge(&identity, emoji, duration, generation)
                                            .await;
                                    }
                                }
                            }
                        }
                        if service
                            .state
                            .lock_or_recover()
                            .deafened
                        {
                            continue;
                        }
                        let source = data["mxc"].as_str().unwrap_or_default().to_owned();
                        if !source.starts_with("mxc://") {
                            continue;
                        }
                        let service = service.clone();
                        let sender_name = participant
                            .as_ref()
                            .map(|participant| {
                                let identity = participant.identity().to_string();
                                service.display_name(&identity, &participant.name())
                            })
                            .unwrap_or_else(|| "Participant".into());
                        let sender = participant
                            .map(|participant| participant.identity().to_string())
                            .unwrap_or_default();
                        let request = if topic.as_deref() == Some("sion-memeboard") {
                            if !service.allow_meme(&sender) {
                                continue;
                            }
                            let Some(request) = service.reserve_meme(generation) else {
                                continue;
                            };
                            Some(request)
                        } else {
                            None
                        };
                        let badge_identity = sender.clone();
                        let badge_emoji = data["emoji"].as_str().unwrap_or("🔊").to_owned();
                        let sound_duration = data["duration"].as_u64().unwrap_or(0);
                        let meme_duration = data["duration"]
                            .as_u64()
                            .unwrap_or(MEME_BADGE_MAX_MS)
                            .min(MEME_BADGE_MAX_MS);
                        service.runtime.clone().spawn(async move {
                            match topic.as_deref() {
                                Some("sion-soundboard") => {
                                    let played = service
                                        .play_sound(
                                            &source,
                                            data["gain"].as_f64().unwrap_or(1.).clamp(0., 3.)
                                                as f32,
                                        )
                                        .await;
                                    match played {
                                        // `measuredMs ?? data.duration` : la
                                        // lecture acceptée repousse l'échéance,
                                        // un board coupé ou la sourdine non.
                                        Ok(Some(measured)) => {
                                            let duration = announced_sound_badge_ms(
                                                Some(measured),
                                                sound_duration,
                                            );
                                            service
                                                .show_sound_badge(
                                                    &badge_identity,
                                                    &badge_emoji,
                                                    duration,
                                                    generation,
                                                )
                                                .await;
                                        }
                                        Ok(None) => {}
                                        Err(error) => {
                                            log::warn!("Lecture reçue : {error}");
                                        }
                                    }
                                }
                                Some("sion-memeboard") => {
                                    let result = service
                                        .play_meme(
                                            request.expect("réservation du mème"),
                                            &source,
                                            data["gain"].as_f64().unwrap_or(1.).clamp(0., 3.)
                                                as f32,
                                            sender_name,
                                            generation,
                                        )
                                        .await;
                                    match result {
                                        // Mème distant : badge 🎬 seulement
                                        // après les gardes et un déclenchement
                                        // valide, comme `recevoirMeme`.
                                        Ok(()) => {
                                            service
                                                .show_sound_badge(
                                                    &badge_identity,
                                                    "🎬",
                                                    meme_duration,
                                                    generation,
                                                )
                                                .await;
                                        }
                                        Err(error) => {
                                            log::warn!("Lecture reçue : {error}");
                                        }
                                    }
                                }
                                _ => {}
                            }
                        });
                    }
                    _ => {}
                }
            }
            drop(videos);
            // Keep the room alive for all callbacks above, not for a detached UI.
            drop(event_room);
        });
        let weak = Arc::downgrade(self);
        let meter_task = self.runtime.spawn(async move {
            let mut detector = crate::speaking::RmsSpeakingDetector::new();
            let mut muted_alert = settings::MutedSpeakDetector::default();
            let mut sequence = sion_native_audio::capture_level().0;
            let mut garde = GardeCapture::new(Instant::now());
            let mut clock = tokio::time::interval(Duration::from_millis(50));
            clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                clock.tick().await;
                let Some(service) = weak.upgrade() else {
                    break;
                };
                if generation != service.generation.load(Ordering::Acquire) {
                    break;
                }
                let (next, rms) = sion_native_audio::capture_level();
                let fresh = next != sequence;
                let maintenant = Instant::now();
                if fresh {
                    garde.trame(maintenant);
                } else if service.controls.lock_or_recover().capture_muted() {
                    garde.micro_coupe(maintenant);
                } else if let Some(essai) =
                    garde.reconstruire(maintenant, sion_native_audio::device_interrupted())
                {
                    let service = service.clone();
                    service
                        .runtime
                        .clone()
                        .spawn(service.reconstruire_audio(essai, generation));
                }
                let alert = {
                    let controls = service.controls.lock_or_recover();
                    let preferences = service.preferences.lock_or_recover();
                    muted_alert.check(
                        fresh,
                        rms,
                        controls.muted
                            && !controls.deafened
                            && !preferences.push_to_talk
                            && preferences.muted_speak_alert,
                        preferences.mic_threshold,
                        std::time::Instant::now(),
                    )
                };
                if alert {
                    settings::play_muted_alert();
                    let _ = service
                        .events
                        .try_send(Event::Voice(VoiceEvent::MutedSpeak));
                }
                let level = if next != sequence && sion_native_audio::device_capture_allowed() {
                    rms
                } else {
                    0.
                };
                sequence = next;
                if let Some(speaking) = detector.push_rms(level) {
                    service
                        .change(|state| state.local_speaking = speaking)
                        .await;
                }
            }
        });
        let service = self.clone();
        let afk_task = self.runtime.spawn(async move {
            // Battement AFK de 30 s, comme `useLiveKit.ts` : un état manqué
            // (pair arrivé pendant notre sourdine, paquet perdu) se répare.
            let mut tick = tokio::time::interval(Duration::from_secs(30));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            tick.tick().await;
            loop {
                tick.tick().await;
                if generation != service.generation.load(Ordering::Acquire) {
                    break;
                }
                service.publish_afk(false).await;
            }
        });
        *self.session.lock().await = Some(Session {
            room,
            audio,
            audio_selection,
            audio_quality: preferences.audio_quality.clone(),
            microphone,
            tasks: SessionTasks(vec![key_task, repair_task, event_task, meter_task, afk_task]),
            capture: None,
            camera: None,
        });
        *CAMERA_SERVICE
            .get_or_init(|| Mutex::new(Weak::new()))
            .lock_or_recover() = Arc::downgrade(self);
        // Nouveau salon : les sessions et armements du précédent ne doivent
        // jamais décider de ce que fait ce moteur-ci.
        #[cfg(feature = "local-inference")]
        {
            self.transcript_sessions.lock_or_recover().clear();
            self.v2_sessions.lock_or_recover().clear();
            self.v2_created.lock_or_recover().take();
            self.v2_created_linked.store(false, Ordering::Release);
            self.v2_join_requested.lock_or_recover().clear();
            self.transcript_join_retrying.lock_or_recover().clear();
            self.transcript_proposed.store(false, Ordering::Release);
        }
        self.change(|state| {
            state.room = Some(room_id);
            state.connecting = false;
            // L'identité exacte de cet appareil : seule la ligne qui la porte
            // est « moi », les autres appareils du compte restent des pairs.
            state.local_identity = Some(identity.clone());
            state.armed_peers.clear();
            state.transcript_link = None;
            state.transcript_member = false;
            state.transcript_waiting = false;
            state.transcript_wait_retry = false;
            state.transcript_joined_at = None;
            // Nouvelle session : les badges d'un appel précédent ne doivent
            // jamais réapparaître, même en rejoignant le même salon.
            reset_sound_badges(state);
        })
        .await;
        self.capture_generation.store(generation, Ordering::Release);
        self.refresh_capture_gate();
        // Best-effort initial AFK, comme Tauri : la jonction remet la sourdine
        // à zéro, les pairs déjà présents doivent l'apprendre.
        self.publish_afk(false).await;
        self.play_cue(crate::cues::Cue::Join);
        log::info!("[Sion GPUI] appel connecté : {identity}");
        Ok(())
    }

    /// Même chose pour le son d'un partage : `ScreenShareAudio` porte l'audio
    /// système du partageur, et son volume est indépendant de sa voix.
    fn apply_share_gain(&self, key: &str, track: &RemoteAudioTrack) {
        let gain = self.preferences.lock_or_recover().share_volume_gain(key);
        if !track.rtc_track().set_volume(gain as f64) {
            log::warn!("Volume du partage refusé par WebRTC");
        }
    }

    fn apply_participant_gain(&self, identity: &str, track: &RemoteAudioTrack) {
        let preferences = self.preferences.lock_or_recover();
        let gain = preferences.participant_gain(identity);
        if !track.rtc_track().set_volume(gain as f64) {
            log::warn!("Volume individuel refusé par WebRTC");
        }
    }

    async fn apply_participant_volumes(&self) {
        if let Some(session) = self.session.lock().await.as_ref() {
            for participant in session.room.remote_participants().values() {
                for publication in participant.track_publications().values() {
                    match publication.source() {
                        TrackSource::Microphone => {
                            if let Some(RemoteTrack::Audio(track)) = publication.track() {
                                self.apply_participant_gain(
                                    &participant.identity().to_string(),
                                    &track,
                                );
                            }
                        }
                        TrackSource::ScreenshareAudio => {
                            if let Some(RemoteTrack::Audio(track)) = publication.track() {
                                self.apply_share_gain(
                                    &participant.identity().to_string(),
                                    &track,
                                );
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn recently_kicked(&self, id: &str) -> bool {
        self.recent_kicks
            .lock_or_recover()
            .iter()
            .any(|(user, time)| {
                time.elapsed() < Duration::from_secs(8)
                    && (user == id || id.starts_with(&format!("{user}:")))
            })
    }
    async fn moderation_event(
        &self,
        event: sion_matrix::EvenementSion,
        generation: u64,
    ) -> Result<()> {
        if event.type_ != "com.sion.voice_kick"
            || chrono::Utc::now()
                .timestamp_millis()
                .saturating_sub(event.ts)
                > 60_000
        {
            return Ok(());
        }
        let Some(target) = event.content["kicked_user"]
            .as_str()
            .filter(|id| !id.is_empty())
        else {
            return Ok(());
        };
        if self.state.lock_or_recover().room.as_ref() != Some(&event.salon) {
            return Ok(());
        }
        let details = self.core.details_salon(&event.salon).await?;
        if generation != self.generation.load(Ordering::Acquire)
            || self.state.lock_or_recover().room.as_ref() != Some(&event.salon)
        {
            return Ok(());
        }

        if !details
            .membres
            .iter()
            .any(|m| m.user_id == event.sender && m.power_level >= 50)
            || self.recently_kicked(target)
        {
            return Ok(());
        }
        {
            let mut recent = self.recent_kicks.lock_or_recover();
            recent.retain(|_, time| time.elapsed() < Duration::from_secs(8));
            recent.insert(target.to_owned(), std::time::Instant::now());
        }
        let local = self
            .core
            .client()
            .await
            .and_then(|c| c.user_id().map(ToString::to_string));
        if local.as_deref() == Some(target) {
            // Resolving Matrix data can overlap a user-initiated room change.
            // Only the session which received this event may be disconnected.
            if self
                .generation
                .compare_exchange(
                    generation,
                    generation + 1,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_err()
            {
                return Ok(());
            }
            self.capture_generation.store(0, Ordering::Release);
            self.refresh_capture_gate();
            self.cues.cancel_automatic();
            self.reset_anti_rebond();
            self.play_cue(crate::cues::Cue::Kick);
            crate::meme_overlay::arreter();
            // Auteur et raison du bandeau, comme Tauri (`evenementsSion.ts`) :
            // le nom envoyé avec l'éjection, sinon celui du salon.
            let by = event.content["kicked_by_name"]
                .as_str()
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    details
                        .membres
                        .iter()
                        .find(|m| m.user_id == event.sender)
                        .map(|m| m.display_name.clone())
                        .filter(|name| !name.is_empty())
                })
                .unwrap_or_else(|| event.sender.clone());
            let reason = event.content["reason"]
                .as_str()
                .map(str::trim)
                .filter(|reason| !reason.is_empty())
                .map(str::to_owned);
            log::warn!("[Sion][vocal] éjecté du vocal par {by}");
            let _transition = self.transition.lock().await;
            if self.generation.load(Ordering::Acquire) == generation + 1 {
                self.leave_inner().await;
                self.emit(VoiceEvent::Kicked {
                    room: event.salon.clone(),
                    by,
                    reason,
                })
                .await;
            }
        } else {
            self.play_cue(crate::cues::Cue::MemberKicked);
        }
        Ok(())
    }

    fn import_key(&self, key: &sion_matrix::CleMedia, room: Option<&Room>) {
        self.keys.set_key(
            &key.identite.clone().into(),
            key.index as i32,
            key.cle.clone(),
        );
        let own =
            room.is_some_and(|room| room.local_participant().identity().as_str() == key.identite);
        if own {
            *self.own_key.lock_or_recover() = Some(key.clone());
            if let Some(room) = room {
                for ((identity, _), cryptor) in room.e2ee_manager().frame_cryptors() {
                    if identity.as_str() == key.identite {
                        cryptor.set_key_index(key.index as i32);
                    }
                }
            }
        }
    }

    /// Reconstruit le moteur audio quand le micro ne livre plus rien en plein
    /// appel (voir `GardeCapture`) : nouvelle connexion au serveur audio,
    /// lecture et capture reprises. Un premier échec est signalé.
    async fn reconstruire_audio(self: Arc<Self>, essai: usize, generation: u64) {
        let audio = match self.session.lock().await.as_ref() {
            Some(session) => session.audio.clone(),
            None => return,
        };
        if generation != self.generation.load(Ordering::Acquire) {
            return;
        }
        log::warn!(
            "[Sion][vocal] micro muet depuis {} s : reconstruction du moteur audio (essai {essai})",
            SILENCE_CAPTURE.as_secs()
        );
        match tokio::task::spawn_blocking(move || audio.restart()).await {
            Ok(Ok(())) => {
                log::info!("[Sion][vocal] moteur audio reconstruit (essai {essai})")
            }
            Ok(Err(error)) => {
                log::warn!(
                    "[Sion][vocal] reconstruction du moteur audio échouée (essai {essai}) : {error}"
                );
                if essai == 1 && generation == self.generation.load(Ordering::Acquire) {
                    self.emit(VoiceEvent::Error(
                        t("gpui.voiceAudioServerUnavailable").to_owned(),
                    ))
                    .await;
                }
            }
            Err(error) => log::warn!(
                "[Sion][vocal] reconstruction du moteur audio interrompue (essai {essai}) : {error}"
            ),
        }
    }

    fn reprise_courante(&self) -> Option<RepriseVocale> {
        self.reprise
            .lock_or_recover()
            .as_ref()
            .map(|reprise| RepriseVocale {
                room: reprise.room.clone(),
                attempt: reprise.attempt,
            })
    }

    /// Publie `reprise` dans l'instantané sans passer par `change` : appelable
    /// depuis `dispatch`, hors tâche asynchrone.
    fn publier_reprise(&self) {
        let reprise = self.reprise_courante();
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if state.reprise == reprise {
            return;
        }
        state.reprise = reprise;
        let _ = self
            .events
            .try_send(Event::Voice(VoiceEvent::State(state.clone())));
    }

    /// Démarre la reprise après une session subie perdue ou un Join échoué.
    /// `muet` et `sourd` sont l'état d'avant la perte, restauré à chaque essai.
    fn demarrer_reprise(self: &Arc<Self>, room: &str, muet: bool, sourd: bool) {
        let token = self.reprise_token.fetch_add(1, Ordering::AcqRel) + 1;
        *self.reprise.lock_or_recover() = Some(RepriseEnCours {
            room: room.to_owned(),
            attempt: 0,
            debut: Instant::now(),
            muet,
            sourd,
        });
        self.publier_reprise();
        *self.reprise_resultat.lock_or_recover() = None;
        log::info!("[Sion][voix] reconnexion : session perdue, reprise de {room}");
        let weak = Arc::downgrade(self);
        self.runtime.spawn(async move {
            Self::boucle_reprise(weak, token).await;
        });
    }

    /// Abandon (bouton), raccrochage, autre salon, déconnexion du compte.
    fn arreter_reprise(&self, raison: &str) {
        let actif = self.reprise.lock_or_recover().take().is_some();
        if !actif {
            return;
        }
        self.reprise_token.fetch_add(1, Ordering::AcqRel);
        self.publier_reprise();
        log::info!("[Sion][voix] reconnexion : arrêt ({raison})");
    }

    fn noter_resultat_reprise(&self, ok: bool) {
        *self.reprise_resultat.lock_or_recover() = Some(ok);
        self.reprise_issue.notify_waiters();
    }

    async fn boucle_reprise(weak: Weak<Self>, token: u64) {
        loop {
            let Some(service) = weak.upgrade() else { return };
            if token != service.reprise_token.load(Ordering::Acquire) {
                return;
            }
            let Some(plan) = service.reprise.lock_or_recover().clone() else {
                return;
            };
            if !reprise_encore_utile(plan.debut.elapsed()) {
                service.arreter_reprise("délai de 30 minutes écoulé");
                return;
            }
            let pause = pause_reprise(plan.attempt);
            log::info!(
                "[Sion][voix] reconnexion : nouvel essai dans {}s",
                pause.as_secs()
            );
            drop(service);
            tokio::time::sleep(pause).await;
            let Some(service) = weak.upgrade() else { return };
            if token != service.reprise_token.load(Ordering::Acquire) {
                return;
            }
            if service.join_in_flight.load(Ordering::Acquire) {
                log::info!(
                    "[Sion][voix] reconnexion : join déjà en cours, essai replanifié"
                );
                continue;
            }
            let attempt = {
                let mut slot = service.reprise.lock_or_recover();
                let Some(reprise) = slot.as_mut() else { return };
                reprise.attempt = reprise.attempt.saturating_add(1);
                reprise.attempt
            };
            service.publier_reprise();
            log::info!("[Sion][voix] reconnexion : essai {attempt}");
            let notified = service.reprise_issue.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            service.dispatch(VoiceCommand::RepriseAttempt(plan.room.clone()));
            if tokio::time::timeout(Duration::from_secs(120), &mut notified)
                .await
                .is_err()
            {
                log::warn!(
                    "[Sion][voix] reconnexion : essai {attempt} sans issue après 120 s"
                );
            }
            if token != service.reprise_token.load(Ordering::Acquire) {
                return;
            }
            let ok = service.reprise_resultat.lock_or_recover().take();
            match ok {
                Some(true) => {
                    log::info!(
                        "[Sion][voix] reconnexion : salon rejoint à l'essai {attempt}"
                    );
                    return;
                }
                Some(false) => {}
                None => {}
            }
        }
    }

    /// Un Join manuel réussi arrête la reprise ; un échec non définitif la
    /// démarre sur ce salon (y compris l'auto-join du démarrage).
    async fn fin_join(self: &Arc<Self>, room: &str, generation: u64, result: &Result<()>) {
        if result.is_ok() {
            self.arreter_reprise("salon rejoint");
            return;
        }
        if generation != self.generation.load(Ordering::Acquire) {
            return;
        }
        if self.state.lock_or_recover().room.as_deref() == Some(room) {
            return;
        }
        let message = result
            .as_ref()
            .err()
            .map(|error| format!("{error:#}"))
            .unwrap_or_default();
        let definitif = result.as_ref().err().is_some_and(echec_connexion_definitif);
        if definitif {
            log::info!("[Sion][voix] reconnexion : échec définitif, pas de reprise ({message})");
            return;
        }
        let (muet, sourd) = {
            let controls = self.controls.lock_or_recover();
            (controls.muted, controls.deafened)
        };
        log::info!("[Sion][voix] reconnexion : join de {room} échoué, reprise programmée");
        self.demarrer_reprise(room, muet, sourd);
    }

    pub async fn leave(&self) {
        self.arreter_reprise("départ volontaire");
        self.join_in_flight.store(false, Ordering::Release);
        self.cues.cancel_automatic();
        self.reset_anti_rebond();
        crate::meme_overlay::arreter();
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.cancel_join.notify_waiters();
        self.controls.lock_or_recover().release();
        self.refresh_capture_gate();
        let _transition = self.transition.lock().await;
        self.leave_inner().await;
    }
    async fn leave_inner(&self) {
        crate::meme_overlay::arreter();
        // Invalide un démarrage de partage encore dans le sélecteur système.
        self.share_attempt.fetch_add(1, Ordering::AcqRel);
        self.hidden_videos.lock_or_recover().clear();
        // Fin de session : aucune cible de pointeur ne doit survivre à
        // l'appel, et les paquets encore enfilés sont jetés.
        self.cursor_generation.fetch_add(1, Ordering::AcqRel);
        self.cursor_targets.lock_or_recover().clear();
        self.pip_cursor_targets.lock_or_recover().clear();
        // Fin d'appel : aucun catalogue, focus ou file d'admission vidéo ne
        // survit à la session.
        self.video.lock_or_recover().clear();
        self.suspended_unsubscribes.lock_or_recover().clear();
        self.video_sids.lock_or_recover().clear();
        self.video_suspended.lock_or_recover().clear();
        self.capture_generation.store(0, Ordering::Release);
        self.refresh_capture_gate();
        {
            let mut state = self.state.lock_or_recover();
            state.transcription_armed = false;
            state.armed_peers.clear();
            state.transcript_link = None;
            state.transcript_member = false;
            state.transcript_waiting = false;
            state.transcript_wait_retry = false;
            state.transcript_joined_at = None;
        }
        #[cfg(feature = "local-inference")]
        if let Some(transcription) = self.transcription.lock().await.take() {
            let _ = tokio::task::spawn_blocking(move || transcription.0.stop()).await;
        }
        // Fin d'appel : toute tentative caméra est invalidée avant de libérer
        // la capture ; un retour tardif ne peut plus publier ni rouvrir l'état.
        let previous = self.camera_status();
        self.next_camera_attempt();
        if previous.attempt != 0 {
            self.signal_camera_stop(previous.attempt);
            self.forget_camera_preview(previous.attempt);
        }
        {
            let mut machine = self.camera.lock_or_recover();
            machine.stop();
        }
        let session = self.session.lock().await.take();
        if let Some(mut session) = session {
            // Couper la capture micro avant toute fermeture : l'ADM Pulse ne
            // doit plus alimenter le flux sortant pendant le démontage.
            session.microphone.mute();
            match session.audio.stop_recording() {
                Ok(()) => log::info!("[Sion][vocal] sortie : micro coupé"),
                Err(error) => log::warn!(
                    "[Sion][vocal] sortie : arrêt de la capture refusé ({error})"
                ),
            }
            if let Some(mut capture) = session.capture.take() {
                capture.stop.store(true, Ordering::Release);
                if capture.audio_sid.take().is_some() {
                    let _ =
                        tokio::task::spawn_blocking(crate::system_audio::system_audio_stop).await;
                }
            }
            // Joindre les fils de capture hors du verrou de session : l'arrêt
            // de la caméra ne bloque ni les autres commandes ni l'UI.
            if let Some(camera) = session.camera.take() {
                let _ = tokio::task::spawn_blocking(move || drop(camera)).await;
            }
            session.tasks.abort();
            // La tâche possède toute la session : même si l'UI n'attend que
            // 5 s, elle n'est jamais annulée en plein `close()`. La fermeture
            // précédente, si elle tourne encore, est attendue d'abord : deux
            // ADM ne doivent jamais coexister.
            let precedente = self.pending_close.lock().await.take();
            let mut fermeture = self.runtime.spawn(async move {
                if let Some(precedente) = precedente {
                    let _ = precedente.await;
                }
                session.fermer().await;
            });
            // Un JoinHandle terminé ne doit jamais être ré-attendu (tokio
            // panique « polled after completion ») : ne le garder que si la
            // fermeture tourne encore.
            if tokio::time::timeout(Duration::from_secs(5), &mut fermeture)
                .await
                .is_err()
            {
                log::info!(
                    "[Sion][vocal] sortie : fermeture de salle poursuivie en arrière-plan"
                );
                *self.pending_close.lock().await = Some(fermeture);
            }
        }
        // Sans DNS, Matrix peut ne jamais répondre : borner pour que l'UI
        // passe à l'état suivant sans attendre le réseau.
        match tokio::time::timeout(Duration::from_secs(5), self.core.quitter_voix()).await {
            Ok(()) => log::info!("[Sion][vocal] sortie : participation Matrix retirée"),
            Err(_) => log::warn!(
                "[Sion][vocal] sortie : Matrix injoignable, départ non confirmé après 5 s"
            ),
        }
        // Fin d'appel : aucune session adoptée ni id terminé ne survit au
        // salon, et une proposition en vol ne doit pas armer le suivant.
        #[cfg(feature = "local-inference")]
        {
            self.transcript_sessions.lock_or_recover().clear();
            self.v2_sessions.lock_or_recover().clear();
            self.v2_created.lock_or_recover().take();
            self.v2_created_linked.store(false, Ordering::Release);
            self.v2_join_requested.lock_or_recover().clear();
            self.transcript_join_retrying.lock_or_recover().clear();
            self.transcript_proposed.store(false, Ordering::Release);
        }
        self.frames.clear();
        // Fin d'appel : plus de partage, donc plus d'overlay ni de cible de
        // curseurs ; l'identité LiveKit locale ne vaut plus.
        self.sync_cursor_overlay();
        self.own_identity.lock_or_recover().take();
        self.change(|state| {
            let (muted, deafened) = (state.muted, state.deafened);
            // Une reprise en cours survit à la remise à zéro de la session.
            let reprise = state.reprise.clone();
            *state = VoiceSnapshot {
                muted,
                deafened,
                reprise,
                ..Default::default()
            };
        })
        .await;
        // L'état ne partage plus : fermer l'overlay s'il était encore ouvert.
        self.sync_cursor_overlay();
    }

    /// Applique le plan d'abonnement de l'admission aux pistes LiveKit et aux
    /// pompes. Appelée seulement quand le catalogue ou la vue change, jamais à
    /// chaque trame. Une clé suspendue garde son entrée de catalogue ; ses
    /// pixels, sa pompe et sa trame en attente sont retirés, et l'UI reçoit
    /// `VideoSuspended` (pas `RemoveVideo`).
    ///
    /// Ordre du plan : désabonnements d'abord (libère la bande passante), puis
    /// abonnements dans l'ordre d'admission (focus, visibles, reste).
    async fn reconcile_videos(&self, room: &Room, videos: &mut VideoTasks) {
        let (plan, streams, focused) = {
            let admission = self.video.lock_or_recover();
            (
                admission.plan(&videos.keys()),
                admission.snapshot(),
                admission.focus_key().map(str::to_owned),
            )
        };
        let catalog: HashMap<String, bool> = streams
            .iter()
            .map(|stream| (stream.key.clone(), stream.receiving))
            .collect();
        // Synchronisation autoritaire des abonnements, y compris pour un flux
        // que LiveKit a auto-abonné avant nous : un flux listé mais non admis
        // est réellement désinscrit même s'il n'a jamais eu de pompe. Une clé
        // absente du catalogue (caméra muette) garde son abonnement comme
        // avant. Les marques de suspension couvrent l'événement tardif.
        // Une seule demande d'abonnement par clé et par réconciliation : la
        // boucle autoritaire ci-dessous couvre les publications visibles, le
        // plan ne doit pas renvoyer un second `set_subscribed(true)` pendant
        // que le SDK n'a pas encore reflété le premier.
        let mut subscribe_requested: HashSet<String> = HashSet::new();
        for participant in room.remote_participants().values() {
            let identity = participant.identity().to_string();
            for publication in participant.track_publications().values() {
                if publication.kind() != TrackKind::Video {
                    continue;
                }
                let key = video_key(&identity, publication.source());
                // Une publication remplacée peut rester listée un instant :
                // seul le SID courant de la clé peut être abonné/désabonné.
                if !self.video_sid_is_current(&key, &publication.sid().to_string()) {
                    continue;
                }
                match catalog.get(&key) {
                    Some(true) => {
                        subscribe_requested.insert(key.clone());
                        if !publication.is_subscribed() {
                            publication.set_subscribed(true);
                            match publication.source() {
                                TrackSource::Camera => {
                                    Self::apply_camera_receive_quality(publication)
                                }
                                TrackSource::Screenshare => Self::apply_screen_receive_quality(
                                    publication,
                                    focused.as_deref() == Some(key.as_str()),
                                ),
                                _ => {}
                            }
                        }
                    }
                    Some(false) => {
                        if publication.is_subscribed() {
                            // Marque AVANT la demande : le TrackUnsubscribed
                            // peut être dispatché avant que la boucle ne
                            // reprenne la main.
                            self.mark_suspended_unsubscribe(&key);
                            publication.set_subscribed(false);
                        }
                    }
                    None => {}
                }
            }
        }
        // Le catalogue est publié avant les événements de suspension : quand
        // l'UI reçoit `VideoSuspended`, `video_streams` dit déjà `receiving:
        // false` et garde l'entrée.
        let suspended_now: HashSet<String> = streams
            .iter()
            .filter(|stream| !stream.receiving)
            .map(|stream| stream.key.clone())
            .collect();
        self.change(|state| state.video_streams = streams).await;
        let to_announce: Vec<String> = {
            let mut announced = self.video_suspended.lock_or_recover();
            let mut to_announce = Vec::new();
            for key in &suspended_now {
                if announced.insert(key.clone()) {
                    to_announce.push(key.clone());
                }
            }
            announced.retain(|key| suspended_now.contains(key));
            to_announce
        };
        for key in to_announce {
            self.emit(VoiceEvent::VideoSuspended(key)).await;
        }
        for command in plan {
            match command {
                SubscriptionCommand::Unsubscribe { key } => {
                    videos.remove(&key);
                    self.frames.remove(&key);
                    if !self.video_listed(&key) {
                        self.emit(VoiceEvent::RemoveVideo(key)).await;
                    }
                }
                SubscriptionCommand::Subscribe { key, focus } => {
                    self.take_suspended_unsubscribe(&key);
                    let mut found = false;
                    for participant in room.remote_participants().values() {
                        let identity = participant.identity().to_string();
                        for publication in participant.track_publications().values() {
                            if publication.kind() != TrackKind::Video {
                                continue;
                            }
                            if video_key(&identity, publication.source()) != key {
                                continue;
                            }
                            if !self.video_sid_is_current(&key, &publication.sid().to_string()) {
                                continue;
                            }
                            let remote = publication;
                            found = true;
                            if !subscribe_requested.contains(&key) {
                                remote.set_subscribed(true);
                            }
                            match remote.source() {
                                TrackSource::Camera => Self::apply_camera_receive_quality(remote),
                                TrackSource::Screenshare => {
                                    Self::apply_screen_receive_quality(remote, focus)
                                }
                                _ => {}
                            }
                            if let Some(RemoteTrack::Video(track)) = remote.track() {
                                if !videos.contains(&key) {
                                    let flag = Arc::new(AtomicBool::new(focus));
                                    let handle = self.video_pump(
                                        key.clone(),
                                        track.rtc_track(),
                                        flag.clone(),
                                    );
                                    videos.insert(key.clone(), handle, flag);
                                    // Partage seulement : chaque pompe neuve
                                    // (re)arme le chien de garde sur son SID
                                    // courant.
                                    if !key.starts_with("camera:") {
                                        self.video_watchdog
                                            .lock()
                                            .unwrap_or_else(|error| error.into_inner())
                                            .watch(
                                                &key,
                                                &remote.sid().to_string(),
                                                Instant::now(),
                                            );
                                    }
                                }
                            }
                        }
                    }
                    if !found {
                        log::info!(
                            "[Sion][voix] flux {key} admis sans publication courante : la pompe attend TrackSubscribed"
                        );
                    }
                }
            }
        }
        // Le focus peut changer sans changer l'ensemble admis : la pompe lit
        // ce drapeau à chaque trame pour choisir son plafond 1080p/1440p, et
        // la couche demandée au SFU suit le changement de focus sans
        // redémarrer la pompe.
        for key in videos.keys() {
            let now_focus = focused.as_deref() == Some(key.as_str());
            if videos.set_focus(&key, now_focus) {
                self.apply_receive_quality(room, &key, now_focus);
            }
        }
    }

    /// Publication vidéo courante d'une clé surveillée : même clé et même SID
    /// que le catalogue. `None` si la piste a disparu ou été remplacée.
    fn video_publication_for(&self, room: &Room, key: &str) -> Option<RemoteTrackPublication> {
        for participant in room.remote_participants().values() {
            let identity = participant.identity().to_string();
            for publication in participant.track_publications().values() {
                if publication.kind() != TrackKind::Video
                    || video_key(&identity, publication.source()) != key
                {
                    continue;
                }
                if self.video_sid_is_current(key, &publication.sid().to_string()) {
                    return Some(publication.clone());
                }
            }
        }
        None
    }

    /// `InboundRtp` vidéo des statistiques d'une piste, s'il y en a un : celui
    /// dont le `kind` vaut `video`, sinon le premier entrant.
    fn inbound_video_stats(stats: &[RtcStats]) -> Option<&InboundRtpStats> {
        let mut premier = None;
        for stats in stats {
            if let RtcStats::InboundRtp(inbound) = stats {
                if inbound.stream.kind == "video" {
                    return Some(inbound);
                }
                premier.get_or_insert(inbound);
            }
        }
        premier
    }

    /// Texte d'un champ de statistiques ; `?` s'il est absent plutôt qu'une
    /// valeur inventée.
    fn stat_text(
        inbound: Option<&InboundRtpStats>,
        champ: impl FnOnce(&InboundRtpStats) -> String,
    ) -> String {
        inbound.map_or_else(|| "?".to_owned(), champ)
    }

    /// Sondage du chien de garde des partages : met à jour l'éligibilité de
    /// chaque clé surveillée, puis exécute ses décisions. Le verrou du chien
    /// de garde n'est jamais tenu pendant un `.await`.
    async fn check_video_stalls(&self, room: &Room, videos: &mut VideoTasks) {
        let now = Instant::now();
        // Intention « masquée » côté GPUI : `is_enabled()` est faux sans piste
        // après notre désabonnement, tant que la pompe n'est pas revenue.
        let masquees = self.hidden_videos.lock_or_recover().clone();
        let actions = {
            let mut watchdog = self.video_watchdog.lock_or_recover();
            for key in watchdog.keys() {
                let publication = self.video_publication_for(room, &key);
                // Plus de pompe hors reprise, ou plus de publication
                // courante : cette clé n'a plus rien à surveiller.
                if (!videos.contains(&key) && !watchdog.is_recovering(&key))
                    || publication.is_none()
                {
                    watchdog.forget(&key);
                    continue;
                }
                let eligible = publication.as_ref().is_some_and(|publication| {
                    !masquees.contains(&key) && !publication.is_muted()
                });
                watchdog.set_eligible(&key, eligible, now);
            }
            watchdog.poll(now)
        };
        for action in actions {
            match action {
                StallAction::Unsubscribe {
                    key,
                    attempt,
                    silent_for,
                } => {
                    let publication = self.video_publication_for(room, &key);
                    let stats = match publication
                        .as_ref()
                        .and_then(|publication| publication.track())
                    {
                        Some(RemoteTrack::Video(track)) => {
                            match tokio::time::timeout(Duration::from_secs(1), track.get_stats())
                                .await
                            {
                                Ok(Ok(stats)) => Some(stats),
                                _ => None,
                            }
                        }
                        _ => None,
                    };
                    let inbound = stats.as_deref().and_then(Self::inbound_video_stats);
                    let decoded =
                        Self::stat_text(inbound, |s| s.inbound.frames_decoded.to_string());
                    let clefs =
                        Self::stat_text(inbound, |s| s.inbound.key_frames_decoded.to_string());
                    let perdus = Self::stat_text(inbound, |s| s.received.packets_lost.to_string());
                    let nack = Self::stat_text(inbound, |s| s.inbound.nack_count.to_string());
                    let pli = Self::stat_text(inbound, |s| s.inbound.pli_count.to_string());
                    let gels = Self::stat_text(inbound, |s| s.inbound.freeze_count.to_string());
                    let octets = Self::stat_text(inbound, |s| s.inbound.bytes_received.to_string());
                    log::warn!(
                        "[Sion][partage] réception figée de {key} : aucune image depuis {:.0} s (reprise {attempt}) ; décodées={decoded} clés={clefs} perdus={perdus} nack={nack} pli={pli} gels={gels} octets={octets}",
                        silent_for.as_secs_f32()
                    );
                    // La tuile garde sa dernière image : ni `frames.remove`,
                    // ni `video_remove`, ni événement UI.
                    self.mark_suspended_unsubscribe(&key);
                    if let Some(publication) = &publication {
                        publication.set_subscribed(false);
                    }
                    videos.remove(&key);
                }
                StallAction::Resubscribe { key, attempt } => {
                    log::info!("[Sion][partage] réabonnement de {key} (reprise {attempt})");
                    // La boucle autoritaire réabonne la clé toujours admise ;
                    // `TrackSubscribed` recrée la pompe et réarme le chien de
                    // garde via la branche `Subscribe` de `reconcile_videos`.
                    self.reconcile_videos(room, videos).await;
                }
                StallAction::Rate {
                    key,
                    frames,
                    per_second,
                } => {
                    log::info!(
                        "[Sion][partage] réception {key} : {per_second:.1} im/s ({frames} images en 30 s)"
                    );
                    // Détail WebRTC hors de la boucle d'événements : la
                    // collecte ne doit pas retarder les autres évènements.
                    if let Some(RemoteTrack::Video(track)) = self
                        .video_publication_for(room, &key)
                        .and_then(|publication| publication.track())
                    {
                        self.runtime.spawn(async move {
                            if let Ok(Ok(stats)) =
                                tokio::time::timeout(Duration::from_secs(2), track.get_stats()).await
                            {
                                crate::video_stats::journaliser_reception(
                                    &key,
                                    &stats,
                                    Instant::now(),
                                );
                            }
                        });
                    }
                }
            }
        }
    }

    /// Relevé des vidéos que l'on envoie (partage d'écran, caméra), une ligne
    /// par piste toutes les 30 s : `video_stats` dit ce qui limite l'émetteur.
    fn log_video_send_stats(&self, room: &Room) {
        for publication in room.local_participant().track_publications().into_values() {
            let source = match publication.source() {
                TrackSource::Screenshare => "écran",
                TrackSource::Camera => "caméra",
                _ => continue,
            };
            let Some(LocalTrack::Video(track)) = publication.track() else {
                continue;
            };
            let cle = String::from(publication.sid());
            self.runtime.spawn(async move {
                if let Ok(Ok(stats)) =
                    tokio::time::timeout(Duration::from_secs(2), track.get_stats()).await
                {
                    crate::video_stats::journaliser_envoi(&cle, source, &stats, Instant::now());
                }
            });
        }
    }

    /// Réapplique la couche de réception d'une clé déjà admise (changement de
    /// focus, promotion). Aucun effet sur l'audio.
    fn apply_receive_quality(&self, room: &Room, key: &str, focus: bool) {
        for participant in room.remote_participants().values() {
            let identity = participant.identity().to_string();
            for publication in participant.track_publications().values() {
                if publication.kind() != TrackKind::Video
                    || video_key(&identity, publication.source()) != key
                {
                    continue;
                }
                let remote = publication;
                match remote.source() {
                    TrackSource::Camera => Self::apply_camera_receive_quality(remote),
                    TrackSource::Screenshare => {
                        Self::apply_screen_receive_quality(remote, focus)
                    }
                    _ => {}
                }
            }
        }
    }

    fn video_pump(
        &self,
        key: String,
        track: livekit::webrtc::video_track::RtcVideoTrack,
        focus: Arc<AtomicBool>,
    ) -> tokio::task::JoinHandle<()> {
        let mailbox = self.frames.clone();
        let net = self.net.clone();
        let watchdog = self.video_watchdog.clone();
        // Génération de pompe : une image d'un ancien abonnement (même SID,
        // même clé) est rejetée même si elle était déjà en conversion.
        let token = mailbox.begin_stream(&key);
        let camera = key.starts_with("camera:");
        self.runtime.spawn(async move {
            use livekit::webrtc::video_frame::{
                VideoBuffer, VideoFormatType, native::VideoFrameBufferExt,
            };
            let mut stream = livekit::webrtc::video_stream::native::NativeVideoStream::new(track);
            while let Some(frame) = stream.next().await {
                if !mailbox.is_current(&key, token) {
                    break;
                }
                // Partage seulement : chaque image reçue repousse le délai du
                // chien de garde. La première d'après une reprise le signale.
                if !camera {
                    if let Some(reprises) = watchdog
                        .lock_or_recover()
                        .frame(&key, Instant::now())
                    {
                        log::info!(
                            "[Sion][partage] réception de {key} rétablie après {reprises} reprise(s)"
                        );
                    }
                }
                let mut buffer = frame.buffer.to_i420();
                let (mut width, mut height) = (buffer.width(), buffer.height());
                if width == 0 || height == 0 || width > 16384 || height > 16384 {
                    continue;
                }
                // Une tuile de 300 px n'a pas besoin de 4K ; un partage
                // focalisé, si. Le plafond suit le focus (ou le plein écran
                // existant) sans redémarrer la pompe ; il reste borné à la
                // cible Tauri 2560×1440, jamais « natif illimité ».
                let natif = focus.load(Ordering::Acquire)
                    || net
                        .lock_or_recover()
                        .contains(&key);
                let (plafond_l, plafond_h) = if camera {
                    (
                        crate::video_budget::CAMERA_FRAME.0 as f32,
                        crate::video_budget::CAMERA_FRAME.1 as f32,
                    )
                } else if natif {
                    (
                        crate::video_budget::SCREEN_FOCUS.0 as f32,
                        crate::video_budget::SCREEN_FOCUS.1 as f32,
                    )
                } else {
                    (
                        crate::video_budget::SCREEN_VIGNETTE.0 as f32,
                        crate::video_budget::SCREEN_VIGNETTE.1 as f32,
                    )
                };
                let scale = (plafond_l / width as f32)
                    .min(plafond_h / height as f32)
                    .min(1.);
                if scale < 1. {
                    width = ((width as f32 * scale) as u32 / 2 * 2).max(2);
                    height = ((height as f32 * scale) as u32 / 2 * 2).max(2);
                    buffer = buffer.scale(width as i32, height as i32);
                }
                let mut bytes = vec![0; width as usize * height as usize * 4];
                buffer.to_argb(
                    VideoFormatType::ARGB,
                    &mut bytes,
                    width * 4,
                    width as i32,
                    height as i32,
                );
                if let Some(image) = image::RgbaImage::from_raw(width, height, bytes) {
                    // Le budget d'octets peut refuser une trame : on garde la
                    // précédente plutôt que d'évincer un autre flux.
                    let _ = mailbox.push_current(
                        &key,
                        token,
                        Arc::new(RenderImage::new(vec![image::Frame::new(image)])),
                    );
                }
            }
        })
    }

    /// Un clic sur « partager l'écran » : arrêter un partage, annuler un
    /// démarrage en cours, ou lancer la capture. Le sélecteur d'écran Wayland
    /// peut bloquer 60 s : il tourne hors du verrou de session, et le verrou
    /// n'est repris qu'au moment de publier. Mute/Deafen/Leave ne l'attendent
    /// jamais.
    async fn toggle_share(self: &Arc<Self>) -> Result<()> {
        let start = {
            let mut guard = self.session.lock().await;
            let session = guard
                .as_mut()
                .context(t("gpui.ui.join_a_voice_channel_before_sharing_your_screen"))?;
            let starting = self.state.lock_or_recover().share_starting;
            match share_intent(starting, session.capture.is_some()) {
                ShareIntent::Start => true,
                ShareIntent::Cancel => {
                    // Invalide le démarrage en cours : la tâche de capture
                    // verra le jeton changé et jettera son capturer sans
                    // publier.
                    self.share_attempt.fetch_add(1, Ordering::AcqRel);
                    self.change(close_share).await;
                    log::info!("[Sion][partage] démarrage annulé avant publication");
                    self.sync_cursor_overlay();
                    false
                }
                ShareIntent::Stop => {
                    let mut capture = session.capture.take().expect("capture présente");
                    capture.stop.store(true, Ordering::Release);
                    if let Some(sid) = &capture.sid {
                        session
                            .room
                            .local_participant()
                            .unpublish_track(sid)
                            .await?;
                    }
                    if let Some(sid) = capture.audio_sid.take() {
                        let _ = session.room.local_participant().unpublish_track(&sid).await;
                        let _ =
                            tokio::task::spawn_blocking(crate::system_audio::system_audio_stop)
                                .await;
                    }
                    self.change(close_share).await;
                    // Plus de partage : l'overlay des curseurs n'a plus de
                    // raison d'exister (aucune fenêtre permanente).
                    self.sync_cursor_overlay();
                    false
                }
            }
        };
        if start {
            let token = self.share_attempt.fetch_add(1, Ordering::AcqRel) + 1;
            self.change(|state| state.share_starting = true).await;
            self.begin_share_start(token);
        }
        Ok(())
    }

    /// Prépare la capture hors du verrou de session (création du capturer,
    /// énumération des sources, sélecteur Wayland), puis publie la piste.
    fn begin_share_start(self: &Arc<Self>, token: u64) {
        let service = Arc::clone(self);
        self.runtime.spawn(async move {
            if let Err(error) = service.start_share_capture(token).await {
                log::warn!("[Sion][partage] démarrage impossible : {error}");
                service.abandon_share_start(token).await;
                service
                    .emit(VoiceEvent::Error(crate::i18n::args(
                        "gpui.ui.share_failed",
                        &[("error", error)],
                    )))
                    .await;
            }
        });
    }

    /// Tâche de démarrage : aucun verrou de session tenu pendant le portail.
    /// Le jeton `share_attempt` invalide le travail en cours si l'utilisateur
    /// reclique ou quitte l'appel entre-temps.
    async fn start_share_capture(self: &Arc<Self>, token: u64) -> Result<(), String> {
        let capture = {
            let preferences = self.preferences.lock_or_recover();
            partage_capture_prefs(&preferences)
        };
        let PartageCapturePrefs {
            quality_mode,
            resolution,
            framerate,
            codec: codec_pref,
            with_audio,
            include_cursor,
            source_index,
        } = capture.clone();
        let config = screenshare_config_for(&quality_mode, resolution, framerate)?;
        let codec = resolve_share_codec(&codec_pref, false);
        if codec_pref == "av1" {
            log::info!(
                "[Sion][partage] AV1 demandé sans capacités confirmées chez les pairs, repli {codec}"
            );
        }
        log::info!(
            "[Sion][partage] démarrage : mode={quality_mode} plafond={}x{} cadence={} débit={} codec={codec}",
            config.max_width,
            config.max_height,
            config.framerate,
            config.max_bitrate
        );
        // Le chemin VAAPI/H264 peut faire tomber le pilote Mesa (voir
        // docs/incident-vaapi-partage-2026-11-14.md). La sonde tourne dans un
        // processus enfant : un plantage du pilote n'emporte pas l'appel.
        let (hardware, notice_software) = if codec == "h264" {
            let decision = tokio::task::spawn_blocking(move || {
                crate::vaapi_probe::decide_hardware_share(config.max_width, config.max_height)
            })
            .await
            .map_err(|error| format!("tâche de sonde VAAPI: {error}"))?;
            (decision.hardware, decision.notify)
        } else {
            (true, false)
        };
        if notice_software {
            self.emit(VoiceEvent::Error(
                t("gpui.ui.share_hardware_encoder_refused").to_string(),
            ))
            .await;
        }
        // Le portail ScreenCast pose la seconde moitié de ses abonnements
        // D-Bus sur le contexte GLib global : sans boucle, GPUI n'obtient
        // jamais la réponse du sélecteur. La boucle doit tourner avant
        // `DesktopCapturer::new` (création éventuelle du bus de session).
        #[cfg(target_os = "linux")]
        crate::portal_glib::ensure();
        let setup = tokio::task::spawn_blocking(move || {
            prepare_share_capture(config, include_cursor, source_index)
        })
                .await
                .map_err(|error| format!("tâche de capture: {error}"))??;
        if self.share_attempt.load(Ordering::Acquire) != token {
            log::info!("[Sion][partage] démarrage annulé pendant la sélection d'écran");
            return Ok(());
        }
        let mut guard = self.session.lock().await;
        if self.share_attempt.load(Ordering::Acquire) != token {
            log::info!("[Sion][partage] démarrage annulé avant publication");
            return Ok(());
        }
        let session = guard.as_mut().ok_or_else(|| {
            t("gpui.ui.join_a_voice_channel_before_sharing_your_screen").to_string()
        })?;
        // Le sélecteur Wayland ne s'ouvre qu'à la première image : rien n'est
        // publié, ni en vidéo ni en audio, tant que l'utilisateur n'a pas
        // choisi son écran. La publication est différée jusqu'à
        // `ShareFirstFrame`, donc aucun pair ne voit de partage fantôme.
        let stop = Arc::new(AtomicBool::new(false));
        let id = uuid::Uuid::new_v4();
        let limits = ShareLimits::new(config);
        let video_handle = setup.video.clone();
        session.capture = Some(Capture {
            stop: Arc::clone(&stop),
            sid: None,
            audio_sid: None,
            pending: Some(PendingPublish {
                config,
                codec,
                hardware,
                with_audio,
            }),
            id,
            video: video_handle,
            limits: Arc::clone(&limits),
            applied: capture,
        });
        let service = Arc::downgrade(self);
        let capture_spawn = std::thread::Builder::new()
            .name("sion-gpui-capture".into())
            .spawn(move || {
                run_local_share_capture(
                    setup.capturer,
                    setup.egl,
                    setup.source,
                    setup.video,
                    stop,
                    limits,
                    service,
                    id,
                );
            });
        if let Err(error) = capture_spawn {
            // Ne jamais laisser une capture en attente sans fil de capture.
            if let Some(mut capture) = session.capture.take() {
                capture.stop.store(true, Ordering::Release);
                if let Some(sid) = capture.sid.as_ref() {
                    let _ = session.room.local_participant().unpublish_track(sid).await;
                }
                if capture.audio_sid.take().is_some() {
                    let _ =
                        tokio::task::spawn_blocking(crate::system_audio::system_audio_stop).await;
                }
            }
            self.change(close_share).await;
            self.sync_cursor_overlay();
            return Err(format!("fil de capture: {error}"));
        }
        // Aucune piste publiée : l'état reste « démarrage » (sharing = false)
        // pour qu'un second clic arrête la capture en attente. La bascule sous
        // verrou interdit à un « sharing = true » tardif d'écraser cet arrêt.
        self.change(|state| {
            state.share_starting = true;
            state.sharing = false;
        })
        .await;
        log::info!(
            "[Sion][partage] capture lancée, en attente du choix de l'écran (première image)"
        );
        Ok(())
    }

    /// Première image reçue : le sélecteur d'écran a répondu (le portail
    /// Wayland ne le montre qu'à ce moment-là). Publie la piste vidéo avec les
    /// réglages retenus, puis le son du partage, et bascule l'état sur
    /// « partage en cours ». Une commande périmée (capture arrêtée, remplacée
    /// ou déjà publiée) est ignorée.
    async fn publish_share_after_first_frame(self: &Arc<Self>, id: uuid::Uuid) -> Result<()> {
        let mut guard = self.session.lock().await;
        let Some(session) = guard.as_mut() else {
            return Ok(());
        };
        // La capture sort du champ le temps de publier : `&session.room` et
        // `&mut capture` sont alors empruntables ensemble (comme
        // `apply_share`).
        let Some(mut capture) = session.capture.take() else {
            return Ok(());
        };
        if capture.id != id {
            session.capture = Some(capture);
            return Ok(());
        }
        let Some(pending) = capture.pending.take() else {
            session.capture = Some(capture);
            return Ok(());
        };
        use livekit::webrtc::video_source::RtcVideoSource;
        let track = LocalVideoTrack::create_video_track(
            "screen-share",
            RtcVideoSource::Native(capture.video.clone()),
        );
        let publication = session
            .room
            .local_participant()
            .publish_track(
                LocalTrack::Video(track),
                screenshare_publish_options_for(
                    pending.config.max_bitrate,
                    pending.config.framerate,
                    pending.codec,
                    pending.hardware,
                ),
            )
            .await;
        let publication = match publication {
            Ok(publication) => publication,
            Err(error) => {
                capture.stop.store(true, Ordering::Release);
                drop(guard);
                self.change(close_share).await;
                self.sync_cursor_overlay();
                anyhow::bail!(crate::i18n::args(
                    "gpui.ui.share_failed",
                    &[("error", format!("publication de la piste : {error}"))],
                ));
            }
        };
        capture.sid = Some(publication.sid());
        let mut audio_missing = false;
        if pending.with_audio {
            match self
                .start_share_audio(&session.room, Arc::clone(&capture.stop))
                .await
            {
                Ok(sid) => capture.audio_sid = Some(sid),
                Err(error) => {
                    audio_missing = true;
                    self.emit(VoiceEvent::Error(crate::i18n::args(
                        "gpui.shareAudioUnavailable",
                        &[("error", error.to_string())],
                    )))
                    .await;
                }
            }
        }
        session.capture = Some(capture);
        self.change(|state| {
            state.share_starting = false;
            state.sharing = true;
            state.share_audio_missing = audio_missing;
        })
        .await;
        // Overlay des curseurs des spectateurs : créé avec le partage, comme
        // `openCursorOverlay()` dans `toggleScreenShare`.
        self.sync_cursor_overlay();
        log::info!("[Sion][partage] écran choisi : première image reçue, piste publiée");
        Ok(())
    }

    /// « Appliquer » de la fenêtre d'options, pendant un partage. Le son et
    /// l'overlay des curseurs n'exigent aucune nouvelle capture ; une qualité,
    /// un codec, une résolution ou une cadence différente republie la piste
    /// vidéo sur la MÊME source (`NativeVideoSource` clonée), donc sans
    /// rouvrir le sélecteur d'écran. Tauri, lui, arrête et relance le partage.
    async fn apply_share(self: &Arc<Self>) -> Result<()> {
        let next = {
            let preferences = self.preferences.lock_or_recover();
            partage_capture_prefs(&preferences)
        };
        let mut guard = self.session.lock().await;
        let Some(session) = guard.as_mut() else {
            return Ok(());
        };
        let Some(mut capture) = session.capture.take() else {
            return Ok(());
        };
        let decision = share_apply_decision(&capture.applied, &next);
        log::info!(
            "[Sion][partage] application en cours de partage : {decision:?} (mode={} résolution={} cadence={} codec={} son={})",
            next.quality_mode,
            next.resolution,
            next.framerate,
            next.codec,
            next.with_audio
        );
        if capture.pending.is_some() && decision != ShareApply::Restart {
            // Rien n'est encore publié : les réglages choisis avant la
            // première image s'appliquent à la publication, sans rouvrir de
            // sélecteur ni republier de piste.
            if let Ok(config) =
                screenshare_config_for(&next.quality_mode, next.resolution, next.framerate)
            {
                capture.limits.update(config);
                if let Some(pending) = capture.pending.as_mut() {
                    pending.config = config;
                    pending.codec = resolve_share_codec(&next.codec, false);
                    pending.with_audio = next.with_audio;
                }
            }
            capture.applied = next;
            log::info!(
                "[Sion][partage] options appliquées avant le choix de l'écran : prises en compte à la publication"
            );
            session.capture = Some(capture);
            return Ok(());
        }
        let mut audio_missing = next.with_audio && capture.audio_sid.is_none();
        let mut failure: Option<String> = None;
        let mut restart = false;
        match decision {
            ShareApply::Nothing => {}
            ShareApply::Live => {
                audio_missing = self
                    .set_share_audio_live(&session.room, &mut capture, next.with_audio)
                    .await;
                capture.applied = next.clone();
            }
            ShareApply::Restart => {
                // L'écran a changé : la source ne se remplace pas sur la même
                // capture, on arrête proprement et on rouvre une capture.
                capture.stop.store(true, Ordering::Release);
                if let Some(sid) = capture.sid.take() {
                    let _ = session.room.local_participant().unpublish_track(&sid).await;
                }
                if capture.audio_sid.take().is_some() {
                    let _ =
                        tokio::task::spawn_blocking(crate::system_audio::system_audio_stop).await;
                }
                audio_missing = false;
                restart = true;
            }
            ShareApply::Republish => {
                match self
                    .republish_share_video(&session.room, &capture, &next)
                    .await
                {
                    Ok(sid) => {
                        if let Ok(config) = screenshare_config_for(
                            &next.quality_mode,
                            next.resolution,
                            next.framerate,
                        ) {
                            capture.limits.update(config);
                        }
                        let previous = capture.sid.replace(sid);
                        if let Some(previous) = previous {
                            if let Err(error) = session
                                .room
                                .local_participant()
                                .unpublish_track(&previous)
                                .await
                            {
                                log::warn!(
                                    "[Sion][partage] ancienne piste non dépubliée : {error}"
                                );
                            }
                        }
                        if capture.applied.with_audio != next.with_audio {
                            audio_missing = self
                                .set_share_audio_live(
                                    &session.room,
                                    &mut capture,
                                    next.with_audio,
                                )
                                .await;
                        }
                        capture.applied = next.clone();
                    }
                    Err(error) => {
                        // La piste en cours reste publiée : un codec refusé ne
                        // doit pas couper le partage de l'utilisateur.
                        log::warn!("[Sion][partage] republication impossible : {error}");
                        failure = Some(error);
                    }
                }
            }
        }
        if restart {
            // Capture déjà arrêtée et dépubliée : le redémarrage en ouvre une
            // neuve sur l'écran choisi.
            session.capture = None;
        } else {
            session.capture = Some(capture);
        }
        drop(guard);
        self.change(|state| state.share_audio_missing = audio_missing)
            .await;
        self.sync_cursor_overlay();
        if restart {
            let token = self.share_attempt.fetch_add(1, Ordering::AcqRel) + 1;
            self.change(|state| {
                state.share_starting = true;
                state.sharing = false;
            })
            .await;
            self.begin_share_start(token);
            return Ok(());
        }
        if let Some(error) = failure {
            anyhow::bail!(error);
        }
        Ok(())
    }

    /// Republication de la piste vidéo sur la capture existante. Publie la
    /// nouvelle piste avant de dépublicer l'ancienne : un échec laisse le
    /// partage en place.
    async fn republish_share_video(
        &self,
        room: &Room,
        capture: &Capture,
        next: &PartageCapturePrefs,
    ) -> std::result::Result<TrackSid, String> {
        use livekit::webrtc::video_source::RtcVideoSource;
        let config = screenshare_config_for(&next.quality_mode, next.resolution, next.framerate)?;
        let codec = resolve_share_codec(&next.codec, false);
        let (hardware, notice_software) = if codec == "h264" {
            let decision = tokio::task::spawn_blocking(move || {
                crate::vaapi_probe::decide_hardware_share(config.max_width, config.max_height)
            })
            .await
            .map_err(|error| format!("tâche de sonde VAAPI: {error}"))?;
            (decision.hardware, decision.notify)
        } else {
            (true, false)
        };
        if notice_software {
            self.emit(VoiceEvent::Error(
                t("gpui.ui.share_hardware_encoder_refused").to_string(),
            ))
            .await;
        }
        let track = LocalVideoTrack::create_video_track(
            "screen-share",
            RtcVideoSource::Native(capture.video.clone()),
        );
        let publication = room
            .local_participant()
            .publish_track(
                LocalTrack::Video(track),
                screenshare_publish_options_for(
                    config.max_bitrate,
                    config.framerate,
                    codec,
                    hardware,
                ),
            )
            .await
            .map_err(|error| format!("publication de la piste : {error}"))?;
        log::info!(
            "[Sion][partage] piste republiée sans nouveau sélecteur : {}x{} cadence={} débit={} codec={codec} matériel={hardware}",
            config.max_width,
            config.max_height,
            config.framerate,
            config.max_bitrate
        );
        Ok(publication.sid())
    }

    /// Son du partage basculé à chaud : démarre ou arrête la piste audio sans
    /// toucher à la capture vidéo. Retourne vrai si le son était demandé mais
    /// n'a pas pu être publié (badge « Sans son »).
    async fn set_share_audio_live(
        &self,
        room: &Room,
        capture: &mut Capture,
        enabled: bool,
    ) -> bool {
        let missing = match (enabled, capture.audio_sid.is_some()) {
            (true, false) => {
                match self
                    .start_share_audio(room, Arc::clone(&capture.stop))
                    .await
                {
                    Ok(sid) => {
                        capture.audio_sid = Some(sid);
                        false
                    }
                    Err(error) => {
                        self.emit(VoiceEvent::Error(crate::i18n::args(
                            "gpui.shareAudioUnavailable",
                            &[("error", error.to_string())],
                        )))
                        .await;
                        true
                    }
                }
            }
            (false, true) => {
                if let Some(sid) = capture.audio_sid.take() {
                    let _ = room.local_participant().unpublish_track(&sid).await;
                    let _ =
                        tokio::task::spawn_blocking(crate::system_audio::system_audio_stop).await;
                }
                false
            }
            _ => false,
        };
        if !missing {
            // Le son du partage est publié (ou plus demandé) : le badge
            // « Sans son » tombe tout de suite, sans attendre la fin
            // d'`apply_share`.
            self.change(|state| state.share_audio_missing = false)
                .await;
        }
        missing
    }

    async fn abandon_share_start(&self, token: u64) {
        if self.share_attempt.load(Ordering::Acquire) != token {
            return;
        }
        self.change(close_share).await;
    }

    async fn start_share_audio(&self, room: &Room, stop: Arc<AtomicBool>) -> Result<TrackSid> {
        use livekit::webrtc::audio_source::{
            AudioSourceOptions, RtcAudioSource, native::NativeAudioSource,
        };
        tokio::task::spawn_blocking(|| crate::system_audio::system_audio_start(None))
            .await?
            .map_err(anyhow::Error::msg)?;
        let result = async {
            let receiver = crate::system_audio::system_audio_subscribe()
                .context(t("gpui.ui.system_audio_capture_is_not_supported"))?;
            let source = NativeAudioSource::new(
                AudioSourceOptions {
                    echo_cancellation: false,
                    noise_suppression: false,
                    auto_gain_control: false,
                },
                48000,
                1,
                100,
            );
            let track = LocalAudioTrack::create_audio_track(
                "screen-share-audio",
                RtcAudioSource::Native(source.clone()),
            );
            let publication = room
                .local_participant()
                .publish_track(
                    LocalTrack::Audio(track),
                    TrackPublishOptions {
                        source: TrackSource::ScreenshareAudio,
                        dtx: false,
                        red: false,
                        ..Default::default()
                    },
                )
                .await?;
            let runtime = self.runtime.handle().clone();
            std::thread::Builder::new()
                .name("sion-gpui-share-audio".into())
                .spawn(move || {
                    while !stop.load(Ordering::Acquire) {
                        let bytes = match receiver.recv_timeout(Duration::from_millis(50)) {
                            Ok(bytes) => bytes,
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                            Err(_) => break,
                        };
                        if bytes.len() < 3840 {
                            continue;
                        }
                        let data = bytes[..3840]
                            .chunks_exact(4)
                            .map(|chunk| {
                                (f32::from_le_bytes(chunk.try_into().unwrap()).clamp(-1., 1.)
                                    * 32767.) as i16
                            })
                            .collect::<Vec<_>>();
                        let frame = livekit::webrtc::audio_frame::AudioFrame {
                            data: std::borrow::Cow::Owned(data),
                            sample_rate: 48000,
                            num_channels: 1,
                            samples_per_channel: 960,
                        };
                        if runtime.block_on(source.capture_frame(&frame)).is_err() {
                            break;
                        }
                    }
                })?;
            Ok::<_, anyhow::Error>(publication.sid())
        }
        .await;
        if result.is_err() {
            let _ = tokio::task::spawn_blocking(crate::system_audio::system_audio_stop).await;
        }
        result
    }

    fn camera_status(&self) -> crate::camera_state::CameraStatus {
        self.camera.lock_or_recover().status().clone()
    }

    /// Une frame de caméra ne peut être peinte que si sa piste est la piste
    /// courante et non coupée. Les partages d'écran ne passent pas par cette
    /// garde : leur cycle de vie est inchangé.
    pub fn camera_frame_allowed(&self, key: &str) -> bool {
        self.camera_tracks.lock_or_recover().is_active(key)
    }

    /// Fixture graphique : installe l'état d'une caméra distante sans appel
    /// LiveKit. N'existe que dans le binaire de développement.
    #[cfg(debug_assertions)]
    pub fn preview_camera_track(&self, key: &str, sid: &str, active: bool) {
        self.camera_tracks
            .lock_or_recover()
            .preview_set(key, sid, active);
    }

    /// Harnais L7b : remplace l'admission par un budget contrôlé et un
    /// catalogue donné, puis repart d'un transport vide. Le salon est posé
    /// pour que `set_video_view` (chemin de production de l'UI) soit accepté.
    #[cfg(debug_assertions)]
    pub fn preview_video_reset(&self, room: &str, budget: u64, streams: Vec<(String, bool)>) {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .room = Some(room.to_owned());
        let mut video = self
            .video
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        *video = VideoAdmission::with_budget(budget);
        video.replace_catalog(streams);
        *self.preview_transport.lock_or_recover() = Vec::new();
        *self.preview_last_plan.lock_or_recover() = Vec::new();
    }

    /// Harnais L7b : calcule le plan réel depuis le transport factice et
    /// l'applique à ce transport. Aucun appel SFU : seule la séquence de
    /// commandes et le snapshot d'admission sont exercés.
    #[cfg(debug_assertions)]
    pub fn preview_video_step(&self) -> (Vec<StreamInfo>, Vec<SubscriptionCommand>) {
        let video = self
            .video
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut transport = self
            .preview_transport
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let plan = video.plan(&transport);
        for command in &plan {
            match command {
                SubscriptionCommand::Unsubscribe { key } => {
                    transport.retain(|active| active != key);
                }
                SubscriptionCommand::Subscribe { key, .. } => {
                    if !transport.iter().any(|active| active == key) {
                        transport.push(key.clone());
                    }
                }
            }
        }
        if !plan.is_empty() {
            *self.preview_last_plan.lock_or_recover() = plan.clone();
        }
        (video.snapshot(), plan)
    }

    /// Harnais L7b : budget effectif de l'admission.
    #[cfg(debug_assertions)]
    pub fn preview_video_budget(&self) -> u64 {
        self.video.lock_or_recover().budget()
    }

    /// Harnais L7b : transport et dernier plan, pour le rapport JSON.
    #[cfg(debug_assertions)]
    pub fn preview_video_state(&self) -> (Vec<String>, Vec<SubscriptionCommand>) {
        (
            self.preview_transport.lock_or_recover().clone(),
            self.preview_last_plan.lock_or_recover().clone(),
        )
    }

    fn camera_track(&self, key: &str, sid: &str, active: bool) -> crate::camera_reception::CameraUpdate {
        self.camera_tracks
            .lock_or_recover()
            .subscribed(key, sid, active)
    }

    fn camera_muted(&self, key: &str, sid: &str) -> crate::camera_reception::CameraUpdate {
        self.camera_tracks.lock_or_recover().muted(key, sid)
    }

    fn camera_unmuted(&self, key: &str, sid: &str) -> crate::camera_reception::CameraUpdate {
        self.camera_tracks.lock_or_recover().unmuted(key, sid)
    }

    fn camera_unsubscribed(&self, key: &str, sid: &str) -> crate::camera_reception::CameraUpdate {
        self.camera_tracks.lock_or_recover().unsubscribed(key, sid)
    }

    fn forget_camera_track(&self, key: &str) {
        self.camera_tracks.lock_or_recover().forget(key);
    }

    /// Qualité de réception Tauri : une caméra distante simulcast reste en
    /// couche moyenne 640×360, même dans un grand mode. Aucun appel de qualité
    /// sur une piste non simulcast (le SDK sélectionnerait une couche absente).
    fn apply_camera_receive_quality(publication: &RemoteTrackPublication) {
        if publication.simulcasted() {
            publication.set_video_quality(VideoQuality::Medium);
            publication.update_video_dimensions(TrackDimension(640, 360));
        }
    }

    /// Tauri demande la couche haute pour un partage. Le budget borne la
    /// définition demandée : 1920×1080 pour une vignette, 2560×1440 pour le
    /// flux focalisé (plein écran/PiP), sans admission illimitée.
    fn apply_screen_receive_quality(publication: &RemoteTrackPublication, focus: bool) {
        if publication.simulcasted() {
            publication.set_video_quality(VideoQuality::High);
            let (width, height) = if focus {
                crate::video_budget::SCREEN_FOCUS
            } else {
                crate::video_budget::SCREEN_VIGNETTE
            };
            publication.update_video_dimensions(TrackDimension(width, height));
        }
    }

    /// Ouvre la voie publique locale **seulement** quand la piste est publiée :
    /// les images post-effets de l'aperçu privé sont converties et poussées
    /// dans `FrameMailbox` sous `PREVIEW_KEY`. Le consommateur s'abonne au
    /// réveil coalescé, lit une première fois, puis attend chaque nouvelle
    /// copie ; il revalide après la conversion (tentative, session, effets,
    /// slot) pour qu'une frame tardive ne rouvre jamais la voie publique.
    fn spawn_camera_loopback(self: &Arc<Self>, attempt: u64, session: u64) {
        let service = self.clone();
        self.runtime.spawn(async move {
            let mut updates = service.camera_preview_updates();
            let mut last_read = 0u64;
            let mut last_pushed = 0u64;
            loop {
                if !service.camera_attempt_is(attempt, session)
                    || !service.camera_status().published()
                {
                    break;
                }
                let Some((frame_attempt, frame)) = service.camera_preview_frame() else {
                    if updates.changed().await.is_err() {
                        break;
                    }
                    continue;
                };
                if frame_attempt != attempt {
                    break;
                }
                if frame.seq <= last_read {
                    if updates.changed().await.is_err() {
                        break;
                    }
                    continue;
                }
                last_read = frame.seq;
                let seq = frame.seq;
                let revision = frame.revision;
                let image =
                    tokio::task::spawn_blocking(move || crate::camera::preview_render_image(frame))
                        .await
                        .ok()
                        .flatten();
                if let Some(image) = image {
                    if !service.camera_attempt_is(attempt, session)
                        || !service.camera_status().published()
                    {
                        break;
                    }
                    // Une reconfiguration d'effets ou une copie plus récente
                    // pendant la conversion ne rend pas cette image obsolète :
                    // seule une autre tentative/révision ou un slot vidé la
                    // disqualifie. Le slot peut avoir avancé (source plus
                    // rapide que la conversion) sans affamer la tuile locale.
                    if service.camera_preview_is(attempt, seq, revision, last_pushed) {
                        service.frames.push(crate::camera::PREVIEW_KEY.into(), image);
                        last_pushed = seq;
                    }
                }
                if updates.changed().await.is_err() {
                    break;
                }
            }
            log::info!(
                "[Sion][caméra] voie publique locale fermée (tentative {attempt})"
            );
        });
    }

    /// Nouveau jeton de tentative ; invalide tous les retours en vol.
    fn next_camera_attempt(&self) -> u64 {
        self.camera_attempt.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// La tentative est-elle encore celle qui peut agir ? Vérifie le jeton, la
    /// génération de session et la machine : un résultat tardif ne publie ni
    /// ne rouvre jamais un état.
    fn camera_attempt_is(&self, attempt: u64, session: u64) -> bool {
        self.camera_attempt.load(Ordering::Acquire) == attempt
            && self.generation.load(Ordering::Acquire) == session
            && self.camera.lock_or_recover().is_current(attempt, session)
    }

    async fn emit_camera(&self, status: crate::camera_state::CameraStatus) {
        let published = status.published();
        self.change(|state| {
            state.camera = published;
            state.camera_state = status;
        })
        .await;
    }

    /// Retire la capture et la piste, sans toucher à la machine : l'appelant
    /// décide s'il s'agit d'un arrêt (Idle) ou d'un échec (Error conservé).
    /// `expected` est le jeton de la tentative à libérer : un teardown tardif
    /// ne retire jamais une capture plus récente. Caméra et Room sont lus sous
    /// le **même** verrou de session, puis la caméra est libérée hors verrou
    /// (les fils de capture sont joints) et la piste retirée au mieux.
    async fn teardown_camera(&self, expected: Option<u64>) {
        let (camera, room) = {
            let mut guard = self.session.lock().await;
            match guard.as_mut() {
                Some(session) => {
                    let matches = session.camera.as_ref().is_some_and(|camera| {
                        expected.is_none_or(|attempt| camera.attempt == attempt)
                    });
                    let camera = if matches { session.camera.take() } else { None };
                    (camera, Some(session.room.clone()))
                }
                None => (None, None),
            }
        };
        if let Some(attempt) = expected {
            self.forget_camera_preview(attempt);
            self.signal_camera_stop(attempt);
        }
        let Some(camera) = camera else {
            self.emit(VoiceEvent::RemoveVideo(
                crate::camera::PREVIEW_KEY.into(),
            ))
            .await;
            return;
        };
        let sid = camera.sid.clone();
        let _ = tokio::task::spawn_blocking(move || drop(camera)).await;
        if let (Some(room), Some(sid)) = (room, sid) {
            let _ = tokio::time::timeout(
                Duration::from_secs(3),
                room.local_participant().unpublish_track(&sid),
            )
            .await;
        }
        // Aucune image d'aperçu ne doit rester derrière la fermeture, même si
        // le retrait réseau a échoué.
        self.emit(VoiceEvent::RemoveVideo(
            crate::camera::PREVIEW_KEY.into(),
        ))
        .await;
    }

    /// Démarre la tentative réservée par `camera_preview_intent`. Toute
    /// vérification est refaite après chaque attente : un arrêt ou un
    /// remplacement survenu pendant l'ouverture du périphérique libère la
    /// capture au lieu de l'installer.
    async fn camera_preview_start(
        self: &Arc<Self>,
        device: Option<String>,
        attempt: u64,
        session_generation: u64,
    ) -> Result<()> {
        if !self.camera_attempt_is(attempt, session_generation) {
            return Ok(());
        }
        {
            let guard = self.session.lock().await;
            guard.as_ref().context(t(
                "gpui.ui.join_a_voice_channel_before_enabling_the_camera",
            ))?;
        }
        // La tentative a déjà été réservée et l'ancienne capture invalidée par
        // `camera_preview_intent` (arrêt immédiat + teardown jetonné).
        let preferences = self.preferences.lock_or_recover().clone();
        let requested = device.or_else(|| {
            (!preferences.camera_device.is_empty()).then(|| preferences.camera_device.clone())
        });
        // Les effets viennent de l'autorité mémoire, jamais d'une relecture
        // des préférences caméra : un ancien choix persisté (fond Aurore)
        // ne peut plus écraser un réglage accepté après le démarrage. Le
        // premier besoin amorce depuis les préférences, les applications
        // versionnées et cet amorçage partagent le même verrou.
        let authority = self.camera_effects.clone();
        let control = crate::camera_effects::control();
        let prepared_effects = tokio::task::spawn_blocking(move || {
            authority
                .ensure(control.as_ref())
                .map(|effective| effective.settings)
        })
        .await;
        match prepared_effects {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => {
                // Fond local absent, etc. : l'erreur est conservée, aucune
                // capture brute n'est démarrée en secours.
                if self.camera_attempt_is(attempt, session_generation) {
                    self.camera_fail(attempt, session_generation, error).await;
                }
                return Ok(());
            }
            Err(error) => {
                if self.camera_attempt_is(attempt, session_generation) {
                    self.camera_fail(attempt, session_generation, format!("Effets webcam : {error}"))
                        .await;
                }
                return Ok(());
            }
        }
        let source = NativeVideoSource::new(
            livekit::webrtc::video_source::VideoResolution {
                width: 1280,
                height: 720,
            },
            false,
        );
        let track =
            LocalVideoTrack::create_video_track("camera", livekit::webrtc::video_source::RtcVideoSource::Native(source.clone()));
        // Le fil de traitement signale chaque copie conforme sans verrou
        // asynchrone : l'UI est réveillée au rythme réel de la source.
        let preview_wake = self.camera_preview_wake.clone();
        let notify: crate::camera::PreviewNotify = Arc::new(move || {
            preview_wake.send_modify(|version| *version = version.wrapping_add(1));
        });
        let prepared = tokio::task::spawn_blocking(move || -> Result<_> {
            let devices = crate::camera::devices().map_err(anyhow::Error::msg)?;
            let device = requested
                .and_then(|id| {
                    devices
                        .iter()
                        .find(|device| device.id == id)
                        .cloned()
                })
                .or_else(|| devices.into_iter().next())
                .context(t("camera.noDevice"))?;
            let capture = crate::camera::CameraCapture::start(device, source, notify)
                .map_err(anyhow::Error::msg)?;
            Ok((capture, track))
        })
        .await;
        let (capture, track) = match prepared {
            Ok(Ok(prepared)) => prepared,
            Ok(Err(error)) => {
                if self.camera_attempt_is(attempt, session_generation) {
                    let message = format!("{error:#}");
                    self.camera_fail(attempt, session_generation, message).await;
                }
                return Ok(());
            }
            Err(error) => {
                if self.camera_attempt_is(attempt, session_generation) {
                    self.camera_fail(attempt, session_generation, format!("{error:#}"))
                        .await;
                }
                return Ok(());
            }
        };
        if !self.camera_attempt_is(attempt, session_generation) {
            // Annulée ou remplacée pendant le démarrage : libérer la capture.
            let _ = tokio::task::spawn_blocking(move || drop(capture)).await;
            return Ok(());
        }
        let preview = capture.preview.clone();
        let stopping = capture.stopping_handle();
        let camera = Camera {
            attempt,
            session: session_generation,
            capture,
            sid: None,
            track,
        };
        let mut rejected = None;
        {
            let mut guard = self.session.lock().await;
            match guard.as_mut() {
                Some(session)
                    if self.generation.load(Ordering::Acquire) == session_generation =>
                {
                    if let Some(previous) = session.camera.replace(camera) {
                        rejected = Some(previous);
                    }
                }
                _ => rejected = Some(camera),
            }
        }
        if let Some(previous) = rejected {
            // Une capture remplacée peut avoir été publiée entre-temps : sa
            // piste est retirée au mieux, puis la capture est libérée.
            let sid = previous.sid.clone();
            previous.capture.request_stop();
            let _ = tokio::task::spawn_blocking(move || drop(previous)).await;
            if let Some(sid) = sid {
                let room = {
                    let guard = self.session.lock().await;
                    guard.as_ref().map(|session| session.room.clone())
                };
                if let Some(room) = room {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(3),
                        room.local_participant().unpublish_track(&sid),
                    )
                    .await;
                }
            }
            return Ok(());
        }
        // Les deux entrées ne sont posées qu'après l'installation réussie.
        *self.camera_preview.lock_or_recover() = Some((attempt, preview));
        *self.camera_stop.lock_or_recover() = Some((attempt, stopping));
        // La première copie a pu être produite avant l'installation du slot :
        // une annonce rend la disponibilité visible sans attendre la suivante.
        self.notify_camera_preview();
        self.spawn_camera_monitor(attempt, session_generation);
        log::info!(
            "[Sion][caméra] aperçu privé ouvert (tentative {attempt}), rien de publié"
        );
        Ok(())
    }

    /// Sonde de la capture courante : publie l'état « prête » dès la première
    /// image utilisable, échoue explicitement après 12 s sans image ou dès
    /// qu'une erreur de capture/effets apparaît (comme `CameraLifecycle`).
    fn spawn_camera_monitor(self: &Arc<Self>, attempt: u64, session: u64) {
        let service = self.clone();
        self.runtime.spawn(async move {
            let mut not_ready_since = std::time::Instant::now();
            let mut was_ready = false;
            loop {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if !service.camera_attempt_is(attempt, session) {
                    return;
                }
                let probe = {
                    let guard = service.session.lock().await;
                    guard
                        .as_ref()
                        .and_then(|session| session.camera.as_ref())
                        .filter(|camera| camera.attempt == attempt)
                        .map(|camera| {
                            (
                                camera.capture.ready.load(Ordering::Acquire),
                                camera.capture.frames.load(Ordering::Relaxed),
                                camera
                                    .capture
                                    .error
                                    .lock_or_recover()
                                    .clone(),
                            )
                        })
                };
                let Some((ready, frames, error)) = probe else {
                    return;
                };
                if let Some(error) = error {
                    service.camera_fail(attempt, session, error).await;
                    return;
                }
                if ready {
                    was_ready = true;
                    not_ready_since = std::time::Instant::now();
                    let changed = {
                        let mut machine = service
                            .camera
                            .lock_or_recover();
                        machine.frame_ready(attempt, session)
                    };
                    if changed {
                        let status = service.camera_status();
                        service.emit_camera(status).await;
                        log::info!("[Sion][caméra] première image utilisable (tentative {attempt})");
                    }
                } else {
                    if was_ready {
                        // Les effets repartent en préparation (reconfiguration
                        // en cours d'appel) : nouveau délai borné.
                        was_ready = false;
                        not_ready_since = std::time::Instant::now();
                    }
                    if not_ready_since.elapsed() >= crate::camera_state::FIRST_FRAME_TIMEOUT {
                        let message = match crate::camera_state::first_frame_wait(frames) {
                            crate::camera_state::FrameWait::NoFrame => t(
                                "gpui.ui.the_camera_did_not_provide_an_image_check_that_it_is_not_used_by_another_application",
                            ),
                            crate::camera_state::FrameWait::EffectsPending => {
                                t("camera.effects.preparing")
                            }
                        };
                        service
                            .camera_fail(attempt, session, message.to_owned())
                            .await;
                        return;
                    }
                }
            }
        });
    }

    /// Publie explicitement la tentative que l'UI a vue. Le couple
    /// `(attempt, session)` est vérifié à l'entrée puis **relu après le vol
    /// réseau** : un arrêt, un remplacement ou un départ survenu pendant
    /// l'attente fait retirer la piste qui vient d'aboutir. Le verrou de
    /// session ne couvre jamais `publish_track`, et son attente est bornée.
    async fn camera_publish(self: &Arc<Self>, attempt: u64, session: u64) -> Result<()> {
        if self.camera_attempt.load(Ordering::Acquire) != attempt
            || self.generation.load(Ordering::Acquire) != session
        {
            // Intention périmée : aucune capture de cette génération.
            return Ok(());
        }
        let prepared = {
            let guard = self.session.lock().await;
            let Some(session_state) = guard.as_ref() else {
                return Ok(());
            };
            let Some(camera) = session_state
                .camera
                .as_ref()
                .filter(|camera| camera.attempt == attempt && camera.session == session)
            else {
                return Ok(());
            };
            if let Some(error) = camera.capture.error.lock_or_recover().clone() {
                Some(Err(error))
            } else if !camera.capture.ready.load(Ordering::Acquire) {
                Some(Err(t("camera.waiting").to_owned()))
            } else {
                // Le statut d'effets est relu au moment de publier : une
                // reconfiguration concurrente qui repasse en préparation refuse.
                let (ready, error) = {
                    let control = crate::camera_effects::control();
                    let status = control.status.lock_or_recover();
                    (status.ready, status.error.clone())
                };
                match crate::camera_state::frame_decision(
                    crate::camera_effects::control().settings().enabled(),
                    ready,
                    error.as_deref(),
                ) {
                    crate::camera_state::FrameDecision::Send => {
                        Some(Ok((session_state.room.clone(), camera.track.clone())))
                    }
                    crate::camera_state::FrameDecision::EffectsFailed(error) => Some(Err(error)),
                    crate::camera_state::FrameDecision::EffectsPending => {
                        Some(Err(t("camera.effects.preparing").to_owned()))
                    }
                }
            }
        };
        let (room, track) = match prepared {
            Some(Ok(prepared)) => prepared,
            Some(Err(error)) => {
                // Refus lu avant l'envoi réseau : l'erreur appartient à la
                // tentative que l'UI attend (« Activer » l'a mise en attente).
                // Un `VoiceEvent::Error` global ne libérerait pas cette
                // attente ; on normalise donc le retour en Ready + erreur,
                // réessayable, sans toucher la capture ni arrêter l'aperçu.
                let changed = {
                    let mut machine = self.camera.lock_or_recover();
                    machine.publish_refused(attempt, session, error)
                };
                if changed {
                    self.emit_camera(self.camera_status()).await;
                }
                return Ok(());
            }
            None => return Ok(()),
        };
        match self
            .camera
            .lock_or_recover()
            .request_publish(attempt, session)
        {
            crate::camera_state::PublishRequest::Begin => {}
            crate::camera_state::PublishRequest::Already => return Ok(()),
            crate::camera_state::PublishRequest::Refused(_) => {
                anyhow::bail!(t("camera.waiting"));
            }
        }
        self.emit_camera(self.camera_status()).await;
        let publication = tokio::time::timeout(
            Duration::from_secs(10),
            room.local_participant().publish_track(
                LocalTrack::Video(track),
                camera_publish_options(),
            ),
        )
        .await;
        let publication = match publication {
            Ok(Ok(publication)) => Ok(publication),
            Ok(Err(error)) => Err(format!("Activation caméra : {error}")),
            Err(_) => Err("Activation caméra : délai réseau dépassé.".to_string()),
        };
        match publication {
            Ok(publication) => {
                let mut guard = self.session.lock().await;
                let generation = self.generation.load(Ordering::Acquire);
                let present = guard
                    .as_mut()
                    .and_then(|session_state| session_state.camera.as_mut())
                    .is_some_and(|camera| camera.attempt == attempt && camera.session == session);
                let outcome = {
                    let mut machine = self.camera.lock_or_recover();
                    machine.settle_publish(attempt, session, generation, present)
                };
                let outcome = if outcome == crate::camera_state::PublishOutcome::Install {
                    match guard
                        .as_mut()
                        .and_then(|session_state| session_state.camera.as_mut())
                        .filter(|camera| camera.attempt == attempt && camera.session == session)
                    {
                        Some(camera) => {
                            camera.sid = Some(publication.sid());
                            crate::camera_state::PublishOutcome::Install
                        }
                        None => crate::camera_state::PublishOutcome::Unpublish,
                    }
                } else {
                    outcome
                };
                drop(guard);
                if outcome == crate::camera_state::PublishOutcome::Install {
                    log::info!(
                        "[Sion][caméra] publication codec=vp8 débit=1500000 fps=30 simulcast=true"
                    );
                    self.emit_camera(self.camera_status()).await;
                    // La piste est publiée : la tuile locale peut lire les
                    // images post-effets par la voie publique. La tâche
                    // s'arrête d'elle-même dès que la tentative ne publie
                    // plus ; un arrêt net émet aussi RemoveVideo.
                    self.spawn_camera_loopback(attempt, session);
                } else {
                    // Publication demandée puis abandonnée (arrêt, remplacement,
                    // départ) : retirer la piste qui vient d'aboutir, même si
                    // la capture locale a déjà été libérée.
                    let _ = tokio::time::timeout(
                        Duration::from_secs(3),
                        room.local_participant().unpublish_track(&publication.sid()),
                    )
                    .await;
                    log::info!("[Sion][caméra] publication tardive retirée");
                }
            }
            Err(error) => {
                let changed = {
                    let mut machine = self.camera.lock_or_recover();
                    machine.publish_failed(attempt, session, error)
                };
                if changed {
                    self.emit_camera(self.camera_status()).await;
                }
            }
        }
        Ok(())
    }

    /// Échec explicite de la capture courante : l'état garde l'erreur, la
    /// caméra et la piste sont libérées, et la tentative est invalidée.
    async fn camera_fail(&self, attempt: u64, session: u64, message: String) {
        let changed = {
            let mut machine = self.camera.lock_or_recover();
            machine.fail(attempt, session, message)
        };
        if !changed {
            return;
        }
        self.next_camera_attempt();
        self.teardown_camera(Some(attempt)).await;
        let status = self.camera_status();
        log::warn!(
            "[Sion][caméra] tentative {} échouée : {}",
            status.attempt,
            status.error.as_deref().unwrap_or("?")
        );
        self.emit_camera(status).await;
    }

    async fn camera_capture_failed(self: &Arc<Self>, token: u64) -> Result<()> {
        let found = {
            let guard = self.session.lock().await;
            guard
                .as_ref()
                .and_then(|session| session.camera.as_ref())
                .filter(|camera| camera.capture.matches_token(token))
                .map(|camera| {
                    (
                        camera.attempt,
                        camera.session,
                        camera.capture.error.lock_or_recover().clone(),
                    )
                })
        };
        if let Some((attempt, session, error)) = found {
            let message = error
                .filter(|error| !error.trim().is_empty())
                .unwrap_or_else(|| t("gpui.ui.the_camera_stopped_transmitting").to_owned());
            self.camera_fail(attempt, session, message).await;
        }
        Ok(())
    }

    /// Réveil coalescé de l'aperçu privé : le GUI s'y abonne, lit une première
    /// fois avec [`Self::camera_preview_frame`], puis attend `changed()`. Le
    /// compteur ne porte pas la frame ; le slot « dernière copie » reste la
    /// seule source, donc une rafale ne crée jamais de file.
    pub fn camera_preview_updates(&self) -> tokio::sync::watch::Receiver<u64> {
        self.camera_preview_wake.subscribe()
    }

    /// Dernière image utilisable de l'aperçu privé (I420, effets appliqués)
    /// avec le jeton de la tentative qui l'a produite. L'UI la convertit
    /// elle-même en `RenderImage` : aucune clé caméra n'entre dans `videos`,
    /// donc ni panneau partagé ni PiP ne l'affichent.
    pub fn camera_preview_frame(
        &self,
    ) -> Option<(u64, crate::camera::PreviewFrame)> {
        let status = self.camera_status();
        if !status.phase.active() {
            return None;
        }
        // Une reconfiguration d'effets rend immédiatement l'ancienne copie
        // inutilisable : le fil de capture ne vide son slot qu'à l'itération
        // suivante, et une caméra lente peut tarder. Aucun consommateur ne
        // doit convertir ni afficher une image d'une révision périmée.
        let control = crate::camera_effects::control();
        if control.applying() {
            return None;
        }
        let revision = control.revision();
        let slot = self.camera_preview.lock_or_recover();
        let (attempt, frame) = slot.as_ref()?;
        if *attempt != status.attempt
            || self.camera_attempt.load(Ordering::Acquire) != *attempt
        {
            return None;
        }
        frame
            .lock_or_recover()
            .as_ref()
            .filter(|frame| frame.revision == revision)
            .cloned()
            .map(|frame| (*attempt, frame))
    }

    /// Vérifie, sans cloner les plans I420, qu'une copie convertie reste
    /// adoptable : tentative courante et phase active (readiness), effets
    /// stables et de la même révision, slot encore installé pour cette
    /// tentative/révision, et séquence postérieure à `last_seq`. La séquence
    /// du slot peut avoir avancé : l'égalité avec la dernière copie du
    /// producteur n'est pas exigée, sinon une conversion plus lente que la
    /// source (33 ms) serait rejetée à chaque image.
    pub(crate) fn camera_preview_is(
        &self,
        attempt: u64,
        seq: u64,
        revision: u64,
        last_seq: u64,
    ) -> bool {
        let status = self.camera_status();
        let control = crate::camera_effects::control();
        let slot = self.camera_preview.lock_or_recover();
        let slot = slot.as_ref().and_then(|(current, frame)| {
            if *current != attempt {
                return None;
            }
            let frame = frame.lock_or_recover();
            frame.as_ref().map(|frame| crate::camera::PreviewStamp {
                attempt: *current,
                seq: frame.seq,
                revision: frame.revision,
            })
        });
        crate::camera::preview_admit(
            crate::camera::PreviewStamp {
                attempt,
                seq,
                revision,
            },
            slot,
            last_seq,
            status.attempt == attempt
                && status.phase.active()
                && self.camera_attempt.load(Ordering::Acquire) == attempt,
            control.applying(),
            control.revision(),
        )
    }

    /// Origine d'un pointeur émis. Le réglage « ma souris est partagée » ne
    /// gouverne que les surfaces de partage ; le PiP garde sa propre option.
    fn cursor_allowed(&self, source: CursorSource) -> bool {
        source == CursorSource::Pip || self.share_cursor.load(Ordering::Acquire)
    }

    /// Applique le réglage « ma souris est partagée ». Au passage OFF, chaque
    /// cible déjà vue reçoit un `expire` ciblé — le protocole Tauri, seul
    /// nettoyage possible pour un pointeur distant. Un PiP activé séparément
    /// n'est pas expiré ici, et rester OFF n'émet plus rien.
    pub fn set_share_cursor(self: &Arc<Self>, enabled: bool) {
        let previous = self.share_cursor.swap(enabled, Ordering::AcqRel);
        if enabled || !previous {
            return;
        }
        // Les paquets déjà enfilés sous cette génération sont jetés au dernier
        // point avant publication, même si le réglage est réactivé aussitôt.
        self.cursor_generation.fetch_add(1, Ordering::AcqRel);
        let pip = self.pip_cursor_targets.lock_or_recover();
        let targets: Vec<String> = {
            let mut targets = self.cursor_targets.lock_or_recover();
            let list = targets
                .iter()
                .filter(|target| !pip.contains(*target))
                .cloned()
                .collect();
            targets.clear();
            list
        };
        drop(pip);
        if targets.is_empty() {
            return;
        }
        let service = self.clone();
        self.runtime.spawn(async move {
            for target in targets {
                service
                    .emit_cursor_expire(CursorSource::Share, &target)
                    .await;
            }
        });
    }

    /// Signale que le pointeur quitte le partage : sans ça l'hôte garde la
    /// flèche affichée jusqu'à l'expiration de cinq secondes. La cible reste
    /// marquée « déjà vue » pour que le passage OFF puisse l'expirer aussi.
    pub fn publish_cursor_hide(self: &Arc<Self>, target: String) {
        self.hide_cursor_from(CursorSource::Share, target);
    }

    /// Même chose pour l'incrustation système, qui a sa propre option.
    pub fn publish_pip_cursor_hide(self: &Arc<Self>, target: String) {
        self.hide_cursor_from(CursorSource::Pip, target);
    }

    fn hide_cursor_from(self: &Arc<Self>, source: CursorSource, target: String) {
        if !self.cursor_allowed(source) {
            return;
        }
        let known = match source {
            CursorSource::Share => self.cursor_targets.lock_or_recover().contains(&target),
            CursorSource::Pip => self.pip_cursor_targets.lock_or_recover().contains(&target),
        };
        if !known {
            return;
        }
        let service = self.clone();
        self.runtime.spawn(async move {
            service.emit_cursor_expire(source, &target).await;
        });
    }

    /// Publie la position du pointeur local sur un partage, sur le même canal
    /// que le client Tauri (`sion-cursor`, coordonnées normalisées [0, 1]).
    /// Fire-and-forget : une position ratée est remplacée par la suivante.
    pub fn publish_cursor(self: &Arc<Self>, target: String, name: String, x: f32, y: f32) {
        self.publish_cursor_from(CursorSource::Share, target, name, x, y);
    }

    /// Pointeur de l'incrustation système : sa propre option s'applique déjà
    /// dans la vue PiP, la garde du panneau ne doit pas la contredire.
    pub fn publish_pip_cursor(self: &Arc<Self>, target: String, name: String, x: f32, y: f32) {
        self.publish_cursor_from(CursorSource::Pip, target, name, x, y);
    }

    fn publish_cursor_from(
        self: &Arc<Self>,
        source: CursorSource,
        target: String,
        name: String,
        x: f32,
        y: f32,
    ) {
        if !self.cursor_allowed(source) {
            return;
        }
        // Marquer dès la mise en file : un départ immédiat de la tuile doit
        // encore pouvoir expirer ce pointeur, comme avant la garde.
        self.track_cursor(source, &target);
        let generation = self.cursor_generation.load(Ordering::Acquire);
        let service = self.clone();
        self.runtime.spawn(async move {
            // Premier filtre : un OFF déjà survenu au moment du spawn évite
            // même de construire le paquet. La barrière réelle est sous le
            // verrou de session, dans `publish_cursor_packet`.
            if !cursor_emission_allowed(
                source,
                service.share_cursor.load(Ordering::Acquire),
                generation,
                service.cursor_generation.load(Ordering::Acquire),
            ) {
                return;
            }
            let payload = json!({
                "x": x,
                "y": y,
                "t": target.clone(),
                "n": name.clone(),
                "ts": std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
            });
            match service
                .publish_cursor_packet("sion-cursor", payload, source, generation)
                .await
            {
                Ok(LockedEmission::Dropped) => {
                    // En file derrière une publication : le verrou a été
                    // obtenu après le passage OFF, `publish_data` n'a pas été
                    // appelé. Rien à expirer, rien n'est parti.
                    #[cfg(debug_assertions)]
                    service.record_preview_cursor(json!({
                        "kind": "dropped",
                        "source": source.label(),
                        "t": target,
                    }));
                }
                Ok(LockedEmission::Submitted) => {
                    #[cfg(debug_assertions)]
                    service.record_preview_cursor(json!({
                        "kind": "position",
                        "source": source.label(),
                        "t": target,
                        "x": x,
                        "y": y,
                        "outcome": "submitted",
                    }));
                    service.log_cursor_publication(&target, x, y, &name);
                    if source == CursorSource::Share
                        && service.cursor_generation.load(Ordering::Acquire) != generation
                    {
                        // Le réglage s'est coupé pendant l'envoi : cet `expire`
                        // arrive après la position. On ne peut pas retirer un
                        // clic déjà reçu, mais une position se nettoie ainsi.
                        service.emit_cursor_expire(CursorSource::Share, &target).await;
                    }
                }
                Ok(LockedEmission::NoSession) => {
                    // Harnais sans appel : l'intention a franchi la garde,
                    // aucun paquet réel n'existe.
                    #[cfg(debug_assertions)]
                    service.record_preview_cursor(json!({
                        "kind": "position",
                        "source": source.label(),
                        "t": target,
                        "x": x,
                        "y": y,
                        "outcome": "no-session",
                    }));
                }
                Err(_) => {}
            }
        });
    }

    /// Publie un clic souris sur un partage (canal `sion-cursor-click`).
    /// Le format est compatible avec le client Tauri : champ `click: true`,
    /// pas de `b` (bouton), cible dans `t`. Aucun `expire` ne peut retirer un
    /// clic déjà reçu : la garde doit donc le refuser avant l'envoi.
    pub fn publish_click(
        self: &Arc<Self>,
        target: String,
        _button: String,
        x: f32,
        y: f32,
    ) {
        if !self.cursor_allowed(CursorSource::Share) {
            return;
        }
        let generation = self.cursor_generation.load(Ordering::Acquire);
        let service = self.clone();
        self.runtime.spawn(async move {
            if !cursor_emission_allowed(
                CursorSource::Share,
                service.share_cursor.load(Ordering::Acquire),
                generation,
                service.cursor_generation.load(Ordering::Acquire),
            ) {
                return;
            }
            let payload = json!({
                "x": x,
                "y": y,
                "t": target.clone(),
                "click": true,
                "ts": std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
            });
            match service
                .publish_cursor_packet(
                    "sion-cursor-click",
                    payload,
                    CursorSource::Share,
                    generation,
                )
                .await
            {
                Ok(LockedEmission::Dropped) => {
                    #[cfg(debug_assertions)]
                    service.record_preview_cursor(json!({
                        "kind": "dropped",
                        "source": CursorSource::Share.label(),
                        "t": target,
                    }));
                }
                Ok(LockedEmission::Submitted) => {
                    #[cfg(debug_assertions)]
                    service.record_preview_cursor(json!({
                        "kind": "click",
                        "source": CursorSource::Share.label(),
                        "t": target,
                        "x": x,
                        "y": y,
                        "outcome": "submitted",
                    }));
                }
                Ok(LockedEmission::NoSession) => {
                    #[cfg(debug_assertions)]
                    service.record_preview_cursor(json!({
                        "kind": "click",
                        "source": CursorSource::Share.label(),
                        "t": target,
                        "x": x,
                        "y": y,
                        "outcome": "no-session",
                    }));
                }
                Err(_) => {}
            }
        });
    }

    fn track_cursor(&self, source: CursorSource, target: &str) {
        let targets = match source {
            CursorSource::Share => &self.cursor_targets,
            CursorSource::Pip => &self.pip_cursor_targets,
        };
        targets.lock_or_recover().insert(target.to_owned());
    }

    async fn emit_cursor_expire(&self, source: CursorSource, target: &str) {
        #[cfg(not(debug_assertions))]
        let _ = source;
        #[cfg(debug_assertions)]
        self.record_preview_cursor(json!({
            "kind": "expire",
            "source": source.label(),
            "t": target,
        }));
        let payload = json!({ "expire": true, "t": target });
        let _ = self.publish("sion-cursor", payload).await;
    }

    /// Une trace par seconde au plus, après la garde : de quoi prouver dans le
    /// journal que les paquets partent réellement sans noyer la sortie.
    fn log_cursor_publication(&self, target: &str, x: f32, y: f32, name: &str) {
        static DERNIERE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let maintenant = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        if maintenant.saturating_sub(DERNIERE.load(std::sync::atomic::Ordering::Relaxed)) > 1000 {
            DERNIERE.store(maintenant, std::sync::atomic::Ordering::Relaxed);
            log::info!("[Sion GPUI] curseur publié vers {target} : {x:.3}/{y:.3} ({name})");
        }
    }

    #[cfg(debug_assertions)]
    pub fn preview_cursor_enable(&self) {
        self.preview_cursor_active.store(true, Ordering::Release);
    }

    #[cfg(debug_assertions)]
    pub fn preview_cursor_log(&self) -> Vec<Value> {
        self.preview_cursor_entries.lock_or_recover().clone()
    }

    #[cfg(debug_assertions)]
    fn record_preview_cursor(&self, entry: Value) {
        if !self.preview_cursor_active.load(Ordering::Acquire) {
            return;
        }
        let mut entries = self.preview_cursor_entries.lock_or_recover();
        if entries.len() >= 256 {
            entries.drain(..128);
        }
        entries.push(entry);
    }

    fn local_identity(&self) -> Option<String> {
        self.own_identity.lock_or_recover().clone()
    }

    /// Pose le badge d'un participant et réarme son expiration. La génération
    /// est vérifiée avant toute écriture : un paquet reçu pendant un
    /// changement de salon ne peut pas ressusciter un badge ailleurs.
    async fn show_sound_badge(
        self: &Arc<Self>,
        identity: &str,
        emoji: &str,
        duration_ms: u64,
        generation: u64,
    ) {
        if identity.is_empty() || generation != self.generation.load(Ordering::Acquire) {
            return;
        }
        let moved = self
            .change(|state| {
                apply_sound_badge(&mut state.sound_badges, identity, emoji, duration_ms, Instant::now())
            })
            .await;
        if moved {
            self.spawn_badge_expiry(identity.to_owned(), generation);
        }
    }

    /// Une tâche bornée par badge, comme `spawn_badge_expiry` de Tauri : elle
    /// se réveille à l'échéance, la relit sous verrou (un autre son a pu la
    /// prolonger) et sort dès que le badge a disparu ou que la session change.
    fn spawn_badge_expiry(self: &Arc<Self>, identity: String, generation: u64) {
        let service = self.clone();
        self.runtime.spawn(async move {
            loop {
                if generation != service.generation.load(Ordering::Acquire) {
                    return;
                }
                let remaining = {
                    let state = service.state.lock_or_recover();
                    state
                        .sound_badges
                        .iter()
                        .find(|badge| badge.identity == identity)
                        .map(|badge| badge.until.saturating_duration_since(Instant::now()))
                };
                let Some(remaining) = remaining else {
                    return;
                };
                if !remaining.is_zero() {
                    tokio::time::sleep(remaining).await;
                    continue;
                }
                let cleared = service
                    .change(|state| {
                        expire_sound_badge(&mut state.sound_badges, &identity, Instant::now())
                    })
                    .await;
                if cleared {
                    return;
                }
            }
        });
    }

    async fn publish(&self, topic: &str, payload: Value) -> Result<()> {
        if let Some(session) = self.session.lock().await.as_ref() {
            self.publish_session(session, topic, payload).await?;
        }
        Ok(())
    }

    /// Chemin unique de publication/E2EE : la clé est posée juste avant
    /// `publish_data`, comme avant l'extraction.
    async fn publish_session(&self, session: &Session, topic: &str, payload: Value) -> Result<()> {
        if let Some(key) = self.own_key.lock_or_recover().as_ref() {
            self.keys.set_key(
                &key.identite.clone().into(),
                key.index as i32,
                key.cle.clone(),
            );
        }
        session
            .room
            .local_participant()
            .publish_data(DataPacket {
                payload: serde_json::to_vec(&payload)?,
                topic: Some(topic.into()),
                reliable: true,
                ..Default::default()
            })
            .await?;
        Ok(())
    }

    /// Publication d'un pointeur ou d'un clic : le verrou de session est pris
    /// d'abord, puis la garde est revalidée juste avant `publish_data`. Un
    /// paquet qui attendait une publication en cours est ainsi refusé après
    /// un passage OFF, alors qu'un paquet déjà soumis ne peut plus l'être.
    async fn publish_cursor_packet(
        &self,
        topic: &str,
        payload: Value,
        source: CursorSource,
        generation: u64,
    ) -> Result<LockedEmission> {
        let (guard, gate) = gate_under_session_lock(
            &self.session,
            || {
                cursor_emission_allowed(
                    source,
                    self.share_cursor.load(Ordering::Acquire),
                    generation,
                    self.cursor_generation.load(Ordering::Acquire),
                )
            },
        )
        .await;
        match gate {
            LockedGate::NoSession => Ok(LockedEmission::NoSession),
            LockedGate::Refused => Ok(LockedEmission::Dropped),
            LockedGate::Open => {
                let session = guard.as_ref().expect("garde ouverte sans session");
                self.publish_session(session, topic, payload).await?;
                Ok(LockedEmission::Submitted)
            }
        }
    }

    async fn media_path(
        &self,
        mxc: &str,
        extension: &str,
        max_bytes: Option<usize>,
    ) -> Result<PathBuf> {
        let url = self
            .core
            .url_media(mxc)
            .context(t("gpui.ui.media_unavailable"))?;
        let key = url
            .split_once("localhost/")
            .context(t("gpui.ui.invalid_matrix_address"))?
            .1;
        let bytes = self.core.media(key, false).await?;
        anyhow::ensure!(
            max_bytes.is_none_or(|max| bytes.len() <= max),
            t("gpui.ui.meme_too_large_maximum_6_mib")
        );
        let directory = self.directory.join("cache/voice");
        let path = directory.join(format!("{}.{}", uuid::Uuid::new_v4(), extension));
        crate::config::private_write(&path, &bytes)?;
        Ok(path)
    }

    /// Joue un son de board et rend sa durée réellement lue (ms) : `play_clip`
    /// mesure le PCM qu'il met en lecture — les métadonnées Matrix comme la
    /// durée du conteneur peuvent manquer ou mentir, comme le note
    /// `soundboardService.ts` (`playSoundLocal` rend la durée mesurée).
    /// `None` : rien n'a été joué (sourdine, board coupé, budget de clips
    /// épuisé).
    async fn play_sound(&self, mxc: &str, gain: f32) -> Result<Option<u64>> {
        let preferences = self.preferences.lock_or_recover().clone();
        let Some(gain) = preferences.board_gain(false, gain) else {
            return Ok(None);
        };
        if self.state.lock_or_recover().deafened {
            return Ok(None);
        }
        let path = self.media_path(mxc, "audio", None).await?;
        crate::media::play_clip(path, gain, self.events.clone()).await
    }

    fn meme_allowed(&self, generation: u64) -> bool {
        generation == self.generation.load(Ordering::Acquire)
            && !self.controls.lock_or_recover().deafened
            && self.preferences.lock_or_recover().memeboard_enabled
    }

    fn reserve_meme(&self, generation: u64) -> Option<crate::meme_overlay::Requete> {
        self.meme_allowed(generation)
            .then(crate::meme_overlay::Requete::prendre)
            .flatten()
    }

    async fn play_meme(
        self: &Arc<Self>,
        request: crate::meme_overlay::Requete,
        mxc: &str,
        gain: f32,
        sender: String,
        generation: u64,
    ) -> Result<()> {
        if request.jeton().annule() || !self.meme_allowed(generation) {
            return Ok(());
        }
        let path = self.media_path(mxc, "meme", Some(6 * 1024 * 1024)).await?;
        if request.jeton().annule() || !self.meme_allowed(generation) {
            let _ = tokio::fs::remove_file(path).await;
            return Ok(());
        }
        let gain = self
            .preferences
            .lock_or_recover()
            .board_gain(true, gain)
            .unwrap_or(0.)
            .clamp(0., 3.);
        let weak = Arc::downgrade(self);
        crate::memes::play(
            request,
            path,
            Some(sender),
            gain,
            move || {
                weak.upgrade()
                    .is_none_or(|service| !service.meme_allowed(generation))
            },
            self.events.clone(),
        )
    }

    fn allow_meme(&self, identity: &str) -> bool {
        let mut times = self.meme_times.lock_or_recover();
        let now = std::time::Instant::now();
        times.retain(|_, time| now.duration_since(*time) < Duration::from_secs(60));
        if times
            .get(identity)
            .is_some_and(|time| time.elapsed() < Duration::from_secs(5))
        {
            return false;
        }
        times.insert(identity.into(), now);
        true
    }

    /// Applique une intention de participation venue de l'UI. `room` et
    /// `armed` sont ceux de l'intention, revérifiés maintenant : un menu
    /// resté ouvert pendant un changement de salon n'agit pas sur le nouveau.
    /// Aucune activation n'est décidée ici au rendu ; cette méthode est
    /// appelée sur clic ou sur adoption d'une session.
    async fn set_transcription(
        self: &Arc<Self>,
        room: String,
        armed: bool,
        preferences: Preferences,
        generation: u64,
    ) -> Result<()> {
        {
            let state = self.state.lock_or_recover();
            anyhow::ensure!(
                state.room.as_deref() == Some(room.as_str()),
                t("gpui.ui.join_a_voice_channel_to_participate_in_transcription")
            );
        }
        if self.generation.load(Ordering::Acquire) != generation {
            return Ok(());
        }
        *self.preferences.lock_or_recover() = preferences;
        self.change(|state| state.transcription_armed = armed).await;
        let peers = self.state.lock_or_recover().armed_peers.len();
        log::info!("[Sion][transcribe] intention locale : armé={armed}, pairs={peers}");
        // `setLocalArmed` de Tauri est best-effort : un paquet perdu ne doit
        // pas empêcher notre propre moteur de tourner.
        if self
            .publish("sion-transcribe-arm", json!({ "armed": armed }))
            .await
            .is_err()
        {
            log::warn!("[Sion][transcribe] annonce d'armement non publiée");
        }
        // Le calcul du moteur est détaché de la boucle de commandes : un
        // chargement de modèle peut durer plusieurs secondes, et un arrêt,
        // un changement de salon ou un mute doivent pouvoir s'appliquer
        // immédiatement. `update_transcription` sérialise les démarrages et
        // `start_is_current` abandonne celui qui n'est plus justifié.
        #[cfg(feature = "local-inference")]
        {
            let service = self.clone();
            let recovery_room = room.clone();
            self.runtime.spawn(async move {
                if armed {
                    // Une session démarrée par un pair avant notre arrivée ne
                    // revient pas en direct : elle est dans l'historique.
                    service
                        .recover_transcript_session(&recovery_room, generation)
                        .await;
                } else {
                    service.transcript_proposed.store(false, Ordering::Release);
                }
                if let Err(error) = service.update_transcription().await {
                    service
                        .emit(VoiceEvent::Error(format!("{error:#}")))
                        .await;
                }
            });
            Ok(())
        }
        #[cfg(not(feature = "local-inference"))]
        {
            self.update_transcription().await
        }
    }

    /// Reconstruit la session active à partir de l'historique du salon, une
    /// fois par armement. Les événements sont absorbés dans l'ordre
    /// chronologique, avec les mêmes règles que le direct (start le plus
    /// ancien, ids terminés, fraîcheur 12 h) ; un start périmé ou terminé ne
    /// peut donc pas ressusciter.
    #[cfg(feature = "local-inference")]
    async fn recover_transcript_session(self: &Arc<Self>, room: &str, generation: u64) {
        // Déjà une session adoptée en direct : ne pas rejouer l'historique et
        // risquer de remplacer la session courante par une plus ancienne.
        if self
            .transcript_sessions
            .lock_or_recover()
            .current()
            .is_some()
        {
            return;
        }
        // Un lien v2 déjà connu du direct fait foi : l'historique ne doit pas
        // le remplacer par un lien plus ancien encore présent côté serveur.
        if self.v2_sessions.lock_or_recover().link().is_some() {
            return;
        }
        let history = match self
            .core
            .historique_filtre(
                room,
                &[
                    "com.sion.transcript.session".into(),
                    crate::transcription::V2_MARKER_EVENT_TYPE.into(),
                ],
            )
            .await
        {
            Ok(history) => history,
            // L'historique est un confort : le direct et le paquet d'armement
            // restent les sources normales.
            Err(_) => return,
        };
        let remote_armed = {
            let state = self.state.lock_or_recover();
            if self.generation.load(Ordering::Acquire) != generation
                || state.room.as_deref() != Some(room)
                || !state.transcription_armed
            {
                return;
            }
            // Les armés se ré-annoncent sur `ParticipantActive` : la liste est
            // fiable pour distinguer une session encore couverte d'un résidu.
            !state.armed_peers.is_empty()
        };
        let mut events: Vec<&sion_matrix::EvenementSion> = history.iter().collect();
        events.sort_by(|a, b| {
            let ts = |event: &sion_matrix::EvenementSion| {
                event.content["ts"].as_i64().unwrap_or(event.ts)
            };
            ts(*a).cmp(&ts(*b)).then_with(|| a.event_id.cmp(&b.event_id))
        });
        let now = chrono::Utc::now().timestamp_millis();
        {
            let mut v2 = self
                .v2_sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for event in &events {
                if event.type_ == crate::transcription::V2_MARKER_EVENT_TYPE {
                    if let Some(marker) = crate::transcription::parse_v2_marker(event) {
                        v2.absorb(&marker, (event.ts, event.event_id.clone()));
                    }
                }
            }
            // Un vieux start jamais terminé ne doit pas rester bloquant.
            v2.prune_stale_starts(now);
        }
        // Un `link` retrouvé seulement dans l'historique n'est repris que s'il
        // est vivant. Sinon la session a survécu à la fin de l'appel (tout le
        // monde est parti sans terminer) : on publie sa fin `stale` dans le
        // vocal et on l'oublie localement, sans désarmer le clic en cours,
        // puis la proposition normale repart sur une session neuve.
        let stale_link = self
            .v2_sessions
            .lock_or_recover()
            .link()
            .filter(|link| {
                crate::transcription::recovered_link_decision(link.order.0, now, remote_armed, false)
                    == crate::transcription::RecoveredLink::EndStale
            })
            .cloned();
        let mut stale_ended = false;
        if let Some(link) = stale_link {
            if let Err(error) = self
                .core
                .envoyer_evenement(
                    room,
                    crate::transcription::V2_MARKER_EVENT_TYPE,
                    crate::transcription::v2_end_payload(
                        &link.id,
                        Some(&link.room),
                        crate::transcription::V2_END_REASON_STALE,
                        now,
                    ),
                )
                .await
            {
                log::warn!("[Sion][transcribe] fin stale non publiée : {error}");
            }
            let marker = crate::transcription::V2Marker {
                action: crate::transcription::V2Action::End,
                id: link.id.clone(),
                room: Some(link.room.clone()),
                parent: Some(link.parent.clone()),
                ts: now,
                reason: Some(crate::transcription::V2_END_REASON_STALE.into()),
            };
            let ended = {
                let mut v2 = self
                    .v2_sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if v2.link().is_some_and(|current| current.id == link.id) {
                    v2.absorb(&marker, (now, format!("$local-v2-stale-{}", link.id)))
                } else {
                    crate::transcription::V2Change::Ignored
                }
            };
            if ended == crate::transcription::V2Change::Ended {
                stale_ended = true;
                self.on_v2_session_ended(&link.id, false).await;
                log::info!(
                    "[Sion][transcribe] ancien lien v2 terminé (stale) : session {}",
                    link.id
                );
            }
        }
        // Le legacy reste lisible, mais un `start` v1 n'est absorbé que sans
        // lien v2 : sinon il ferait basculer le moteur dans le salon vocal.
        // Une session v2 terminée `stale` garde la même autorité : ses vieux
        // marqueurs v1 ne doivent pas ressusciter dans le vocal.
        let legacy_allowed = !stale_ended
            && crate::transcription::legacy_session_allowed(
                &self
                    .v2_sessions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()),
            );
        if legacy_allowed {
            let mut sessions = self.transcript_sessions.lock_or_recover();
            for event in events {
                if event.type_ == "com.sion.transcript.session" {
                    if let Some(parsed) = transcript_session_event(event) {
                        sessions.absorb(&parsed, now);
                    }
                }
            }
        }
        // État puis sessions : même ordre que l'annonce et `update`, pour
        // qu'aucun chemin ne prenne les deux verrous en sens inverse.
        let armed = self.state.lock_or_recover().transcription_armed;
        let current = self.v2_sessions.lock_or_recover().link().is_some()
            || self
                .transcript_sessions
                .lock_or_recover()
                .current()
                .is_some();
        log::info!(
            "[Sion][transcribe] historique absorbé : session active={current}, armé={armed}"
        );
    }

    /// Échec de démarrage (modèle, moteur) : couper l'intention locale et
    /// l'annoncer, comme `disarmTranscription` de Tauri. L'erreur remonte à
    /// l'UI une seule fois ; un recompute ne relance pas une boucle.
    #[cfg(feature = "local-inference")]
    async fn disarm_transcription_failure(&self) {
        self.change(|state| state.transcription_armed = false)
            .await;
        if self
            .publish("sion-transcribe-arm", json!({ "armed": false }))
            .await
            .is_err()
        {
            log::warn!("[Sion][transcribe] désarmement non publié");
        }
        self.transcript_proposed.store(false, Ordering::Release);
    }

    /// Publie au plus une proposition de session par armement. Le moteur ne
    /// démarre pas ici : il attend l'écho Matrix (ou le `start` du pair), donc
    /// une annonce ou un clic ne peut pas lancer l'ASR sur un état non durable.
    #[cfg(feature = "local-inference")]
    async fn propose_transcript_session(self: &Arc<Self>, room: &str, generation: u64) -> Result<()> {
        if self.transcript_proposed.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        let still_valid = {
            let state = self.state.lock_or_recover();
            self.generation.load(Ordering::Acquire) == generation
                && state.room.as_deref() == Some(room)
                && state.transcription_armed
        };
        if !still_valid {
            self.transcript_proposed.store(false, Ordering::Release);
            return Ok(());
        }
        let id = uuid::Uuid::new_v4().to_string();
        let timestamp = chrono::Utc::now().timestamp_millis();
        let published = self
            .core
            .envoyer_evenement(
                room,
                crate::transcription::V2_MARKER_EVENT_TYPE,
                crate::transcription::v2_start_payload(&id, timestamp),
            )
            .await;
        if published.is_err() {
            // Tauri remet `sessionProposed = false` et continue : une
            // proposition ratée reste retentable au prochain recompute.
            self.transcript_proposed.store(false, Ordering::Release);
            log::warn!("[Sion][transcribe] proposition v2 non publiée");
            return Ok(());
        }
        // Le start v2 seul ne démarre pas le moteur : l'élection puis le
        // `link` décident du salon de session (plan 4.1).
        {
            let marker = crate::transcription::V2Marker {
                action: crate::transcription::V2Action::Start,
                id: id.clone(),
                room: None,
                parent: None,
                ts: timestamp,
                reason: None,
            };
            self.v2_sessions
                .lock_or_recover()
                .absorb(&marker, (timestamp, format!("~{id}")));
        }
        log::info!("[Sion][transcribe] proposition v2 publiée, élection en cours");
        let service = self.clone();
        let voice_room = room.to_owned();
        self.runtime.spawn(async move {
            service
                .run_v2_election(voice_room, id, generation, timestamp)
                .await;
        });
        Ok(())
    }

    /// Fenêtre d'élection : ~1,5 s puis relecture des marqueurs v2 du salon
    /// vocal. Le plus ancien `start` (ordre serveur) crée le salon et publie
    /// le `link` ; les autres attendent. Repli à ~20 s sans lien : la
    /// proposition restante crée à son tour, le premier `link` tranche. Un
    /// `link` réel a déjà mis 11 s à arriver, d'où la marge large.
    #[cfg(feature = "local-inference")]
    async fn run_v2_election(
        self: Arc<Self>,
        voice_room: String,
        id: String,
        generation: u64,
        started_at: i64,
    ) {
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        if self.generation.load(Ordering::Acquire) != generation {
            return;
        }
        let decision = self.refresh_v2_decision(&voice_room, &id, started_at).await;
        match decision {
            crate::transcription::ElectionDecision::Create => {
                self.create_linked_session(voice_room, id, started_at, generation)
                    .await;
            }
            crate::transcription::ElectionDecision::Superseded => {
                self.publish_superseded(&voice_room, &id).await;
            }
            crate::transcription::ElectionDecision::Wait => {
                // Repli : sans `link` après ~20 s au total, cette proposition
                // crée à son tour ; le premier lien publié restera autoritaire.
                tokio::time::sleep(Duration::from_millis(18_500)).await;
                if self.generation.load(Ordering::Acquire) != generation {
                    return;
                }
                let still_unlinked = self.v2_sessions.lock_or_recover().link().is_none();
                if still_unlinked {
                    self.create_linked_session(voice_room, id, started_at, generation)
                        .await;
                }
            }
        }
    }

    /// Relit les marqueurs v2 du salon vocal et décide pour notre proposition.
    #[cfg(feature = "local-inference")]
    async fn refresh_v2_decision(
        &self,
        voice_room: &str,
        id: &str,
        started_at: i64,
    ) -> crate::transcription::ElectionDecision {
        let markers = self
            .core
            .historique_filtre(
                voice_room,
                &[crate::transcription::V2_MARKER_EVENT_TYPE.to_owned()],
            )
            .await
            .unwrap_or_default();
        let mut events: Vec<&sion_matrix::EvenementSion> =
            markers.iter().collect();
        events.sort_by(|a, b| a.ts.cmp(&b.ts).then_with(|| a.event_id.cmp(&b.event_id)));
        let mut v2 = self.v2_sessions.lock_or_recover();
        // Notre écho peut manquer dans la fenêtre courte : l'ordre local
        // (horodatage d'envoi) reste un candidat, jamais une adoption.
        let local = crate::transcription::V2Marker {
            action: crate::transcription::V2Action::Start,
            id: id.to_owned(),
            room: None,
            parent: None,
            ts: started_at,
            reason: None,
        };
        v2.absorb(&local, (started_at, format!("~{id}")));
        for event in events {
            if let Some(marker) = crate::transcription::parse_v2_marker(event) {
                v2.absorb(&marker, (event.ts, event.event_id.clone()));
            }
        }
        // Un start jamais terminé (crash, jour précédent) ne doit pas gagner
        // l'élection ni faire attendre 20 s pour rien.
        v2.prune_stale_starts(chrono::Utc::now().timestamp_millis());
        crate::transcription::election_decision(&v2, id)
    }

    /// Publie `end superseded` pour notre proposition perdante et libère la
    /// place pour une future proposition.
    #[cfg(feature = "local-inference")]
    async fn publish_superseded(&self, voice_room: &str, id: &str) {
        let now = chrono::Utc::now().timestamp_millis();
        let payload = crate::transcription::v2_end_payload(id, None, "superseded", now);
        if let Err(error) = self
            .core
            .envoyer_evenement(
                voice_room,
                crate::transcription::V2_MARKER_EVENT_TYPE,
                payload,
            )
            .await
        {
            log::warn!("[Sion][transcribe] end superseded non publié : {error}");
        }
        self.transcript_proposed.store(false, Ordering::Release);
        log::info!("[Sion][transcribe] proposition v2 perdante retirée ({id})");
    }

    /// Crée le salon de session puis publie le `link`. Le moteur n'est ouvert
    /// qu'après adoption locale du lien, donc jamais avant un salon chiffré.
    #[cfg(feature = "local-inference")]
    async fn create_linked_session(
        self: &Arc<Self>,
        voice_room: String,
        id: String,
        started_at: i64,
        generation: u64,
    ) {
        let (same_room, armed_now) = {
            let state = self.state.lock_or_recover();
            (
                state.room.as_deref() == Some(voice_room.as_str()) && state.transcription_armed,
                state.transcription_armed,
            )
        };
        let unlinked = self.v2_sessions.lock_or_recover().link().is_none();
        if self.generation.load(Ordering::Acquire) != generation
            || !same_room
            || !armed_now
            || !unlinked
        {
            return;
        }
        let room = match self
            .core
            .creer_salon_transcription(&voice_room, &id, started_at)
            .await
        {
            Ok(room) => room,
            Err(error) => {
                self.transcript_proposed.store(false, Ordering::Release);
                log::warn!("[Sion][transcribe] création du salon de session échouée : {error}");
                return;
            }
        };
        self.v2_created
            .lock_or_recover()
            .replace((id.clone(), room.clone()));
        let now = chrono::Utc::now().timestamp_millis();
        let payload = crate::transcription::v2_link_payload(&id, &room, &voice_room, now);
        if let Err(error) = self
            .core
            .envoyer_evenement(
                &voice_room,
                crate::transcription::V2_MARKER_EVENT_TYPE,
                payload,
            )
            .await
        {
            self.transcript_proposed.store(false, Ordering::Release);
            log::warn!("[Sion][transcribe] link v2 non publié : {error}");
            return;
        }
        let marker = crate::transcription::V2Marker {
            action: crate::transcription::V2Action::Link,
            id: id.clone(),
            room: Some(room.clone()),
            parent: Some(voice_room.clone()),
            ts: now,
            reason: None,
        };
        let change = self
            .v2_sessions
            .lock_or_recover()
            .absorb(&marker, (now, format!("$local-link-{id}")));
        if change == crate::transcription::V2Change::Linked {
            // Lien autoritaire posé par nous : ce salon peut recevoir des
            // segments, il ne sera plus abandonné comme un perdant.
            self.v2_created_linked.store(true, Ordering::Release);
        }
        log::info!("[Sion][transcribe] lien v2 publié : session {id} -> {room}");
        // Recalcul hors de cette pile asynchrone : `update` -> `propose` ->
        // élection -> `create` formerait sinon un cycle de type opaque.
        let service = self.clone();
        tokio::spawn(async move {
            let _ = service.update_transcription().await;
        });
    }

    fn update_transcription<'a>(
        self: &'a Arc<Self>,
    ) -> futures_util::future::BoxFuture<'a, Result<()>> {
        // An event loop can be aborted while ASR is starting. The owned task
        // finishes registration under the mutex so leave can always stop it.
        // Futur boxé : `update` <-> élection <-> création forment un cycle
        // autrement (types opaques des `async fn`).
        let service = self.clone();
        let inner = self.clone();
        let generation = self.generation.load(Ordering::Acquire);
        Box::pin(async move {
            service
                .runtime
                .spawn(async move { inner.update_transcription_inner(generation).await })
                .await?
        })
    }

    async fn update_transcription_inner(self: &Arc<Self>, _generation: u64) -> Result<()> {
        #[cfg(feature = "local-inference")]
        {
            let mut running = self.transcription.lock().await;
            if self.generation.load(Ordering::Acquire) != _generation {
                return Ok(());
            }
            let state = self.state.lock_or_recover().clone();
            let armed = state.transcription_armed && state.room.is_some();
            let linked = if armed {
                self.v2_sessions.lock_or_recover().link().cloned()
            } else {
                None
            };
            // Lien et adhésion affichés même quand le micro n'est pas armé :
            // c'est la bannière « Rejoindre / En attente » et l'heure de
            // jonction du lot 2.
            let lien_affiche = self.v2_sessions.lock_or_recover().link().cloned();
            let membre = match lien_affiche.as_ref() {
                Some(lien) => self.core.est_membre(&lien.room).await.unwrap_or(false),
                None => false,
            };
            self.change(|etat| {
                etat.transcript_link = lien_affiche.clone();
                etat.transcript_member = membre;
                if lien_affiche.is_none() {
                    etat.transcript_waiting = false;
                    etat.transcript_wait_retry = false;
                    etat.transcript_joined_at = None;
                }
            })
            .await;
            let legacy = if armed && linked.is_none() {
                self.transcript_sessions
                    .lock_or_recover()
                    .current()
                    .cloned()
            } else {
                None
            };
            // Destination figée : jamais le salon vocal pour une session v2.
            // Un lien dont nous ne sommes pas membre n'ouvre pas le moteur ;
            // l'auto-acceptation (lot 2) le rejoint puis recalcule.
            let origin = if let Some(link) = linked.as_ref() {
                if membre {
                    state.room.clone().map(|voice_room| crate::transcription::SegmentOrigin {
                        voice_room,
                        session_room: link.room.clone(),
                        session: link.id.clone(),
                    })
                } else {
                    // Armé mais pas encore membre : le clic Démarrer vaut
                    // consentement. Une seule demande par session, puis
                    // l'UI affiche « En attente » sans spammer ce log.
                    if let Some(voice_room) = state.room.as_deref() {
                        self.maybe_request_transcript_join(voice_room, &link.id);
                    }
                    None
                }
            } else {
                legacy.as_ref().and_then(|session| {
                    state.room.clone().map(|voice_room| {
                        crate::transcription::SegmentOrigin {
                            voice_room: voice_room.clone(),
                            session_room: voice_room,
                            session: session.id.clone(),
                        }
                    })
                })
            };
            let linked_room = origin
                .as_ref()
                .filter(|_| linked.is_some())
                .map(|origin| origin.session_room.as_str());
            let should_run =
                crate::transcription::engine_should_run(armed, linked_room, legacy.as_ref());
            // Un lien adopté remplace le legacy : le moteur doit repartir avec
            // la nouvelle destination, jamais continuer dans le salon vocal.
            if running
                .as_ref()
                .is_some_and(|(_, current)| origin.as_ref() != Some(current))
            {
                if let Some((previous, _)) = running.take() {
                    let _ = tokio::task::spawn_blocking(move || previous.stop()).await;
                    log::info!("[Sion][transcribe] moteur arrêté (destination changée)");
                }
            }
            if should_run {
                if running.is_none() {
                    let Some(origin) = origin.clone() else {
                        return Ok(());
                    };
                    let preferences = self.preferences.lock_or_recover().clone();
                    // Même résolution qu'`inference_status` : le choix
                    // explicite ne vaut que si son fichier existe encore et
                    // que le preset correspond ; sinon on retombe sur un
                    // modèle installé du preset. Aucun téléchargement caché.
                    let context = crate::model_storage::context(self.directory.clone(), |_, _| {});
                    let model = match crate::model_storage::asr_path(
                        &context,
                        &preferences,
                        &preferences.transcription_preset,
                    ) {
                        Some(model) => model,
                        None => {
                            // Même contrat que Tauri : un démarrage sans
                            // modèle désarme proprement, sinon chaque
                            // recompute réémettrait la même erreur.
                            self.disarm_transcription_failure().await;
                            log::warn!(
                                "[Sion][transcribe] aucun modèle installé pour le preset"
                            );
                            return Err(anyhow::anyhow!(t(
                                "gpui.ui.choose_a_transcription_model_in_audio_settings"
                            )));
                        }
                    };
                    let started = crate::transcription::Session::start(
                        self.core.clone(),
                        self.runtime.clone(),
                        self.events.clone(),
                        self.directory.clone(),
                        origin.session.clone(),
                        origin.voice_room.clone(),
                        origin.session_room.clone(),
                        model,
                        preferences.transcription_language,
                    )
                    .await;
                    let started = match started {
                        Ok(started) => started,
                        Err(error) => {
                            // Échec de démarrage : désarmer proprement pour
                            // que l'UI ne montre pas « en cours » et qu'aucun
                            // recompute ne relance en boucle.
                            self.disarm_transcription_failure().await;
                            log::warn!("[Sion][transcribe] démarrage du moteur échoué");
                            return Err(error);
                        }
                    };
                    // Le modèle peut charger pendant plusieurs secondes : le
                    // salon, la génération, le consentement ou la session ont
                    // pu changer. Ne jamais installer un moteur qui n'est plus
                    // justifié, ni ouvrir sa publication sous une autre session.
                    let (armed_now, room_now) = {
                        let state = self.state.lock_or_recover();
                        (state.transcription_armed, state.room.clone())
                    };
                    let session_now =
                        if let Some(link) = self.v2_sessions.lock_or_recover().link().cloned() {
                            Some(link.id)
                        } else {
                            self.transcript_sessions.lock_or_recover().current_id()
                        };
                    if !crate::transcription::start_is_current(
                        armed_now,
                        &origin.voice_room,
                        room_now.as_deref(),
                        &origin.session,
                        session_now.as_deref(),
                        _generation,
                        self.generation.load(Ordering::Acquire),
                    ) {
                        let _ = tokio::task::spawn_blocking(move || started.stop()).await;
                        log::info!("[Sion][transcribe] démarrage abandonné (état changé)");
                        return Ok(());
                    }
                    // Le tap a été créé fermé : réapplique mute/PTT courants
                    // avant d'ouvrir la publication, puis seulement installer
                    // le moteur. Un segment lu avant cette porte est jeté.
                    self.refresh_capture_gate();
                    started.allow_publication();
                    *running = Some((started, origin.clone()));
                    let mic = {
                        let state = self.state.lock_or_recover();
                        !state.muted && !state.deafened
                    };
                    log::info!("[Sion][transcribe] moteur démarré (micro={mic})");
                    self.change(|state| state.transcribing = true).await;
                }
            } else {
                if let Some((session, _)) = running.take() {
                    if tokio::task::spawn_blocking(move || session.stop())
                        .await
                        .is_ok()
                    {
                        log::info!("[Sion][transcribe] moteur arrêté");
                    }
                }
                self.change(|state| state.transcribing = false).await;
                // Un `start` de pair déjà actif : attendre son `link` plutôt
                // que d'ajouter une seconde proposition concurrente.
                let foreign_start = {
                    let created = self.v2_created.lock_or_recover().clone();
                    let now = chrono::Utc::now().timestamp_millis();
                    let mut v2 = self.v2_sessions.lock_or_recover();
                    v2.prune_stale_starts(now);
                    v2.has_foreign_start(created.as_ref().map(|(id, _)| id.as_str()))
                };
                if crate::transcription::should_propose(
                    armed,
                    legacy.as_ref(),
                    linked.is_some(),
                    distinct_remote_users(state.local_identity.as_deref(), &state.armed_peers),
                    self.transcript_proposed.load(Ordering::Acquire),
                    foreign_start,
                ) {
                    if let Some(room) = state.room.as_deref() {
                        // Une proposition ratée est déjà retentable : ne pas
                        // transformer un paquet d'armement en erreur d'UI.
                        self.propose_transcript_session(room, _generation).await?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn configure_processing(preferences: &Preferences) {
    sion_native_audio::configure(sion_native_audio::Settings {
        echo_cancellation: preferences.echo_cancellation,
        auto_gain_control: preferences.auto_gain_control,
        noise_suppression: preferences.noise_suppression,
        mix: preferences.noise_mix,
    });
    webrtc_sys::sion_audio::ffi::configure_capture_processing();
    // Une ligne lisible à chaque (re)configuration : RNNoise est bien utilisé
    // via `sion_native_audio::configure`, mais rien ne le montrait.
    log::info!(
        "[Sion][audio] traitement : annulation d'écho={} gain auto={} RNNoise={} mix={:.2}",
        preferences.echo_cancellation,
        preferences.auto_gain_control,
        preferences.noise_suppression,
        preferences.noise_mix
    );
}

/// Ignore placeholder ADM entries, find the saved device by its id then by
/// its name (`audio_device`), and keep the OS default when it is missing.
/// The flag tells that the device was found by its name under a new id.
fn choose_audio_device<T>(
    devices: impl Iterator<Item = T>,
    preferred: &str,
    preferred_name: &str,
    describe: impl Fn(&T) -> (&str, &str),
) -> Option<(T, bool)> {
    let mut devices: Vec<T> = devices
        .take(64)
        .filter(|device| {
            let (id, name) = describe(device);
            !id.trim().is_empty() || !name.trim().is_empty()
        })
        .collect();
    let found = crate::audio_device::find(&devices, preferred, preferred_name, &describe);
    match found {
        Some(crate::audio_device::Found::Name(index)) => log::info!(
            "[Sion][vocal] périphérique « {} » retrouvé par son nom (identifiant changé)",
            describe(&devices[index]).1
        ),
        None if !preferred.is_empty() && !devices.is_empty() => log::warn!(
            "[Sion][vocal] périphérique « {preferred_name} » introuvable, périphérique par défaut"
        ),
        _ => {}
    }
    let index = found.map_or(0, crate::audio_device::Found::index);
    let renamed = matches!(found, Some(crate::audio_device::Found::Name(_)));
    (index < devices.len()).then(|| (devices.swap_remove(index), renamed))
}

/// Applique le micro et la sortie choisis, sauf ceux déjà appliqués d'après
/// `previous`. Renvoie la sélection à mémoriser : les identifiants demandés,
/// remplacés par le nouvel identifiant d'un périphérique retrouvé par son nom
/// (l'interface l'enregistre ensuite, sans nouveau changement d'ADM).
fn configure_devices(
    audio: &PlatformAudio,
    preferences: &Preferences,
    previous: Option<&[String; 2]>,
) -> Result<[String; 2]> {
    let mut selection = [
        preferences.input_device.clone(),
        preferences.output_device.clone(),
    ];
    if previous.is_none_or(|old| old[0] != preferences.input_device) {
        let (input, renamed) = choose_audio_device(
            audio.recording_devices(),
            &preferences.input_device,
            &preferences.input_device_name,
            |d| (d.id.as_str(), &d.name),
        )
        .context(t(
            "gpui.ui.no_microphone_available_waiting_for_audio_devices",
        ))?;
        audio
            .switch_recording_device(&input.id)
            .map_err(|e| anyhow::anyhow!(e.to_string()))
            .with_context(|| {
                crate::i18n::args("gpui.deviceMicrophone", &[("name", input.name.to_owned())])
            })?;
        if renamed {
            selection[0] = input.id.as_str().to_owned();
        }
    }
    if previous.is_none_or(|old| old[1] != preferences.output_device) {
        let (output, renamed) = choose_audio_device(
            audio.playout_devices(),
            &preferences.output_device,
            &preferences.output_device_name,
            |d| (d.id.as_str(), &d.name),
        )
        .context(t(
            "gpui.ui.no_audio_output_available_waiting_for_audio_devices",
        ))?;
        audio
            .switch_playout_device(&output.id)
            .map_err(|e| anyhow::anyhow!(e.to_string()))
            .with_context(|| {
                crate::i18n::args("gpui.deviceOutput", &[("name", output.name.to_owned())])
            })?;
        if renamed {
            selection[1] = output.id.as_str().to_owned();
        }
    }
    Ok(selection)
}

/// Micros et sorties tels que les réglages les listent (`VoiceEvent::Devices`).
fn audio_device_list(audio: &PlatformAudio) -> Value {
    let inputs: Vec<_> = audio
        .recording_devices()
        .take(64)
        .filter(|device| !device.name.is_empty())
        .map(|device| json!({ "id": device.id.as_str(), "name": device.name }))
        .collect();
    let outputs: Vec<_> = audio
        .playout_devices()
        .take(64)
        .filter(|device| !device.name.is_empty())
        .map(|device| json!({ "id": device.id.as_str(), "name": device.name }))
        .collect();
    json!({ "input": inputs, "output": outputs })
}

/// Prépare l'ADM et les périphériques pour une jonction, sans démarrer la
/// capture.
///
/// WebRTC n'initialise le moteur vocal qu'à la première PeerConnection
/// (`ConnectionContext::AddRefMediaEngine`) : `adm_helpers::Init` y appelle
/// `SetRecordingDevice(0)`, que l'ADM PulseAudio refuse (-1) tant que
/// `_recIsInitialized` est vrai. Démarrer le micro avant `Room::connect`
/// produisait donc « Unable to set recording device » et remettait la
/// sélection sur le périphérique par défaut. On choisit les périphériques ici
/// (l'énumération ADM fonctionne sans capture), puis `activate_audio` reprend
/// la main après la création de la PeerConnection.
fn prepare_audio(preferences: &Preferences) -> Result<PlatformAudio> {
    let audio = ouvrir_audio()?;
    // Une capture résiduelle (compteur des réglages, tentative précédente)
    // ferait échouer la reprise de l'ADM par le moteur vocal.
    if audio.is_recording_initialized() {
        audio
            .stop_recording()
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    }
    // Enumeration can be empty or expose provisional GUIDs until ADM wakes.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match configure_devices(&audio, preferences, None) {
            Ok(_) => return Ok(audio),
            Err(error) if std::time::Instant::now() >= deadline => {
                return Err(error.context(t(
                    "gpui.ui.voice_connection_audio_devices_unavailable_after_initialization",
                )));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// Réapplique les périphériques choisis une fois la première PeerConnection
/// créée (le moteur vocal vient de remettre les périphériques par défaut via
/// `adm_helpers::Init`), puis démarre la capture avant la publication du micro.
/// Renvoie aussi la sélection appliquée (`configure_devices`).
fn activate_audio(
    audio: PlatformAudio,
    preferences: &Preferences,
) -> Result<(PlatformAudio, [String; 2])> {
    let selection = configure_devices(&audio, preferences, None)?;
    audio
        .start_recording()
        .map_err(|e| anyhow::anyhow!(e.to_string()))
        .context(t("gpui.ui.starting_the_microphone"))?;
    Ok((audio, selection))
}

fn initialize_audio(preferences: &Preferences) -> Result<PlatformAudio> {
    let audio = ouvrir_audio()?;
    // Enumeration can be empty or expose provisional GUIDs until ADM wakes.
    // A failed first start is recoverable; it must not abort joining the room.
    let _ = audio.start_recording();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let result = configure_devices(&audio, preferences, None).and_then(|_| {
            audio
                .start_recording()
                .map_err(|e| anyhow::anyhow!(e.to_string()))
                .context(t("gpui.ui.starting_the_microphone"))
        });
        match result {
            Ok(()) => return Ok(audio),
            Err(error) if std::time::Instant::now() >= deadline => {
                return Err(error.context(t(
                    "gpui.ui.voice_connection_audio_devices_unavailable_after_initialization",
                )));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

/// Sonde du portail ScreenCast sans session Matrix ni publication : crée un
/// `DesktopCapturer` écran, démarre la capture et rapporte, pendant `timeout`,
/// les jalons `[webrtc]` atteints, les images reçues et les erreurs
/// temporaires/permanentes. Sert à prouver si la requête portail part, si le
/// sélecteur répond, et ce que change la boucle GLib privée
/// (`SION_CAPTURE_NO_GLIB_LOOP=1` pour la désactiver côté libwebrtc).
///
/// `SION_PORTAL_PROBE_THREADS=1` reproduit le découpage de l'application :
/// capturer créé sur un fil de blocage Tokio, puis `start_capture` et
/// `capture_frame` sur un fil de capture dédié.
/// `SION_PORTAL_NO_GLIB_LOOP=1` coupe la boucle du contexte global (correctif)
/// et `SION_PORTAL_PROBE_LOG=1` installe le journal GPUI pour voir les lignes
/// `[webrtc]`.
///
/// Le sélecteur KDE peut s'ouvrir sur l'écran de l'utilisateur : le
/// `DesktopCapturer` est détruit avant de rendre la main, ce qui ferme la
/// session portail et le dialogue.
#[cfg(all(debug_assertions, feature = "native-voice", target_os = "linux"))]
pub fn check_portal_screencast(timeout: Duration) -> Result<Value> {
    use livekit::webrtc::desktop_capturer::{
        DesktopCaptureSourceType, DesktopCapturerOptions,
    };
    use std::sync::Mutex;

    #[derive(Default)]
    struct Etat {
        images: u64,
        temporaires: u64,
        permanentes: u64,
        premiere_image: bool,
        premiere_taille: Option<(i32, i32)>,
    }

    // Le capturer naît, démarre et produit ses images sur un seul fil : c'est
    // la contrainte de libwebrtc, et le fil d'appel doit rester le même.
    fn sonde_capture(
        mut capturer: DesktopCapturer,
        source: CaptureSource,
        debut: std::time::Instant,
        timeout: Duration,
    ) -> Value {
        let etat = Arc::new(Mutex::new(Etat::default()));
        let etat_callback = Arc::clone(&etat);
        capturer.start_capture(Some(source), move |result| {
            let Ok(mut etat) = etat_callback.lock() else {
                return;
            };
            match result {
                Ok(frame) => {
                    etat.images += 1;
                    etat.premiere_image = true;
                    etat
                        .premiere_taille
                        .get_or_insert((frame.width(), frame.height()));
                }
                Err(CaptureError::Temporary) => etat.temporaires += 1,
                Err(CaptureError::Permanent) => etat.permanentes += 1,
            }
        });
        let mut demandes = 0u64;
        let deadline = debut + timeout;
        loop {
            capturer.capture_frame();
            demandes += 1;
            {
                let Ok(etat) = etat.lock() else { break };
                if etat.premiere_image || etat.permanentes > 0 {
                    break;
                }
            }
            if std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let etat = match etat.lock() {
            Ok(etat) => json!({
                "images": etat.images,
                "temporaires": etat.temporaires,
                "permanentes": etat.permanentes,
                "premiere_image": etat.premiere_image,
                "premiere_taille": etat.premiere_taille,
            }),
            Err(_) => json!({"erreur": "état de sonde empoisonné"}),
        };
        let jalons = crate::webrtc_log::observed_portal_milestones();
        let demande_sources = jalons
            .iter()
            .any(|message| message.contains("Requesting sources from the screen cast session"));
        let reponse_sources = jalons
            .iter()
            .any(|message| message.contains("Received sources signal from session"));
        let start_demande = jalons
            .iter()
            .any(|message| message.contains("Starting the portal session"));
        // Détruire le capturer ferme la session portail : le dialogue KDE
        // encore ouvert doit disparaître sans intervention.
        drop(capturer);
        json!({
            "demandes_capture": demandes,
            "etat": etat,
            "jalons": jalons,
            "demande_sources": demande_sources,
            "reponse_sources": reponse_sources,
            "demande_start": start_demande,
        })
    }

    let debut = std::time::Instant::now();
    // La boucle du contexte global est le correctif testé : on permet de la
    // couper (`SION_PORTAL_NO_GLIB_LOOP=1`) pour montrer où la séquence
    // s'arrêtait sans elle.
    let boucle_globale = std::env::var_os("SION_PORTAL_NO_GLIB_LOOP").is_none();
    if boucle_globale {
        crate::portal_glib::ensure();
    }
    let threaded = std::env::var_os("SION_PORTAL_PROBE_THREADS").is_some();
    let creer = || -> Result<(DesktopCapturer, Vec<CaptureSource>), String> {
        let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
        options.set_include_cursor(true);
        let capturer = DesktopCapturer::new(options)
            .ok_or_else(|| "capturer écran indisponible".to_string())?;
        let sources = capturer.get_source_list();
        Ok((capturer, sources))
    };
    let (capturer, sources) = if threaded {
        // Même découpage que l'application : `prepare_share_capture` tourne
        // dans un fil de blocage Tokio, le fil de capture est un fil std.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|error| anyhow::anyhow!("runtime Tokio de sonde: {error}"))?;
        runtime
            .block_on(async { tokio::task::spawn_blocking(creer).await })
            .map_err(|error| anyhow::anyhow!("fil de création: {error}"))?
            .map_err(anyhow::Error::msg)?
    } else {
        creer().map_err(anyhow::Error::msg)?
    };
    let detail_sources: Vec<Value> = sources
        .iter()
        .map(|source| {
            json!({
                "id": source.id(),
                "title": source.title(),
                "display_id": source.display_id(),
            })
        })
        .collect();
    let source = sources
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("aucune source écran énumérée"))?;
    let mut rapport = if threaded {
        std::thread::spawn(move || sonde_capture(capturer, source, debut, timeout))
            .join()
            .map_err(|_| anyhow::anyhow!("fil de capture paniqué"))?
    } else {
        sonde_capture(capturer, source, debut, timeout)
    };
    if let Some(object) = rapport.as_object_mut() {
        object.insert(
            "boucle_glib_desactivee".into(),
            json!(std::env::var_os("SION_CAPTURE_NO_GLIB_LOOP").is_some()),
        );
        object.insert("boucle_glib_globale".into(), json!(boucle_globale));
        object.insert("fils_application".into(), json!(threaded));
        object.insert("sources".into(), json!(detail_sources));
        object.insert("duree_ms".into(), json!(debut.elapsed().as_millis() as u64));
    }
    Ok(rapport)
}

/// Local diagnostic only: no Matrix session, audio file or outgoing track.
#[cfg(debug_assertions)]
pub fn diagnose_audio(preferences: &Preferences) -> Result<Value> {
    sion_native_audio::set_device_capture_allowed(false);
    configure_processing(preferences);
    let audio = initialize_audio(preferences)?;
    let input_count = audio.recording_devices().take(64).count();
    let output_count = audio.playout_devices().take(64).count();
    audio
        .stop_recording()
        .map_err(|e| anyhow::anyhow!(e.to_string()))?;
    Ok(
        json!({"microphone_started_and_stopped":true,"inputs":input_count,"outputs":output_count,"capture_allowed":sion_native_audio::device_capture_allowed()}),
    )
}

struct ShareSetup {
    capturer: DesktopCapturer,
    source: CaptureSource,
    video: NativeVideoSource,
    /// Après le capturer (ordre de destruction des champs) : rend la mémoire
    /// graphique que libwebrtc laisse à la fin d'un partage Wayland.
    egl: crate::capture_egl::Garde,
}

/// Prépare la capture hors verrou : `DesktopCapturer::new` et
/// `get_source_list` peuvent bloquer sur le portail Wayland (sélection
/// d'écran jusqu'à 60 s).
fn prepare_share_capture(
    config: ScreenShareConfig,
    include_cursor: bool,
    source_index: u32,
) -> Result<ShareSetup, String> {
    use livekit::webrtc::{
        desktop_capturer::{DesktopCaptureSourceType, DesktopCapturerOptions},
        video_source::VideoResolution,
    };
    let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
    options.set_include_cursor(include_cursor);
    // Avant le capturer : sa libération attend la fin de celle d'un partage
    // précédent, et il survit au capturer.
    let egl = crate::capture_egl::Garde::new();
    let capturer = DesktopCapturer::new(options)
        .ok_or_else(|| t("gpui.ui.screen_capture_unavailable").to_string())?;
    log::info!("[Sion][partage] capturer créé, énumération des sources");
    let sources = capturer.get_source_list();
    log::info!("[Sion][partage] {} source(s) énumérée(s)", sources.len());
    for listed in &sources {
        log::info!(
            "[Sion][partage] source écran candidate {} (\"{}\", display_id={})",
            listed.id(),
            listed.title(),
            listed.display_id()
        );
    }
    // Tauri ne propose le choix de l'écran que sur Windows ; ailleurs le
    // portail (Linux) ou le picker système (macOS) décide, et l'index
    // mémorisé est ignoré.
    let chosen = choose_share_source(sources.len(), source_index, std::env::consts::OS);
    let source = sources
        .into_iter()
        .nth(chosen)
        .ok_or_else(|| t("gpui.ui.no_capture_source_available").to_string())?;
    log::info!(
        "[Sion][partage] source retenue {} (\"{}\") — index {chosen}",
        source.id(),
        source.title()
    );
    // Sous Windows, l'overlay des curseurs des spectateurs se place sur ce
    // moniteur (`moniteur_par_index`) ; sans lui, il couvre tout le bureau
    // virtuel et, avec deux écrans, les pointeurs tombent à côté. Même
    // identifiant que Tauri (`voice_engine.rs`), annoncé avant l'ouverture
    // de l'overlay, qui suit la première image.
    #[cfg(all(feature = "native-voice", not(target_os = "android")))]
    crate::cursor_overlay::cursor_overlay_set_shared_screen(Some(source.id()));
    let video = NativeVideoSource::new(
        VideoResolution {
            width: config.max_width,
            height: config.max_height,
        },
        true,
    );
    Ok(ShareSetup {
        capturer,
        source,
        video,
        egl,
    })
}

/// Boucle de capture sur horloge fixe : la prochaine échéance est
/// `précédente + période`, jamais `maintenant + période`, donc pas de dérive.
/// En retard, les échéances manquées sont sautées (aucune rafale).
#[allow(clippy::too_many_arguments)]
fn run_local_share_capture(
    mut capturer: DesktopCapturer,
    egl: crate::capture_egl::Garde,
    source: CaptureSource,
    video: NativeVideoSource,
    stop: Arc<AtomicBool>,
    limits: Arc<ShareLimits>,
    service: Weak<VoiceService>,
    id: uuid::Uuid,
) {
    use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
    let demarrage = std::time::Instant::now();
    // Fil dédié : sa priorité ne touche rien d'autre ; la classe GPU du
    // processus revient à la fin du partage, quand la garde tombe.
    let _priorite = crate::share_priority::pendant_le_partage();
    // Temps de conversion et d'envoi d'une image, dans le rappel : le reste
    // de `capture_frame` est l'attente de la capture elle-même (copie depuis
    // la carte graphique sous Windows).
    let conversion_ns = Arc::new(AtomicU64::new(0));
    let conversion_callback = Arc::clone(&conversion_ns);
    // Le sélecteur a jusqu'à 120 s pour répondre. La piste de partage n'est
    // publiée qu'à la première image (voir `publish_share_after_first_frame`) :
    // un portail muet ne montre donc jamais de partage fantôme chez les pairs.
    // Au-delà du délai, ou sur erreur permanente, la capture s'arrête et l'UI
    // reçoit un message localisé. Sans ce délai, un portail muet produirait
    // des erreurs temporaires à l'infini et la capture resterait en attente
    // sans jamais rien envoyer.
    const DELAI_PREMIERE_IMAGE: Duration = Duration::from_secs(120);
    let poussees = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let poussees_callback = Arc::clone(&poussees);
    let stop_callback = Arc::clone(&stop);
    let limits_callback = Arc::clone(&limits);
    let mut premiere_image = false;
    let mut geometrie_annoncee: Option<(i32, i32, i32, i32)> = None;
    let mut erreurs_temporaires = 0u64;
    capturer.start_capture(Some(source), move |result| {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let sans_reponse = matches!(result, Err(CaptureError::Temporary))
                && !premiere_image
                && demarrage.elapsed() >= DELAI_PREMIERE_IMAGE;
            let frame = match result {
                Ok(frame) => frame,
                Err(CaptureError::Temporary) if !sans_reponse => {
                    erreurs_temporaires += 1;
                    if erreurs_temporaires == 1 || erreurs_temporaires % 150 == 0 {
                        log::info!(
                            "[Sion][partage] capture écran en attente de première image ({} erreurs temporaires)",
                            erreurs_temporaires
                        );
                    }
                    return;
                }
                Err(_) => {
                    stop_callback.store(true, Ordering::Release);
                    if let Some(service) = service.upgrade() {
                        if sans_reponse {
                            log::warn!(
                                "[Sion][partage] aucune image en {} s : le sélecteur d'écran n'a jamais répondu — arrêt",
                                DELAI_PREMIERE_IMAGE.as_secs()
                            );
                            service.dispatch(VoiceCommand::ShareTimedOut(id));
                        } else {
                            log::warn!("[Sion][partage] capture écran en erreur permanente — arrêt");
                            service.dispatch(VoiceCommand::ShareFailed(id));
                        }
                    }
                    return;
                }
            };
            let premiere = !premiere_image;
            premiere_image = true;
            if premiere {
                // Publication différée : le sélecteur vient de répondre, la
                // piste vidéo peut être publiée sur cette première image.
                if let Some(service) = service.upgrade() {
                    service.dispatch(VoiceCommand::ShareFirstFrame(id));
                }
            }
            // Géométrie de l'écran réellement partagé : sur Wayland, c'est le
            // portail qui choisit l'écran, et l'overlay des curseurs doit se
            // placer sur le même (même règle que `run_share_capture` Tauri).
            #[cfg(all(feature = "native-voice", not(target_os = "android")))]
            {
                let geometrie = (frame.left(), frame.top(), frame.width(), frame.height());
                if geometrie_annoncee != Some(geometrie) {
                    geometrie_annoncee = Some(geometrie);
                    crate::cursor_overlay::cursor_overlay_set_shared_geometry(Some(
                        crate::cursor_overlay::GeometrieEcran {
                            x: geometrie.0,
                            y: geometrie.1,
                            largeur: geometrie.2,
                            hauteur: geometrie.3,
                        },
                    ));
                }
            }
            let (width, height) = (frame.width().max(0) as u32, frame.height().max(0) as u32);
            if width < 2 || height < 2 || width > 16384 || height > 16384 {
                return;
            }
            let debut_conversion = std::time::Instant::now();
            let stride = frame.stride() as usize;
            if stride < width as usize * 4 || frame.data().len() < stride * height as usize {
                return;
            }
            let mut buffer = I420Buffer::new(width, height);
            let (sy, su, sv) = buffer.strides();
            let (y, u, v) = buffer.data_mut();
            livekit::webrtc::native::yuv_helper::argb_to_i420(
                frame.data(),
                stride as u32,
                y,
                sy,
                u,
                su,
                v,
                sv,
                width as i32,
                height as i32,
            );
            let (fitted_width, fitted_height) =
                fit_screenshare_dimensions(width, height, limits_callback.config());
            if fitted_width != width || fitted_height != height {
                buffer = buffer.scale(fitted_width as i32, fitted_height as i32);
            }
            video.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
            conversion_callback.fetch_add(
                debut_conversion.elapsed().as_nanos() as u64,
                Ordering::Relaxed,
            );
            poussees_callback.fetch_add(1, Ordering::Relaxed);
        }));
        if result.is_err() {
            stop_callback.store(true, Ordering::Release);
        }
    });
    // Première image immédiate : l'échéance initiale est une période en arrière.
    let mut periode = Duration::from_millis(1000 / u64::from(limits.framerate.load(Ordering::Acquire).max(1)));
    let mut echeance = std::time::Instant::now()
        .checked_sub(periode)
        .unwrap_or_else(std::time::Instant::now);
    let mut fenetre = std::time::Instant::now();
    let mut demandees = 0u64;
    let mut poussees_fenetre = 0u64;
    let mut capture_fenetre = Duration::ZERO;
    let mut conversion_fenetre = 0u64;
    while !stop.load(Ordering::Acquire) {
        // « Appliquer » peut changer la cadence en cours de partage : la
        // période est relue à chaque tour, sans interrompre la capture.
        let cadence = limits.framerate.load(Ordering::Acquire).max(1);
        periode = Duration::from_millis(1000 / u64::from(cadence));
        echeance = prochaine_echeance(echeance, periode, std::time::Instant::now());
        let attente = echeance.saturating_duration_since(std::time::Instant::now());
        if !attente.is_zero() {
            std::thread::sleep(attente);
        }
        if stop.load(Ordering::Acquire) {
            break;
        }
        let debut_capture = std::time::Instant::now();
        capturer.capture_frame();
        capture_fenetre += debut_capture.elapsed();
        demandees += 1;
        let ecoule = fenetre.elapsed();
        if ecoule >= Duration::from_secs(10) {
            let total = poussees.load(Ordering::Relaxed);
            let conversion = conversion_ns.load(Ordering::Relaxed);
            let secondes = ecoule.as_secs_f64().max(0.001);
            let images = total - poussees_fenetre;
            log::info!(
                "[Sion][partage] cadence demandée={:.1}/s obtenue={:.1}/s ({} images poussées) ; capture {:.1} ms/image dont conversion {:.1} ms",
                demandees as f64 / secondes,
                images as f64 / secondes,
                total,
                capture_fenetre.as_secs_f64() * 1000. / demandees.max(1) as f64,
                (conversion - conversion_fenetre) as f64 / 1e6 / images.max(1) as f64,
            );
            fenetre = std::time::Instant::now();
            demandees = 0;
            poussees_fenetre = total;
            capture_fenetre = Duration::ZERO;
            conversion_fenetre = conversion;
        }
    }
    log::info!("[Sion][partage] capture terminée");
    // Le capturer d'abord (libwebrtc arrête PipeWire et détruit son contexte
    // GL), puis l'affichage EGL qu'il laisse initialisé.
    drop(capturer);
    drop(egl);
}

/// Index de la source écran à capturer. Tauri ne laisse choisir l'écran que
/// sur Windows (identifiant `screen:N:0`) ; sous Linux le portail ScreenCast
/// choisit lui-même et sous macOS le picker système aussi : l'index mémorisé
/// n'y a aucun sens, la première source énumérée reste la bonne réponse.
fn choose_share_source(sources: usize, saved: u32, platform: &str) -> usize {
    if platform != "windows" || sources == 0 {
        return 0;
    }
    let saved = saved as usize;
    if saved < sources { saved } else { 0 }
}

/// Échéance suivante d'une horloge à période fixe. Si la boucle est en retard,
/// les échéances dépassées sont sautées en une fois : une seule image est
/// demandée, jamais une rafale de rattrapage.
fn prochaine_echeance(
    precedente: std::time::Instant,
    periode: Duration,
    maintenant: std::time::Instant,
) -> std::time::Instant {
    if periode.is_zero() {
        return maintenant;
    }
    let mut echeance = precedente + periode;
    if echeance <= maintenant {
        let retard = maintenant.duration_since(echeance).as_nanos();
        let sauts = u32::try_from(retard / periode.as_nanos())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        echeance += periode.saturating_mul(sauts);
    }
    echeance
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShareIntent {
    Start,
    Stop,
    Cancel,
}

/// Priorité d'un clic sur « partager » : un partage publié s'arrête, sinon un
/// démarrage en cours s'annule, sinon on démarre. Un démarrage qui vient de
/// publier (capture présente, état encore « démarrage ») est donc arrêté par
/// un second clic, jamais laissé orphelin.
fn share_intent(starting: bool, has_capture: bool) -> ShareIntent {
    if has_capture {
        ShareIntent::Stop
    } else if starting {
        ShareIntent::Cancel
    } else {
        ShareIntent::Start
    }
}

/// Réglages lus au moment de publier la piste de partage. Le curseur fait
/// toujours partie du flux, comme Tauri : `layout.share_cursor` ne pilote plus
/// que l'envoi de MA position quand je regarde un partage, jamais la capture.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PartageCapturePrefs {
    quality_mode: String,
    resolution: u32,
    framerate: u32,
    codec: String,
    with_audio: bool,
    include_cursor: bool,
    /// Écran choisi (Windows seulement). Changer d'écran exige une nouvelle
    /// capture : c'est le seul réglage qui relance le partage.
    source_index: u32,
}

fn partage_capture_prefs(preferences: &Preferences) -> PartageCapturePrefs {
    PartageCapturePrefs {
        quality_mode: preferences.share_quality_mode.clone(),
        resolution: preferences.share_resolution,
        framerate: preferences.share_framerate,
        codec: preferences.share_codec.clone(),
        with_audio: preferences.share_system_audio,
        include_cursor: true,
        source_index: preferences.share_source_index,
    }
}

/// Plafonds vivants d'une capture en cours. Le fil de capture relit ces
/// valeurs à chaque image et à chaque tour de boucle : « Appliquer » change la
/// définition et la cadence sans rouvrir de sélecteur et sans rejouer le
/// portail Wayland (Tauri, lui, arrête et relance le partage).
#[derive(Debug)]
struct ShareLimits {
    max_width: AtomicU32,
    max_height: AtomicU32,
    framerate: AtomicU32,
    max_bitrate: AtomicU64,
}

impl ShareLimits {
    fn new(config: ScreenShareConfig) -> Arc<Self> {
        let limits = Self {
            max_width: AtomicU32::new(config.max_width),
            max_height: AtomicU32::new(config.max_height),
            framerate: AtomicU32::new(config.framerate),
            max_bitrate: AtomicU64::new(config.max_bitrate),
        };
        Arc::new(limits)
    }

    fn update(&self, config: ScreenShareConfig) {
        self.max_width.store(config.max_width, Ordering::Release);
        self.max_height.store(config.max_height, Ordering::Release);
        self.framerate.store(config.framerate, Ordering::Release);
        self.max_bitrate.store(config.max_bitrate, Ordering::Release);
    }

    fn config(&self) -> ScreenShareConfig {
        ScreenShareConfig {
            max_width: self.max_width.load(Ordering::Acquire),
            max_height: self.max_height.load(Ordering::Acquire),
            framerate: self.framerate.load(Ordering::Acquire),
            max_bitrate: self.max_bitrate.load(Ordering::Acquire),
        }
    }
}

/// Ce qu'un « Appliquer » doit refaire à la capture en cours : rien, seulement
/// les réglages vivants (son du partage), ou la piste vidéo (qualité, codec,
/// résolution, cadence). Fonction pure, testée sans LiveKit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShareApply {
    Nothing,
    Live,
    Republish,
    /// Nouvel écran : la source change, il faut une nouvelle capture (Tauri
    /// arrête puis relance le partage dans ce cas).
    Restart,
}

/// Décide de l'effet d'« Appliquer ». Une résolution ou une cadence qui se
/// résolvent sur le même profil qu'avant (auto → 1440p/30, ou deux modes qui
/// donnent le même plafond) ne republient pas : seule la piste réellement
/// configurée compte.
fn share_apply_decision(applied: &PartageCapturePrefs, next: &PartageCapturePrefs) -> ShareApply {
    if applied.source_index != next.source_index {
        return ShareApply::Restart;
    }
    let publie = screenshare_config_for(&applied.quality_mode, applied.resolution, applied.framerate);
    let demande = screenshare_config_for(&next.quality_mode, next.resolution, next.framerate);
    let publication = publie != demande
        || resolve_share_codec(&applied.codec, false) != resolve_share_codec(&next.codec, false);
    if publication {
        ShareApply::Republish
    } else if applied.with_audio != next.with_audio {
        ShareApply::Live
    } else {
        ShareApply::Nothing
    }
}

/// Fin d'un partage, quel qu'en soit le chemin (arrêt demandé, abandon du
/// démarrage, échec du fil de capture) : plus de partage en cours, donc plus de
/// badge « Sans son » — Tauri l'éteint avec la piste audio qui disparaît. Un
/// seul endroit décide, pour qu'aucune des sorties n'oublie le badge.
fn close_share(state: &mut VoiceSnapshot) {
    state.sharing = false;
    state.share_starting = false;
    state.share_audio_missing = false;
}

/// L'overlay des curseurs des spectateurs n'est visible que si le réglage est
/// actif ET qu'un partage tourne : jamais de fenêtre permanente.
fn overlay_visible(enabled: bool, sharing: bool) -> bool {
    enabled && sharing
}

/// Applique un paquet `sion-afk` à la liste des identités AFK. Retourne vrai
/// si la liste a changé (l'appelant n'émet alors qu'un état modifié).
fn appliquer_afk(afk: &mut Vec<String>, identity: &str, deafened: bool) -> bool {
    let present = afk.iter().any(|id| id == identity);
    match (deafened, present) {
        (true, false) => {
            afk.push(identity.to_owned());
            true
        }
        (false, true) => {
            afk.retain(|id| id != identity);
            true
        }
        _ => false,
    }
}

/// L'AFK coupe le SON : les pistes audio ne sont plus reçues (voix comme son
/// du partage), la vidéo continue. Jamais l'inverse.
fn abonner_audio_apres_afk(deafened: bool) -> bool {
    !deafened
}

/// Traduit les préférences en plafonds de capture. `auto` reproduit le front
/// Tauri (`useAppStore.ts` ~255) : plafond 1440p/30, la définition native
/// restant conservée en dessous par `fit_screenshare_dimensions`.
fn screenshare_config_for(
    mode: &str,
    resolution: u32,
    framerate: u32,
) -> Result<ScreenShareConfig, String> {
    if mode != "custom" {
        return screenshare_config("1440p", 30);
    }
    let resolution = match resolution {
        720 => "720p",
        1440 => "1440p",
        _ => "1080p",
    };
    // Le menu Tauri ne propose que 5/15/30/60 : un profil édité à la main est
    // ramené à la valeur la plus proche au lieu de faire échouer le partage.
    let framerate = match framerate {
        5 | 15 | 30 | 60 => framerate,
        fps if fps < 10 => 5,
        fps if fps < 22 => 15,
        fps if fps < 45 => 30,
        _ => 60,
    };
    screenshare_config(resolution, framerate)
}

fn video_key(identity: &str, source: TrackSource) -> String {
    if source == TrackSource::Camera {
        format!("camera:{identity}")
    } else {
        identity.into()
    }
}

/// Identité LiveKit (`@user:serveur` ou `@user:serveur:APPAREIL`) ramenée au
/// user id Matrix, comme `matrixUserIdOf` côté Tauri. Toute autre chaîne est
/// rendue telle quelle.
pub(crate) fn matrix_user_id_of(identity: &str) -> &str {
    let Some(rest) = identity.strip_prefix('@') else {
        return identity;
    };
    let Some((local, tail)) = rest.split_once(':') else {
        return identity;
    };
    if local.is_empty() {
        return identity;
    }
    match tail.split_once(':') {
        Some((server, _)) if !server.is_empty() => {
            &identity[..1 + local.len() + 1 + server.len()]
        }
        _ => identity,
    }
}

/// Vrai si le nom est lui-même un identifiant Matrix : un pseudo de ce genre
/// vient d'un repli et ne doit jamais masquer un vrai nom.
fn looks_like_matrix_id(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('@') else {
        return false;
    };
    let Some((local, tail)) = rest.split_once(':') else {
        return false;
    };
    if local.is_empty() || tail.is_empty() {
        return false;
    }
    match tail.split_once(':') {
        Some((server, device)) => !server.is_empty() && !device.is_empty(),
        None => true,
    }
}

/// Résolution du pseudo, dans l'ordre du client Tauri : nom du salon, nom
/// LiveKit, puis partie locale du user id Matrix.
fn resolve_display_name(
    names: &HashMap<String, String>,
    identity: &str,
    livekit_name: &str,
) -> String {
    let user_id = matrix_user_id_of(identity);
    if let Some(name) = names.get(user_id) {
        let name = name.trim();
        if !name.is_empty() && !looks_like_matrix_id(name) {
            return name.to_owned();
        }
    }
    let livekit_name = livekit_name.trim();
    if !livekit_name.is_empty() && !looks_like_matrix_id(livekit_name) {
        return livekit_name.to_owned();
    }
    let localpart = user_id
        .split(':')
        .next()
        .unwrap_or_default()
        .trim_start_matches('@');
    if localpart.is_empty() {
        identity.to_owned()
    } else {
        localpart.to_owned()
    }
}

/// Ouvre le moteur audio de la plateforme. S'il ne s'ouvre pas, c'est que le
/// service audio du système refuse la connexion (PipeWire saturé chez un
/// membre, 20/12 : « Failed to initialize platform audio » toutes les 5 s).
/// Le message dit quoi faire sans donner de commande, et le refus est
/// définitif : la reprise ne réessaie pas en boucle.
fn ouvrir_audio() -> Result<PlatformAudio> {
    PlatformAudio::new().map_err(|error| {
        log::warn!("[Sion][vocal] moteur audio indisponible : {error}");
        anyhow::Error::new(EchecConnexion {
            message: t("gpui.voiceAudioServerUnavailable").to_owned(),
            definitif: true,
        })
    })
}

/// Refus qu'une reprise ne lèvera pas : jeton refusé, service audio absent…
fn echec_connexion_definitif(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<EchecConnexion>()
        .is_some_and(|echec| echec.definitif)
        || echec_definitif(&format!("{error:#}"))
}

/// Silence du micro au-delà duquel le moteur audio est tenu pour coupé.
const SILENCE_CAPTURE: Duration = Duration::from_secs(8);
/// Pauses entre reconstructions du moteur audio, en secondes. Après la
/// dernière, on attend que le micro livre de nouveau des trames.
const PAUSES_RECONSTRUCTION_S: [u64; 5] = [10, 30, 60, 120, 300];

/// Garde du micro en plein appel. Le serveur audio peut couper la connexion
/// du moteur audio (PipeWire saturé chez un membre, 19/12) : plus aucune
/// trame, ni micro ni son de l'appel, jusqu'à quitter l'appel. Après des trames
/// reçues, un silence de `SILENCE_CAPTURE` demande une reconstruction, puis
/// d'autres de plus en plus espacées. Micro coupé, WebRTC ne mesure plus rien :
/// ce silence-là est normal (`micro_coupe`).
struct GardeCapture {
    derniere_trame: Instant,
    trames_vues: bool,
    essais: usize,
    prochain_essai: Option<Instant>,
}

impl GardeCapture {
    fn new(maintenant: Instant) -> Self {
        Self {
            derniere_trame: maintenant,
            trames_vues: false,
            essais: 0,
            prochain_essai: None,
        }
    }

    fn trame(&mut self, maintenant: Instant) {
        self.derniere_trame = maintenant;
        self.trames_vues = true;
        self.essais = 0;
        self.prochain_essai = None;
    }

    /// Le compte du silence repart de zéro quand le micro est rouvert.
    fn micro_coupe(&mut self, maintenant: Instant) {
        self.derniere_trame = maintenant;
        self.essais = 0;
        self.prochain_essai = None;
    }

    /// Numéro de la reconstruction à lancer maintenant, s'il en faut une.
    fn reconstruire(&mut self, maintenant: Instant, interrompu: bool) -> Option<usize> {
        if !self.trames_vues
            || interrompu
            || self.essais >= PAUSES_RECONSTRUCTION_S.len()
            || maintenant.saturating_duration_since(self.derniere_trame) < SILENCE_CAPTURE
            || self.prochain_essai.is_some_and(|essai| maintenant < essai)
        {
            return None;
        }
        let pause = PAUSES_RECONSTRUCTION_S[self.essais];
        self.essais += 1;
        self.prochain_essai = Some(maintenant + Duration::from_secs(pause));
        Some(self.essais)
    }
}

#[cfg(test)]
mod garde_capture_tests {
    use super::{GardeCapture, PAUSES_RECONSTRUCTION_S, SILENCE_CAPTURE};
    use std::time::{Duration, Instant};

    #[test]
    fn un_micro_qui_n_a_jamais_livre_de_trames_ne_declenche_rien() {
        let debut = Instant::now();
        let mut garde = GardeCapture::new(debut);
        assert_eq!(garde.reconstruire(debut + Duration::from_secs(600), false), None);
    }

    #[test]
    fn un_micro_coupe_expres_ne_declenche_rien() {
        let debut = Instant::now();
        let mut garde = GardeCapture::new(debut);
        garde.trame(debut);
        let reouvert = debut + Duration::from_secs(600);
        garde.micro_coupe(reouvert);
        assert_eq!(garde.reconstruire(reouvert, false), None);
        // Rouvert et toujours sans trame : la panne est réelle.
        assert_eq!(garde.reconstruire(reouvert + SILENCE_CAPTURE, false), Some(1));
        // Coupé avant toute trame, un micro absent ne déclenche rien non plus.
        let mut absent = GardeCapture::new(debut);
        absent.micro_coupe(debut);
        assert_eq!(absent.reconstruire(reouvert, false), None);
    }

    #[test]
    fn un_silence_apres_des_trames_reconstruit_de_plus_en_plus_espace() {
        let debut = Instant::now();
        let mut garde = GardeCapture::new(debut);
        garde.trame(debut);
        let silence = debut + SILENCE_CAPTURE;
        assert_eq!(garde.reconstruire(silence - Duration::from_millis(50), false), None);
        // Un périphérique signalé interrompu a son propre chemin.
        assert_eq!(garde.reconstruire(silence, true), None);
        assert_eq!(garde.reconstruire(silence, false), Some(1));
        assert_eq!(garde.reconstruire(silence, false), None);
        let mut instant = silence;
        for (index, pause) in PAUSES_RECONSTRUCTION_S.iter().enumerate().skip(1) {
            let precedente = PAUSES_RECONSTRUCTION_S[index - 1];
            instant += Duration::from_secs(precedente);
            assert_eq!(
                garde.reconstruire(instant - Duration::from_millis(1), false),
                None,
                "pause {pause}"
            );
            assert_eq!(garde.reconstruire(instant, false), Some(index + 1));
        }
        // Plafond atteint : plus rien tant que le micro reste muet.
        assert_eq!(garde.reconstruire(instant + Duration::from_secs(3600), false), None);
        // Des trames qui reviennent remettent la garde à zéro.
        let reprise = instant + Duration::from_secs(3600);
        garde.trame(reprise);
        assert_eq!(garde.reconstruire(reprise + SILENCE_CAPTURE, false), Some(1));
    }
}

/// Pauses entre essais de reprise, en secondes ; la dernière se répète.
const PAUSES_REPRISE_S: [u64; 5] = [3, 5, 10, 20, 30];
/// Au-delà, on cesse de retenter (comme `reconnexionVocale.ts`).
const DUREE_MAX_REPRISE: Duration = Duration::from_secs(30 * 60);

fn pause_reprise(essai: u32) -> Duration {
    let index = (essai as usize).min(PAUSES_REPRISE_S.len() - 1);
    Duration::from_secs(PAUSES_REPRISE_S[index])
}

fn reprise_encore_utile(ecoule: Duration) -> bool {
    ecoule <= DUREE_MAX_REPRISE
}

/// Une coupure subie se reprend ; un départ voulu, une modération, une
/// identité dupliquée ou un salon supprimé ne se reprennent jamais.
fn session_a_reprendre(raison: livekit::DisconnectReason) -> bool {
    use livekit::DisconnectReason as R;
    !matches!(
        raison,
        R::ClientInitiated
            | R::DuplicateIdentity
            | R::ParticipantRemoved
            | R::RoomDeleted
            | R::RoomClosed
            | R::UserRejected
    )
}

/// Refus définitif (permission) : inutile de marteler le serveur.
fn echec_definitif(message: &str) -> bool {
    let message = message.to_lowercase();
    [
        "403",
        "forbidden",
        "unauthorized",
        "permission",
        "not allowed",
        "interdit",
    ]
    .iter()
    .any(|motif| message.contains(motif))
}

/// Échec de connexion déjà localisé pour l'UI, avec le détail technique
/// réservé au journal et un marqueur de refus définitif pour la reprise.
#[derive(Debug)]
struct EchecConnexion {
    message: String,
    definitif: bool,
}

impl std::fmt::Display for EchecConnexion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EchecConnexion {}

#[cfg(test)]
mod tests {
    use super::{
        BADGE_MAX_MS, CursorSource, LockedGate, MEME_BADGE_MAX_MS, Preferences, ShareApply,
        ShareIntent, ShareLimits, SoundBadge, VideoTasks, VoiceSnapshot,
        abonner_audio_apres_afk, announced_sound_badge_ms, appliquer_afk, apply_sound_badge,
        badge_emoji_at, choose_share_source, close_share, cursor_emission_allowed,
        echec_definitif, expire_sound_badge, gate_under_session_lock, looks_like_matrix_id,
        matrix_user_id_of, distinct_remote_users, note_remote_arm, overlay_visible,
        partage_capture_prefs, pause_reprise, prochaine_echeance, reprise_encore_utile,
        reset_sound_badges, resolve_display_name, sane_badge_ms, screenshare_config_for,
        session_a_reprendre, share_apply_decision, share_intent, video_key,
    };
    #[cfg(feature = "local-inference")]
    use super::transcript_session_event;
    use std::collections::HashMap;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    use std::time::{Duration, Instant};

    #[test]
    fn les_pauses_de_reprise_s_espacent_puis_se_repetent() {
        let pauses: Vec<u64> = (0..6).map(|essai| pause_reprise(essai).as_secs()).collect();
        assert_eq!(pauses, vec![3, 5, 10, 20, 30, 30]);
    }

    #[test]
    fn la_reprise_abandonne_apres_trente_minutes() {
        assert!(reprise_encore_utile(Duration::ZERO));
        assert!(reprise_encore_utile(Duration::from_secs(30 * 60)));
        assert!(!reprise_encore_utile(Duration::from_secs(30 * 60 + 1)));
    }

    #[test]
    fn une_session_subie_est_reprise_une_session_voulue_non() {
        use livekit::DisconnectReason as R;
        for subie in [
            R::UnknownReason,
            R::ServerShutdown,
            R::SignalClose,
            R::ConnectionTimeout,
            R::MediaFailure,
        ] {
            assert!(session_a_reprendre(subie), "{subie:?}");
        }
        for voulue in [
            R::ClientInitiated,
            R::DuplicateIdentity,
            R::ParticipantRemoved,
            R::RoomDeleted,
            R::RoomClosed,
            R::UserRejected,
        ] {
            assert!(!session_a_reprendre(voulue), "{voulue:?}");
        }
    }

    #[test]
    fn un_refus_de_permission_ne_relance_pas_la_reprise() {
        assert!(echec_definitif("serveur Matrix : 403 Forbidden"));
        assert!(echec_definitif("Unauthorized: not allowed"));
        assert!(echec_definitif("accès interdit"));
        assert!(!echec_definitif("délai de 90 s dépassé"));
        assert!(!echec_definitif("connexion LiveKit refusée par le réseau"));
    }

    #[test]
    fn le_pointeur_partage_ne_part_pas_quand_le_reglage_est_off_ou_la_file_perimee() {
        // ON : la position et le clic peuvent partir.
        assert!(cursor_emission_allowed(CursorSource::Share, true, 7, 7));
        // OFF : rien ne part, même pour un paquet déjà enfilé.
        assert!(!cursor_emission_allowed(CursorSource::Share, false, 7, 7));
        // OFF puis ON rapide : la génération a changé, le paquet d'avant le
        // passage OFF ne réapparaît pas dans la nouvelle période.
        assert!(!cursor_emission_allowed(CursorSource::Share, true, 7, 8));
        // Le PiP a sa propre option : la garde du panneau ne le coupe pas.
        assert!(cursor_emission_allowed(CursorSource::Pip, false, 7, 8));
    }

    #[tokio::test]
    async fn un_paquet_en_attente_du_verrou_est_refuse_si_off_survient() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};

        let lock = tokio::sync::Mutex::new(Some(()));
        let guard = lock.lock().await;
        let allowed = AtomicBool::new(true);
        let emitted = AtomicUsize::new(0);
        let waiter = gate_under_session_lock(
            &lock,
            || allowed.load(Ordering::Acquire),
        );
        let mut waiter = std::pin::pin!(waiter);
        let mut cx = Context::from_waker(Waker::noop());
        // Le paquet est maintenant en file derrière le verrou.
        assert!(matches!(waiter.as_mut().poll(&mut cx), Poll::Pending));
        allowed.store(false, Ordering::Release);
        drop(guard);
        let (session, gate) = waiter.await;
        if gate == LockedGate::Open {
            emitted.fetch_add(1, Ordering::AcqRel);
        }
        drop(session);
        assert_eq!(gate, LockedGate::Refused);
        assert_eq!(emitted.load(Ordering::Acquire), 0, "aucun publish_data");
    }

    #[tokio::test]
    async fn off_sans_session_ne_devient_pas_une_emission_tentee() {
        let lock = tokio::sync::Mutex::<Option<()>>::new(None);
        let (_session, gate) = gate_under_session_lock(&lock, || false).await;
        assert_eq!(gate, LockedGate::Refused);
    }

    #[tokio::test]
    async fn un_paquet_dont_la_garde_est_ouverte_emet_une_seule_fois_meme_apres_off() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};

        let lock = tokio::sync::Mutex::new(Some(()));
        let guard = lock.lock().await;
        let allowed = AtomicBool::new(true);
        let emitted = AtomicUsize::new(0);
        let waiter = gate_under_session_lock(
            &lock,
            || allowed.load(Ordering::Acquire),
        );
        let mut waiter = std::pin::pin!(waiter);
        let mut cx = Context::from_waker(Waker::noop());
        assert!(matches!(waiter.as_mut().poll(&mut cx), Poll::Pending));
        drop(guard);
        let (session, gate) = waiter.await;
        if gate == LockedGate::Open {
            emitted.fetch_add(1, Ordering::AcqRel);
        }
        drop(session);
        assert_eq!(gate, LockedGate::Open);
        assert_eq!(emitted.load(Ordering::Acquire), 1, "un seul publish_data");
        // Le callback qui modélise `publish_data` n'est pas rappelé : la
        // garde est déjà franchie, seul un `expire` ciblé peut nettoyer la
        // position.
        allowed.store(false, Ordering::Release);
        assert_eq!(emitted.load(Ordering::Acquire), 1);
    }

    #[test]
    fn clic_partage_arrete_annule_ou_demarre() {
        assert_eq!(share_intent(false, false), ShareIntent::Start);
        assert_eq!(share_intent(true, false), ShareIntent::Cancel);
        assert_eq!(share_intent(false, true), ShareIntent::Stop);
        // Une capture qui vient d'être publiée gagne sur l'état « démarrage » :
        // le second clic arrête au lieu de laisser la piste orpheline.
        assert_eq!(share_intent(true, true), ShareIntent::Stop);
    }

    #[test]
    fn le_curseur_est_toujours_dans_le_flux_decouple_de_la_souris_partagee() {
        let mut preferences = Preferences::default();
        // « Souris : partagée » ne concerne que l'envoi de MA position quand je
        // regarde un partage : le curseur reste dans la capture, comme Tauri.
        preferences.layout.share_cursor = false;
        let capture = partage_capture_prefs(&preferences);
        assert!(capture.include_cursor);
        // Défauts Tauri du reste du bloc de réglages.
        assert!(capture.with_audio);
        assert_eq!(capture.quality_mode, "auto");
        assert_eq!(capture.codec, "auto");
        assert_eq!(capture.resolution, 1080);
        assert_eq!(capture.framerate, 15);

        preferences.share_quality_mode = "custom".into();
        preferences.share_resolution = 1440;
        preferences.share_framerate = 60;
        preferences.share_codec = "vp9".into();
        preferences.share_system_audio = false;
        let capture = partage_capture_prefs(&preferences);
        assert_eq!(capture.quality_mode, "custom");
        assert_eq!(capture.resolution, 1440);
        assert_eq!(capture.framerate, 60);
        assert_eq!(capture.codec, "vp9");
        assert!(!capture.with_audio);
        assert!(capture.include_cursor);
    }

    #[test]
    fn appliquer_decide_rien_sans_relance_ou_republication() {
        let base = partage_capture_prefs(&Preferences::default());
        // Aucun changement : rien à refaire.
        assert_eq!(share_apply_decision(&base, &base), ShareApply::Nothing);
        // Le son du partage se bascule sans relancer ni republier.
        let mut son = base.clone();
        son.with_audio = false;
        assert_eq!(share_apply_decision(&base, &son), ShareApply::Live);
        // Qualité, codec, résolution ou cadence : republication de la piste.
        let mut personnalise = base.clone();
        personnalise.quality_mode = "custom".into();
        personnalise.resolution = 720;
        personnalise.framerate = 30;
        assert_eq!(
            share_apply_decision(&base, &personnalise),
            ShareApply::Republish
        );
        let mut codec = base.clone();
        codec.codec = "vp9".into();
        assert_eq!(share_apply_decision(&base, &codec), ShareApply::Republish);
        // Deux modes qui se résolvent sur le même profil ne republient pas :
        // seuls les plafonds réellement appliqués comptent.
        let mut auto_equivalent = base.clone();
        auto_equivalent.quality_mode = "custom".into();
        auto_equivalent.resolution = 1440;
        auto_equivalent.framerate = 30;
        assert_eq!(
            share_apply_decision(&base, &auto_equivalent),
            ShareApply::Nothing
        );
        // Changer d'écran exige une nouvelle capture, comme Tauri.
        let mut ecran = base.clone();
        ecran.source_index = 2;
        assert_eq!(share_apply_decision(&base, &ecran), ShareApply::Restart);
    }

    #[test]
    fn les_plafonds_vivants_suivent_appliquer_sans_rejouer_la_capture() {
        // Le fil de capture relit ces valeurs : une republication doit voir la
        // définition et la cadence neuves immédiatement.
        let initial = screenshare_config_for("auto", 1080, 15).unwrap();
        let limits = ShareLimits::new(initial);
        assert_eq!(limits.config(), initial);
        let nouveau = screenshare_config_for("custom", 720, 60).unwrap();
        limits.update(nouveau);
        assert_eq!(limits.config(), nouveau);
        assert_eq!(limits.framerate.load(std::sync::atomic::Ordering::Acquire), 60);
    }

    #[test]
    fn l_ecran_choisi_ne_s_applique_que_sur_windows() {
        // Tauri ne liste les moniteurs que sur Windows ; sous Linux c'est le
        // portail qui choisit, sous macOS le picker système.
        assert_eq!(choose_share_source(3, 2, "windows"), 2);
        assert_eq!(choose_share_source(3, 0, "windows"), 0);
        assert_eq!(choose_share_source(3, 5, "windows"), 0);
        assert_eq!(choose_share_source(0, 2, "windows"), 0);
        assert_eq!(choose_share_source(3, 2, "linux"), 0);
        assert_eq!(choose_share_source(3, 2, "macos"), 0);
    }

    #[test]
    fn fin_du_partage_eteint_le_badge_sans_son_sans_toucher_la_voix() {
        // Partage en cours dont le son n'a pas pu être publié (badge « Sans
        // son »), puis arrêt : l'état de partage retombe entièrement, et la
        // sourdine de l'appel n'est pas emportée.
        let mut state = VoiceSnapshot {
            sharing: true,
            share_audio_missing: true,
            muted: true,
            deafened: true,
            ..Default::default()
        };
        close_share(&mut state);
        assert!(!state.sharing);
        assert!(!state.share_starting);
        assert!(!state.share_audio_missing);
        assert!(state.muted);
        assert!(state.deafened);
        // Abandon d'un démarrage qui n'a jamais publié : même sortie, badge
        // éteint pour le prochain partage.
        let mut starting = VoiceSnapshot {
            share_starting: true,
            share_audio_missing: true,
            ..Default::default()
        };
        close_share(&mut starting);
        assert!(!starting.share_starting);
        assert!(!starting.share_audio_missing);
        // Sortie d'appel/déconnexion : `leave_inner` remplace l'état par un
        // défaut en gardant mute/sourdine ; le badge ne doit pas y survivre.
        assert!(!VoiceSnapshot::default().share_audio_missing);
    }

    #[test]
    fn overlay_des_curseurs_seulement_pendant_un_partage() {
        // Jamais de fenêtre permanente : il faut le réglage ET un partage.
        assert!(!overlay_visible(false, false));
        assert!(!overlay_visible(true, false));
        assert!(!overlay_visible(false, true));
        assert!(overlay_visible(true, true));
    }

    #[test]
    fn afk_marque_puis_retire_le_participant() {
        let mut afk = Vec::new();
        assert!(appliquer_afk(&mut afk, "@picsou:sion.fr:PC", true));
        assert_eq!(afk, vec!["@picsou:sion.fr:PC"]);
        // Battement identique : aucun nouvel état à émettre.
        assert!(!appliquer_afk(&mut afk, "@picsou:sion.fr:PC", true));
        assert!(appliquer_afk(&mut afk, "@picsou:sion.fr:PC", false));
        assert!(afk.is_empty());
        assert!(!appliquer_afk(&mut afk, "@picsou:sion.fr:PC", false));
    }

    #[test]
    fn afk_coupe_le_son_sans_toucher_la_video() {
        // Sourdine : les pistes audio ne sont plus reçues, gain effectif nul.
        assert!(!abonner_audio_apres_afk(true));
        assert!(abonner_audio_apres_afk(false));
        // La branche vidéo de `TrackSubscribed` ne consulte pas la sourdine :
        // un partage AFK continue d'être publié, reçu et affiché.
    }

    #[test]
    fn echeancier_cadence_ne_derive_pas_et_ne_rattrape_pas_en_rafale() {
        let base = Instant::now();
        let periode = Duration::from_millis(100);
        // À l'heure : la prochaine échéance suit la précédente, pas l'instant
        // où la boucle se réveille.
        assert_eq!(
            prochaine_echeance(base, periode, base + Duration::from_millis(10)),
            base + periode
        );
        // En retard de 350 ms : les échéances 100/200/300 sont sautées, une
        // seule image sera demandée à 400 ms.
        assert_eq!(
            prochaine_echeance(base, periode, base + Duration::from_millis(350)),
            base + Duration::from_millis(400)
        );
        // Pile sur une échéance : on passe à la suivante sans image en double.
        assert_eq!(
            prochaine_echeance(base, periode, base + periode),
            base + periode * 2
        );
        // Période nulle (profil absurde) : pas de division par zéro.
        assert_eq!(prochaine_echeance(base, Duration::ZERO, base), base);
    }

    #[test]
    fn preferences_partage_auto_et_custom() {
        // auto : plafond Tauri 1440p/30, quelles que soient les valeurs stockées.
        let auto = screenshare_config_for("auto", 720, 5).unwrap();
        assert_eq!(
            (auto.max_width, auto.max_height, auto.framerate),
            (2560, 1440, 30)
        );
        assert_eq!(auto.max_bitrate, 16_000_000);
        // custom : la résolution et la cadence choisies décident du débit.
        let custom = screenshare_config_for("custom", 1080, 15).unwrap();
        assert_eq!(
            (custom.max_width, custom.max_height, custom.framerate),
            (1920, 1080, 15)
        );
        assert_eq!(custom.max_bitrate, 6_000_000);
        let small = screenshare_config_for("custom", 720, 5).unwrap();
        assert_eq!(small.max_bitrate, 1_500_000);
        // Une cadence hors menu est ramenée au palier le plus proche.
        assert_eq!(
            screenshare_config_for("custom", 1080, 24)
                .unwrap()
                .framerate,
            30
        );
        assert_eq!(
            screenshare_config_for("custom", 1080, 7).unwrap().framerate,
            5
        );
    }

    #[test]
    fn livekit_identity_maps_back_to_the_matrix_user_id() {
        assert_eq!(matrix_user_id_of("@a:b.fr:DEVICE"), "@a:b.fr");
        assert_eq!(matrix_user_id_of("@a:b.fr"), "@a:b.fr");
        assert_eq!(matrix_user_id_of("participant-1"), "participant-1");
        assert_eq!(matrix_user_id_of("@a"), "@a");
        assert_eq!(matrix_user_id_of("@:b.fr"), "@:b.fr");
    }

    #[test]
    fn les_cles_de_flux_separent_la_camera_du_partage() {
        use livekit::prelude::TrackSource;
        // La caméra garde l'identité complète, suffixe d'appareil compris :
        // c'est la clé du flux et de son SID.
        assert_eq!(
            video_key("@a:b.fr:DEVICE", TrackSource::Camera),
            "camera:@a:b.fr:DEVICE"
        );
        assert_ne!(
            video_key("@a:b.fr:DEVICE", TrackSource::Camera),
            crate::camera::PREVIEW_KEY
        );
        // Un partage (écran et son du partage) garde l'identité brute.
        assert_eq!(
            video_key("@a:b.fr", TrackSource::Screenshare),
            "@a:b.fr"
        );
        assert_eq!(
            video_key("@a:b.fr", TrackSource::ScreenshareAudio),
            "@a:b.fr"
        );
    }

    #[test]
    fn duree_de_badge_normalisee_comme_tauri() {
        // `sane_badge_ms` (voice_native.rs) et `resolveBadgeDurationMs`.
        assert_eq!(sane_badge_ms(0), 3_000);
        assert_eq!(sane_badge_ms(500), 500);
        assert_eq!(sane_badge_ms(MEME_BADGE_MAX_MS), 10_000);
        assert_eq!(sane_badge_ms(BADGE_MAX_MS), BADGE_MAX_MS);
        assert_eq!(sane_badge_ms(BADGE_MAX_MS + 1), BADGE_MAX_MS);
    }

    #[test]
    fn la_duree_annoncee_prefere_la_mesure_de_lecture_a_la_metadonnee() {
        // `measuredMs ?? s.duration` puis `resolveBadgeDurationMs` : la mesure
        // du PCM réellement joué gagne, y compris contre une métadonnée fausse.
        assert_eq!(announced_sound_badge_ms(Some(12_000), 3_000), 12_000);
        assert_eq!(announced_sound_badge_ms(Some(12_000), 0), 12_000);
        // Sonde muette (0 ms, ancien chemin ou clip vide) : repli métadonnée.
        assert_eq!(announced_sound_badge_ms(Some(0), 8_000), 8_000);
        // Rien n'a été joué (sourdine, board coupé, budget épuisé) : repli aussi.
        assert_eq!(announced_sound_badge_ms(None, 8_000), 8_000);
        // Ni mesure ni métadonnée : repli Tauri de 3 s.
        assert_eq!(announced_sound_badge_ms(None, 0), 3_000);
        assert_eq!(announced_sound_badge_ms(Some(0), 0), 3_000);
        // Plafond de sécurité, mesure comme métadonnée.
        assert_eq!(
            announced_sound_badge_ms(Some(90_000), 0),
            BADGE_MAX_MS
        );
        assert_eq!(
            announced_sound_badge_ms(None, 90_000),
            BADGE_MAX_MS
        );
    }

    #[test]
    fn un_son_tardif_prolonge_le_badge_sans_jamais_le_raccourcir() {
        let start = Instant::now();
        let mut badges = Vec::new();
        assert!(apply_sound_badge(&mut badges, "@a:b.fr", "🎉", 5_000, start));
        let deadline = start + Duration::from_millis(5_000);
        assert_eq!(badges[0].until, deadline);
        // Un second son plus court, reçu plus tard, ne raccourcit pas le badge
        // en cours ; l'emoji suit le dernier son comme `apply_soundboard_badge`.
        assert!(!apply_sound_badge(
            &mut badges,
            "@a:b.fr",
            "🎬",
            1_000,
            start + Duration::from_millis(1_000)
        ));
        assert_eq!(badges[0].until, deadline);
        assert_eq!(badges[0].emoji, "🎬");
        // Plus long : l'échéance avance, donc l'expiration doit être réarmée.
        assert!(apply_sound_badge(
            &mut badges,
            "@a:b.fr",
            "🎉",
            9_000,
            start + Duration::from_millis(2_000)
        ));
        assert_eq!(badges[0].until, start + Duration::from_millis(11_000));
    }

    #[test]
    fn un_ancien_minuteur_n_efface_ni_ne_raccourcit_les_autres_badges() {
        let start = Instant::now();
        let mut badges = Vec::new();
        apply_sound_badge(&mut badges, "@a:b.fr", "🎉", 4_000, start);
        apply_sound_badge(&mut badges, "@b:b.fr", "🎬", 8_000, start);
        // Alice a été prolongée après le réveil de son premier minuteur : il ne
        // doit rien effacer, et le badge de Bob reste intact.
        apply_sound_badge(
            &mut badges,
            "@a:b.fr",
            "🎉",
            8_000,
            start + Duration::from_millis(1_000),
        );
        assert!(!expire_sound_badge(
            &mut badges,
            "@a:b.fr",
            start + Duration::from_millis(5_000)
        ));
        assert_eq!(badges.len(), 2);
        // Le minuteur de Bob n'enlève que Bob.
        assert!(expire_sound_badge(
            &mut badges,
            "@b:b.fr",
            start + Duration::from_millis(9_000)
        ));
        assert_eq!(badges.len(), 1);
        assert_eq!(badges[0].identity, "@a:b.fr");
        assert_eq!(badges[0].until, start + Duration::from_millis(9_000));
    }

    #[test]
    fn badge_trouve_par_id_matrix_meme_avec_suffixe_d_appareil() {
        let now = Instant::now();
        let badges = vec![
            SoundBadge {
                identity: "@a:b.fr:PORTABLE".into(),
                emoji: "🎉".into(),
                until: now + Duration::from_millis(5_000),
            },
            SoundBadge {
                identity: "@a:b.fr:PC".into(),
                emoji: "🎬".into(),
                until: now + Duration::from_millis(9_000),
            },
            SoundBadge {
                identity: "@c:b.fr".into(),
                emoji: "🔊".into(),
                until: now + Duration::from_millis(1_000),
            },
        ];
        // Deux appareils du même compte : le badge qui vit le plus longtemps.
        assert_eq!(badge_emoji_at(&badges, "@a:b.fr", now), Some("🎬"));
        // Un badge échu ne peint plus, même avant sa purge.
        assert_eq!(badge_emoji_at(&badges, "@c:b.fr", now), Some("🔊"));
        assert_eq!(
            badge_emoji_at(&badges, "@c:b.fr", now + Duration::from_millis(1_001)),
            None
        );
        assert_eq!(badge_emoji_at(&badges, "@b:b.fr", now), None);
    }

    #[test]
    fn changement_de_salon_ou_deconnexion_vide_les_badges() {
        let mut state = VoiceSnapshot {
            sound_badges: vec![SoundBadge {
                identity: "@a:b.fr:DEVICE".into(),
                emoji: "🎉".into(),
                until: Instant::now() + Duration::from_secs(30),
            }],
            ..Default::default()
        };
        assert_eq!(state.sound_emoji("@a:b.fr"), Some("🎉"));
        // Même sortie que `Disconnected` et `leave_inner` : rien ne survit.
        reset_sound_badges(&mut state);
        assert!(state.sound_badges.is_empty());
        assert_eq!(state.sound_emoji("@a:b.fr"), None);
    }

    /// Deux appareils du même compte : le badge de l'un ne doit jamais
    /// s'afficher sur la ligne de l'autre (19/11).
    #[test]
    fn le_badge_de_son_est_lu_par_identite_exacte() {
        let now = Instant::now();
        let state = VoiceSnapshot {
            sound_badges: vec![SoundBadge {
                identity: "@a:b.fr:PC".into(),
                emoji: "🎉".into(),
                until: now + Duration::from_secs(30),
            }],
            ..Default::default()
        };
        assert_eq!(state.sound_emoji_exact("@a:b.fr:PC"), Some("🎉"));
        assert_eq!(state.sound_emoji_exact("@a:b.fr:TEL"), None);
        assert_eq!(state.sound_emoji_exact("@a:b.fr"), None);
        // La lecture agrégée reste celle du compte hors appel.
        assert_eq!(state.sound_emoji("@a:b.fr"), Some("🎉"));
    }

    #[test]
    fn matrix_identifiers_are_recognised_and_display_names_are_not() {
        assert!(looks_like_matrix_id("@a:b.fr"));
        assert!(looks_like_matrix_id("@a:b.fr:DEVICE"));
        assert!(!looks_like_matrix_id("Alice"));
        assert!(!looks_like_matrix_id("alice@b.fr"));
        assert!(!looks_like_matrix_id("@a"));
        assert!(!looks_like_matrix_id("@a:"));
        assert!(!looks_like_matrix_id("@:b.fr"));
    }

    #[test]
    fn display_name_prefers_the_room_name_then_skips_identifiers() {
        let mut names = HashMap::new();
        names.insert("@a:b.fr".to_owned(), "Alice".to_owned());
        assert_eq!(
            resolve_display_name(&names, "@a:b.fr:DEVICE", "@a:b.fr"),
            "Alice"
        );
        // Un pseudo de la map qui est un identifiant ne masque pas le nom LiveKit.
        names.insert("@c:d.fr".to_owned(), "@c:d.fr".to_owned());
        assert_eq!(
            resolve_display_name(&names, "@c:d.fr", "Carol"),
            "Carol"
        );
        // Nom LiveKit réduit à l'identifiant : repli sur la partie locale.
        assert_eq!(
            resolve_display_name(&HashMap::new(), "@narkow:sionchat.fr:APPAREIL", "@narkow:sionchat.fr"),
            "narkow"
        );
        // Sans aucune source de nom, l'identité non Matrix reste lisible.
        assert_eq!(
            resolve_display_name(&HashMap::new(), "participant-1", ""),
            "participant-1"
        );
        // Un nom LiveKit exploitable est retenu quand la map est vide.
        assert_eq!(
            resolve_display_name(&HashMap::new(), "@d:e.fr", "  Dave  "),
            "Dave"
        );
    }

    #[test]
    fn audio_selection_skips_placeholders_and_recovers_from_an_unplugged_device() {
        let devices = [
            ("", ""),
            ("default", "Microphone système"),
            ("headset", "Casque"),
        ];
        let choose = |id: &str, name: &str| {
            super::choose_audio_device(devices.into_iter(), id, name, |d| (d.0, d.1))
        };
        assert_eq!(choose("headset", "Casque"), Some((devices[2], false)));
        assert_eq!(choose("unplugged", "Casque Bluetooth"), Some((devices[1], false)));
        assert_eq!(choose("", ""), Some((devices[1], false)));
        // Identifiant changé (Windows) : le casque est retrouvé par son nom.
        assert_eq!(choose("old-headset-id", "Casque"), Some((devices[2], true)));
        assert_eq!(
            super::choose_audio_device([("", "")].into_iter(), "", "", |d| (d.0, d.1)),
            None
        );
    }

    #[test]
    fn prepare_audio_laisse_la_capture_arretee_pour_le_moteur_vocal() {
        use crate::config::Preferences;
        // Pas d'ADM (CI sans PulseAudio) : rien à prouver ici.
        let Ok(audio) = super::PlatformAudio::new() else {
            return;
        };
        let has_input = audio
            .recording_devices()
            .take(64)
            .any(|d| !d.name.is_empty() || !d.id.as_str().is_empty());
        drop(audio);
        if !has_input {
            return;
        }
        let audio = super::prepare_audio(&Preferences::default()).expect("préparation audio");
        // La première PeerConnection appelle adm_helpers::Init ->
        // SetRecordingDevice(0), refusé par l'ADM PulseAudio si la capture est
        // déjà initialisée : prepare_audio ne doit donc pas la démarrer.
        assert!(!audio.is_recording_initialized());
        // Et la capture doit rester démarrable juste après.
        assert!(audio.start_recording().is_ok());
        let _ = audio.stop_recording();
    }

    /// Fuite de connexions vers le serveur audio (PipeWire saturé chez un
    /// membre, 20/12) : ouvrir, reconstruire puis libérer le moteur audio ne
    /// doit pas accumuler de connexions. Serveur audio réel, à lancer seul :
    /// `run-gpui.sh --test moteur_audio_sans_fuite -- --ignored`.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "serveur audio réel, à lancer seul"]
    fn moteur_audio_sans_fuite_de_connexion() {
        let connexions = || crate::gpu_memory::audio_connections().pulse;
        let depart = connexions();
        let mut liberes = Vec::new();
        for cycle in 1..=5 {
            let Ok(audio) = super::PlatformAudio::new() else {
                return;
            };
            let ouvert = connexions();
            for essai in 1..=3 {
                let avant = crate::gpu_memory::pulse_socket_ids();
                audio.restart().expect("reconstruction du moteur audio");
                let apres = crate::gpu_memory::pulse_socket_ids();
                assert_eq!(
                    connexions(),
                    ouvert,
                    "cycle {cycle}, reconstruction {essai} : connexion en trop"
                );
                // Une vraie reconstruction : nouvelle connexion, ancienne fermée.
                assert!(
                    avant.iter().all(|id| !apres.contains(id)),
                    "cycle {cycle}, reconstruction {essai} : connexion inchangée {avant:?}"
                );
            }
            drop(audio);
            let libere = connexions();
            eprintln!(
                "cycle {cycle} : départ {depart}, moteur ouvert {ouvert}, libéré {libere}"
            );
            liberes.push(libere);
        }
        assert!(
            liberes.windows(2).all(|paire| paire[1] <= paire[0]),
            "connexions accumulées d'un cycle à l'autre : {liberes:?}"
        );
    }

    /// Reproduit la condition exacte de « Unable to set recording device » :
    /// l'ADM PulseAudio refuse SetRecordingDevice tant que la capture est
    /// initialisée (audio_device_pulse_linux.cc renvoie -1).
    #[cfg(target_os = "linux")]
    #[test]
    fn l_adm_refuse_un_changement_de_micro_pendant_la_capture() {
        let Ok(audio) = super::PlatformAudio::new() else {
            return;
        };
        let Some(device) = audio
            .recording_devices()
            .take(64)
            .find(|d| !d.name.is_empty() || !d.id.as_str().is_empty())
        else {
            return;
        };
        if audio.start_recording().is_err() {
            return;
        }
        assert!(
            audio.set_recording_device(&device.id).is_err(),
            "l'ADM doit refuser le changement pendant la capture"
        );
        let _ = audio.stop_recording();
        assert!(
            audio.set_recording_device(&device.id).is_ok(),
            "capture arrêtée, le changement doit passer"
        );
    }
    #[test]
    fn repeated_speaker_updates_only_emit_changed_identities() {
        use crate::{
            backend::{Backend, Event},
            config::Preferences,
        };
        use std::sync::Arc;
        let directory = tempfile::tempdir().unwrap();
        let (backend, receiver) = Backend::with_vault(
            directory.path().into(),
            &Preferences::default(),
            Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
        // VoiceService publishes its initial capture-gate state during new().
        while receiver.try_recv().is_ok() {}
        backend.runtime.block_on(async {
            for _ in 0..100 {
                backend
                    .voice
                    .change(|state| state.speakers = vec!["@speaking:sion.test".into()])
                    .await;
            }
            backend.voice.change(|state| state.speakers.clear()).await;
            let mut changes = vec![];
            while let Ok(event) = receiver.try_recv() {
                if let Event::Voice(super::VoiceEvent::State(state)) = event {
                    changes.push(state.speakers);
                }
            }
            assert_eq!(
                changes,
                vec![vec!["@speaking:sion.test".to_owned()], vec![]]
            );
            backend.events.close();
            backend.voice.leave().await;
        });
    }
    #[test]
    fn reconnect_and_leave_close_capture_before_the_command_worker_runs() {
        use super::VoiceCommand;
        use crate::{backend::Backend, config::Preferences};
        use std::sync::{Arc, atomic::Ordering};
        let directory = tempfile::tempdir().unwrap();
        let preferences = Preferences {
            push_to_talk: true,
            ..Default::default()
        };
        let (backend, _) = Backend::with_vault(
            directory.path().into(),
            &preferences,
            Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
        backend.runtime.block_on(async {
            backend.voice.generation.store(1, Ordering::Release);
            backend.voice.capture_generation.store(1, Ordering::Release);
            backend.voice.dispatch(VoiceCommand::Push(true));
            assert!(sion_native_audio::device_capture_allowed());
            backend.voice.dispatch(VoiceCommand::Push(false));
            assert!(!sion_native_audio::device_capture_allowed());
            backend.voice.dispatch(VoiceCommand::Push(true));
            backend
                .voice
                .dispatch(VoiceCommand::Join("!new:invalid".into()));
            assert!(!sion_native_audio::device_capture_allowed());
            backend.voice.dispatch(VoiceCommand::Push(true));
            assert!(!sion_native_audio::device_capture_allowed());
            backend.voice.dispatch(VoiceCommand::Leave);
            backend.voice.dispatch(VoiceCommand::Mute(false));
            assert!(!sion_native_audio::device_capture_allowed());
            backend.events.close();
            backend.voice.leave().await;
        });
    }
    #[test]
    fn meme_cancellation_applies_before_commands_or_downloads_finish() {
        use super::VoiceCommand;
        use crate::{backend::Backend, config::Preferences, meme_overlay::Requete};
        use std::sync::Arc;
        let directory = tempfile::tempdir().unwrap();
        let preferences = Preferences::default();
        let (backend, _) = Backend::with_vault(
            directory.path().into(),
            &preferences,
            Arc::new(sion_matrix::CoffreMemoire::refusant()),
        )
        .unwrap();
        let voice = &backend.voice;
        backend.runtime.block_on(async {
            let request = Requete::prendre().unwrap();
            let token = request.jeton();
            voice.dispatch(VoiceCommand::Mute(true));
            assert!(
                !token.annule(),
                "Couper le micro ne coupe pas les mèmes reçus"
            );
            voice.dispatch(VoiceCommand::Deafen(true));
            assert!(token.annule());
            assert!(!voice.meme_allowed(0));
            voice.dispatch(VoiceCommand::Deafen(false));
            assert!(
                token.annule(),
                "Réactiver le son ne ressuscite pas une lecture"
            );
            voice
                .play_meme(
                    request,
                    "mxc://invalid/must-not-download",
                    1.,
                    "Test".into(),
                    0,
                )
                .await
                .unwrap();

            let request = Requete::prendre().unwrap();
            let token = request.jeton();
            let mut disabled = preferences.clone();
            disabled.memeboard_enabled = false;
            voice.dispatch(VoiceCommand::Devices(disabled));
            assert!(token.annule());
            assert!(!voice.meme_allowed(0));
            voice.dispatch(VoiceCommand::Devices(preferences.clone()));
            assert!(token.annule());
            drop(request);

            let request = Requete::prendre().unwrap();
            let token = request.jeton();
            voice.dispatch(VoiceCommand::Leave);
            assert!(token.annule());
            assert!(!voice.meme_allowed(0), "L’ancienne génération est périmée");
            drop(request);
            backend.events.close();
            voice.leave().await;
        });
    }
    #[tokio::test]
    async fn aborting_the_event_loop_stops_its_video_tasks() {
        struct Finished(Option<tokio::sync::oneshot::Sender<()>>);
        impl Drop for Finished {
            fn drop(&mut self) {
                if let Some(sender) = self.0.take() {
                    let _ = sender.send(());
                }
            }
        }
        let (ready, started) = tokio::sync::oneshot::channel();
        let (done, stopped) = tokio::sync::oneshot::channel();
        let owner = tokio::spawn(async move {
            let mut tasks = VideoTasks::default();
            tasks.insert(
                "camera:test".into(),
                tokio::spawn(async move {
                    let _finished = Finished(Some(done));
                    let _ = ready.send(());
                    std::future::pending::<()>().await;
                }),
                Arc::new(AtomicBool::new(false)),
            );
            std::future::pending::<()>().await;
        });
        started.await.unwrap();
        owner.abort();
        let _ = owner.await;
        tokio::time::timeout(std::time::Duration::from_secs(2), stopped)
            .await
            .unwrap()
            .unwrap();
    }

    /// Construit le contenu réel d'un `com.sion.transcript.session` pour le
    /// test : aucune donnée de salon, seulement la forme attendue par le
    /// routeur de `backend.rs`.
    #[cfg(feature = "local-inference")]
    fn session_event(
        action: &str,
        id: &str,
        ts: i64,
    ) -> sion_matrix::EvenementSion {
        sion_matrix::EvenementSion {
            salon: "!vocal:sion.test".into(),
            event_id: format!("$session-{action}-{id}"),
            type_: "com.sion.transcript.session".into(),
            sender: "@alice:sion.test".into(),
            ts,
            content: serde_json::json!({ "action": action, "id": id, "ts": ts, "v": 1 }),
        }
    }

    /// Le cas rapporté : un pair est transcrit (sa session et ses segments
    /// arrivent par Matrix) mais aucun paquet `sion-transcribe-arm` n'a été
    /// reçu. Le `start` adopté doit suffire à démarrer NOTRE moteur.
    #[cfg(feature = "local-inference")]
    #[test]
    fn une_session_adoptee_suffit_sans_pair_arme() {
        use crate::transcription::{SessionChange, Sessions, engine_should_run};
        let start = session_event("start", "session-a", 1_000);
        let parsed = transcript_session_event(&start).expect("start valide");
        let mut sessions = Sessions::default();
        assert_eq!(
            sessions.absorb(&parsed, 2_000),
            SessionChange::Started
        );
        assert!(engine_should_run(true, None, sessions.current()));
        // Sans consentement local, la session seule ne démarre rien.
        assert!(!engine_should_run(false, None, sessions.current()));
    }

    /// Un marqueur v2 a le même contenu utile mais un type distinct : le
    /// moteur v1 ne doit jamais l'adopter (plan 3.1, coexistence).
    #[cfg(feature = "local-inference")]
    #[test]
    fn un_marqueur_v2_n_est_pas_adopte_par_le_moteur_v1() {
        use crate::transcription::{Sessions, engine_should_run};
        let mut marqueur = session_event("start", "session-a", 1_000);
        marqueur.type_ = crate::transcription::V2_MARKER_EVENT_TYPE.into();
        assert!(transcript_session_event(&marqueur).is_none());
        let sessions = Sessions::default();
        assert!(sessions.current().is_none());
        assert!(!engine_should_run(true, None, sessions.current()));
    }

    #[cfg(feature = "local-inference")]
    #[test]
    fn un_end_puis_un_start_rejoue_ne_relance_pas_le_moteur() {
        use crate::transcription::{SessionChange, Sessions, engine_should_run};
        let mut sessions = Sessions::default();
        let start = transcript_session_event(&session_event("start", "session-a", 1_000)).unwrap();
        let end = transcript_session_event(&session_event("end", "session-a", 5_000)).unwrap();
        assert_eq!(sessions.absorb(&start, 6_000), SessionChange::Started);
        assert_eq!(sessions.absorb(&end, 6_000), SessionChange::Ended);
        // Écho tardif / rejeu d'historique : ne ressuscite pas.
        assert_eq!(sessions.absorb(&start, 6_000), SessionChange::Ignored);
        assert!(sessions.current().is_none());
        assert!(!engine_should_run(true, None, sessions.current()));
    }

    #[cfg(feature = "local-inference")]
    #[test]
    fn un_start_perime_ou_incomplet_ne_cree_aucune_session() {
        use crate::transcription::{SessionChange, Sessions};
        let mut sessions = Sessions::default();
        let stale = transcript_session_event(&session_event(
            "start",
            "session-old",
            0,
        ))
        .unwrap();
        assert_eq!(
            sessions.absorb(&stale, crate::transcription::SESSION_FRESHNESS_MS + 1),
            SessionChange::Ignored
        );
        assert!(sessions.current().is_none());

        let mut missing = session_event("start", "", 1_000);
        missing.content = serde_json::json!({ "action": "start", "ts": 1_000 });
        assert!(transcript_session_event(&missing).is_none());
        let mut unknown = session_event("pause", "session-a", 1_000);
        unknown.content = serde_json::json!({ "action": "pause", "id": "session-a", "ts": 1_000 });
        assert!(transcript_session_event(&unknown).is_none());
    }

    #[test]
    fn lidentite_locale_nest_jamais_un_pair_arme() {
        let mut peers = vec!["@bob:sion.test:PC".to_owned()];
        assert!(!note_remote_arm(
            Some("@me:sion.test:PC"),
            "@me:sion.test:PC",
            true,
            &mut peers
        ));
        assert_eq!(peers, vec!["@bob:sion.test:PC".to_owned()]);
        // Un autre appareil du même compte reste un pair : Tauri indexe
        // `armedTranscribers` par identité LiveKit complète.
        assert!(note_remote_arm(
            Some("@me:sion.test:PC"),
            "@me:sion.test:PORTABLE",
            true,
            &mut peers
        ));
        assert_eq!(peers.len(), 2);
        // Paquet répété : aucun changement, donc aucun recompute.
        assert!(!note_remote_arm(
            Some("@me:sion.test:PC"),
            "@me:sion.test:PORTABLE",
            true,
            &mut peers
        ));
        // Désarmement d'un pair, puis d'un inconnu : seul le premier change.
        assert!(note_remote_arm(
            Some("@me:sion.test:PC"),
            "@me:sion.test:PORTABLE",
            false,
            &mut peers
        ));
        assert!(!note_remote_arm(
            Some("@me:sion.test:PC"),
            "@me:sion.test:PORTABLE",
            false,
            &mut peers
        ));
        assert_eq!(peers, vec!["@bob:sion.test:PC".to_owned()]);
    }

    #[test]
    fn un_second_appareil_du_meme_compte_ne_compte_pas_comme_second_participant() {
        let peers = vec!["@me:sion.test:PORTABLE".to_owned()];
        assert_eq!(
            distinct_remote_users(Some("@me:sion.test:PC"), &peers),
            0,
            "même compte, autre appareil : même consentement"
        );
        // Deux comptes distincts, même si l'un a deux appareils.
        let peers = vec![
            "@me:sion.test:PORTABLE".to_owned(),
            "@bob:sion.test:PC".to_owned(),
            "@bob:sion.test:PORTABLE".to_owned(),
        ];
        assert_eq!(distinct_remote_users(Some("@me:sion.test:PC"), &peers), 1);
        // Deux comptes différents : le second participant est là.
        let peers = vec![
            "@bob:sion.test:PC".to_owned(),
            "@carol:sion.test:PC".to_owned(),
        ];
        assert_eq!(distinct_remote_users(Some("@me:sion.test:PC"), &peers), 2);
    }
}
