//! Local meeting transcription (desktop only).
//!
//! Architecture: each participant transcribes their OWN microphone locally —
//! per-speaker attribution comes for free and no audio ever leaves the
//! machine (the JS side publishes only the resulting text into the Matrix
//! room, encrypted when the room is).
//!
//! Pipeline (moteur natif) : le tap post-APM de `sion-native-audio` pousse le
//! micro traité en 16 kHz mono f32 (`transcription_tap`) → VAD Silero
//! (earshot en repli) segmente la parole (pre-roll + hangover) → whisper/parakeet
//! transcrit chaque segment fermé → `{"type":"segment",...}` JSON diffusé sur
//! le WebSocket local → le front publie un événement Matrix
//! `com.sion.transcript` dans le salon.
//!
//! Le WS reste aussi alimenté en PCM par le front pour `transcribeRef` (texte
//! de référence TTS d'un fichier) : ce mode crée un segmenter par connexion,
//! le mode natif utilise le segmenter global du tap.
//!
//! Mute : le tap est coupé dans le callback audio (`mic_enabled=false`) et le
//! segment en cours est fermé au prochain poll pour ne rien perdre avant la
//! coupure. Rien de muet n'atteint le modèle.
//!
//! The WS server boots once and lives for the process (same pattern as
//! `system_audio.rs`); the engine (model in RAM) starts/stops with
//! `transcribe_start`/`transcribe_stop` so the ~200 MB–1 GB model is only
//! resident during a meeting.

#![cfg(not(target_os = "android"))]

use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use transcribe_cpp::{
    CancelToken, Model, RunExtension, RunOptions, SessionOptions, TimestampKind, WhisperRunOptions,
};
use tungstenite::Message;

const SAMPLE_RATE: usize = 16_000;
mod vad;
/// Silero scores 512 samples (32 ms); earshot fallback scores two 16 ms frames.
const VAD_FRAME: usize = vad::FRAME_SAMPLES;
/// Speech kept before the trigger frame so word onsets aren't clipped.
const PRE_ROLL_MS: usize = 300;
/// Continuous non-speech that closes a segment.
const HANGOVER_MS: usize = 700;
/// Hard cap per segment — long monologues are split and transcribed in
/// slices so the transcript stays "live" instead of arriving at the end.
const MAX_SEGMENT_MS: usize = 12_000;
/// Past this length a short pause already closes the segment, so a monologue
/// is split between two words instead of mid-word at `MAX_SEGMENT_MS`.
const SOFT_SEGMENT_MS: usize = 8_000;
/// Pause that closes a segment longer than `SOFT_SEGMENT_MS` (a breath).
const SOFT_PAUSE_MS: usize = 200;

/// When an open segment must be closed and transcribed.
fn segment_complete(segment_ms: usize, silence_ms: usize) -> bool {
    silence_ms >= HANGOVER_MS
        || segment_ms >= MAX_SEGMENT_MS
        || (segment_ms >= SOFT_SEGMENT_MS && silence_ms >= SOFT_PAUSE_MS)
}
/// Segments with less accumulated speech than this are dropped: too short to
/// transcribe reliably, and the main source of hallucinated punctuation.
const MIN_SPEECH_MS: usize = 350;

static WS_PORT: AtomicU16 = AtomicU16::new(0);
static ENGINE_RUNNING: AtomicBool = AtomicBool::new(false);
static VAD_MODEL_PATH: Mutex<Option<std::path::PathBuf>> = Mutex::new(None);
/// Micro non muet pendant une session native (mis à jour par `voice_engine`).
static NATIVE_MIC_ENABLED: AtomicBool = AtomicBool::new(false);
/// Flag d'arrêt du thread d'ingestion natif (None = pas de session native).
static NATIVE_INGEST_STOP: Mutex<Option<std::sync::Arc<AtomicBool>>> = Mutex::new(None);
static NATIVE_INGEST_THREAD: Mutex<Option<thread::JoinHandle<()>>> = Mutex::new(None);
static ENGINE_CANCEL: Mutex<Option<CancelToken>> = Mutex::new(None);
static ENGINE_THREAD: Mutex<Option<thread::JoinHandle<()>>> = Mutex::new(None);
/// Serialize the full start/stop lifecycle outside audio callbacks.
static ENGINE_LIFECYCLE: Mutex<()> = Mutex::new(());
static NATIVE_MODE: AtomicBool = AtomicBool::new(false);
/// Jobs (closed speech segments) from the segmenter to the whisper worker.
static SEG_TX: Mutex<Option<SyncSender<SegJob>>> = Mutex::new(None);
/// Outgoing JSON lines, one sender per connected WS client (broadcast).
struct OutputClients {
    status: Option<String>,
    senders: Vec<SyncSender<String>>,
}
static OUTPUT: Mutex<OutputClients> = Mutex::new(OutputClients {
    status: None,
    senders: Vec::new(),
});

struct SegJob {
    samples: Vec<f32>,
    t0_ms: u64,
    t1_ms: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn broadcast_json(line: &str) {
    OUTPUT
        .lock()
        .unwrap()
        .senders
        .retain(|tx| tx.try_send(line.to_string()).is_ok());
}

fn broadcast_status(line: &str) {
    let mut output = OUTPUT.lock().unwrap();
    output.status = Some(line.to_string());
    output
        .senders
        .retain(|tx| tx.try_send(line.to_string()).is_ok());
}

pub fn subscribe_output() -> Receiver<String> {
    let (tx, rx) = std::sync::mpsc::sync_channel(32);
    let mut output = OUTPUT.lock().unwrap();
    // The model may be ready before the frontend opens its WebSocket.
    if let Some(status) = output.status.as_ref() {
        let _ = tx.try_send(status.clone());
    }
    output.senders.push(tx);
    rx
}

// ---------------------------------------------------------------------------
// Segmenter: VAD state machine turning a continuous 16 kHz stream into
// discrete speech segments. One instance per WS connection, fed on the WS
// reader thread, outside the real-time audio callback.
// ---------------------------------------------------------------------------

struct Segmenter {
    /// Keep this segmenter attached to its own worker across engine restarts.
    tx: Option<SyncSender<SegJob>>,
    vad: vad::SpeechDetector,
    /// Samples not yet forming a full VAD frame.
    pending: Vec<f32>,
    /// Rolling pre-roll kept while idle.
    pre_roll: Vec<f32>,
    /// Current open segment (empty = idle).
    segment: Vec<f32>,
    /// Consecutive non-speech duration inside an open segment.
    silence_ms: usize,
    /// Accumulated speech duration inside the open segment.
    speech_ms: usize,
    /// Wall-clock at segment open.
    t0_ms: u64,
}

impl Segmenter {
    fn new() -> Self {
        Self::with_sender(SEG_TX.lock().unwrap().clone())
    }

    fn with_sender(tx: Option<SyncSender<SegJob>>) -> Self {
        let vad_path = VAD_MODEL_PATH
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        Self {
            tx,
            vad: vad::SpeechDetector::new(vad_path.as_deref()),
            pending: Vec::with_capacity(VAD_FRAME * 4),
            pre_roll: Vec::with_capacity(PRE_ROLL_MS * SAMPLE_RATE / 1000),
            segment: Vec::new(),
            silence_ms: 0,
            speech_ms: 0,
            t0_ms: 0,
        }
    }

    fn feed(&mut self, samples: &[f32]) {
        self.pending.extend_from_slice(samples);
        while self.pending.len() >= VAD_FRAME {
            let frame: Vec<f32> = self.pending.drain(..VAD_FRAME).collect();
            self.process_frame(&frame);
        }
    }

    fn process_frame(&mut self, frame: &[f32]) {
        let is_speech = self.vad.predict(frame, !self.segment.is_empty());
        let frame_ms = VAD_FRAME * 1000 / SAMPLE_RATE;

        if self.segment.is_empty() {
            if is_speech {
                // Open a segment starting with the pre-roll context.
                self.t0_ms =
                    now_ms().saturating_sub(self.pre_roll.len() as u64 * 1000 / SAMPLE_RATE as u64);
                self.segment = std::mem::take(&mut self.pre_roll);
                self.segment.extend_from_slice(frame);
                self.silence_ms = 0;
                self.speech_ms = frame_ms;
            } else {
                // Idle: maintain the rolling pre-roll window.
                self.pre_roll.extend_from_slice(frame);
                let max = PRE_ROLL_MS * SAMPLE_RATE / 1000;
                if self.pre_roll.len() > max {
                    let excess = self.pre_roll.len() - max;
                    self.pre_roll.drain(..excess);
                }
            }
            return;
        }

        // Segment open.
        self.segment.extend_from_slice(frame);
        if is_speech {
            self.silence_ms = 0;
            self.speech_ms += frame_ms;
        } else {
            self.silence_ms += frame_ms;
        }

        let seg_ms = self.segment.len() * 1000 / SAMPLE_RATE;
        if segment_complete(seg_ms, self.silence_ms) {
            self.close_segment();
        }
    }

    /// Close and ship the current segment (no-op when idle). Also invoked by
    /// the JS `flush` control message on mute, so speech right before the
    /// mute still gets transcribed.
    fn close_segment(&mut self) {
        if self.segment.is_empty() {
            return;
        }
        let samples = std::mem::take(&mut self.segment);
        let speech_ms = self.speech_ms;
        self.speech_ms = 0;
        self.silence_ms = 0;
        self.pre_roll.clear();

        if speech_ms < MIN_SPEECH_MS {
            return; // breath / keyboard click — not worth an inference
        }
        let t1 = now_ms();
        let job = SegJob {
            samples,
            t0_ms: self.t0_ms,
            t1_ms: t1,
        };
        if let Some(tx) = self.tx.as_ref() {
            // Bounded queue: if whisper falls behind (undersized machine),
            // drop THIS segment rather than
            // ballooning memory — the transcript loses a sentence instead of
            // the app dying. try_send keeps the audio thread non-blocking.
            match tx.try_send(job) {
                Ok(()) | Err(TrySendError::Disconnected(_)) => {}
                Err(TrySendError::Full(_)) => {
                    log::warn!("[Sion][transcribe] worker backlog full — dropping a segment");
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Whisper worker: owns the model, consumes segments, emits JSON.
// ---------------------------------------------------------------------------

/// Junk whisper reliably hallucinates on borderline audio. A segment whose
/// text contains one of these (case-insensitive) is discarded.
const HALLUCINATION_MARKERS: &[&str] = &[
    "amara.org",
    "sous-titres",
    "sous-titrage",
    "merci d'avoir regard",
    "abonnez-vous",
    "subtitles by",
    "thanks for watching",
    "[musique]",
    "[music]",
    "♪",
];

fn looks_hallucinated(text: &str) -> bool {
    let lower = text.to_lowercase();
    if !lower.chars().any(|c| c.is_alphanumeric()) {
        return true;
    }
    HALLUCINATION_MARKERS.iter().any(|m| lower.contains(m))
}

fn json_escape(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Enregistre les modules de calcul avant tout chargement de modèle.
///
/// La construction en `dynamic-backends` compile une variante du noyau CPU par
/// palier SIMD et les livre en bibliothèques séparées : sans cet appel, aucun
/// périphérique n'est enregistré et le chargement échoue sur « backend error
/// (status 8) ». `init_backends_default` résout lui-même le dossier de
/// libtranscribe, où le build les dépose.
///
/// L'appel est idempotent mais NON rejouable dans le même processus, d'où le
/// `Once` — et c'est un no-op en construction statique.
fn ensure_backends() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| match transcribe_cpp::init_backends_default() {
        Ok(()) => log::info!(
            "[Sion][transcribe] backends enregistrés ({} périphérique(s))",
            transcribe_cpp::device_count()
        ),
        Err(e) => log::error!("[Sion][transcribe] init_backends_default: {e}"),
    });
}

fn asr_worker(model_path: String, lang: String, rx: Receiver<SegJob>, cancel: CancelToken) {
    ensure_backends();
    let model = match Model::load(&model_path) {
        Ok(m) => m,
        Err(e) => {
            if cancel.is_cancelled() {
                return;
            }
            log::error!("[Sion][transcribe] model load failed: {e}");
            broadcast_status(&format!(
                "{{\"type\":\"error\",\"message\":{}}}",
                json_escape(&format!("model load failed: {e}"))
            ));
            if !cancel.is_cancelled() {
                ENGINE_RUNNING.store(false, Ordering::Relaxed);
            }
            return;
        }
    };
    let threads = thread::available_parallelism()
        .map(|n| n.get().min(4))
        .unwrap_or(4) as i32;
    let mut session = match model.session_with(&SessionOptions {
        n_threads: threads,
        ..Default::default()
    }) {
        Ok(s) => s,
        Err(e) => {
            log::error!("[Sion][transcribe] session init failed: {e}");
            if !cancel.is_cancelled() {
                broadcast_status(&format!(
                    "{{\"type\":\"error\",\"message\":{}}}",
                    json_escape(&format!("session init failed: {e}"))
                ));
                ENGINE_RUNNING.store(false, Ordering::Relaxed);
            }
            return;
        }
    };
    session.set_cancel_token(&cancel);
    if cancel.is_cancelled() {
        return;
    }

    // Options shared by every run. Text-only output (timestamps come from
    // our own segmenter's wall clock). The language hint and the decode
    // knobs are whisper-family-specific — parakeet & friends are inherently
    // multilingual with their own defaults, so they get plain options.
    let is_whisper = model_path.to_lowercase().contains("whisper");
    let mut opts = RunOptions {
        timestamps: TimestampKind::None,
        ..Default::default()
    };
    if is_whisper {
        if lang != "auto" {
            opts.language = Some(lang.clone());
        }
        // Independent segments: conditioning on previous tokens makes one
        // hallucination snowball into the following segments.
        opts.family = Some(RunExtension::Whisper(WhisperRunOptions {
            condition_on_prev_tokens: Some(false),
            ..Default::default()
        }));
    }
    log::info!("[Sion][transcribe] model ready ({model_path}), lang={lang}, threads={threads}, whisper={is_whisper}");
    broadcast_status("{\"type\":\"ready\"}");

    loop {
        let job = match rx.recv_timeout(Duration::from_millis(300)) {
            Ok(j) => j,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if cancel.is_cancelled() || !ENGINE_RUNNING.load(Ordering::Relaxed) {
                    break;
                }
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if cancel.is_cancelled() || !ENGINE_RUNNING.load(Ordering::Relaxed) {
            break;
        }

        let seg_secs = job.samples.len() as f32 / SAMPLE_RATE as f32;
        let started = std::time::Instant::now();
        let text = match session.run(&job.samples, &opts) {
            Ok(res) => res.text.trim().to_string(),
            Err(e) => {
                log::warn!("[Sion][transcribe] inference failed: {e}");
                continue;
            }
        };
        if cancel.is_cancelled() {
            break;
        }
        log::info!(
            "[Sion][transcribe] {:.1}s audio → {} chars in {} ms",
            seg_secs,
            text.len(),
            started.elapsed().as_millis()
        );
        if text.is_empty() || looks_hallucinated(&text) {
            continue;
        }
        broadcast_json(&format!(
            "{{\"type\":\"segment\",\"text\":{},\"t0\":{},\"t1\":{}}}",
            json_escape(&text),
            job.t0_ms,
            job.t1_ms
        ));
    }
    log::info!("[Sion][transcribe] worker stopped, model unloaded");
}

// ---------------------------------------------------------------------------
// WebSocket server (boot once, lives for the process).
// ---------------------------------------------------------------------------

fn ensure_ws_server() {
    if WS_PORT.load(Ordering::Relaxed) != 0 {
        return;
    }
    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(e) => {
            log::error!("[Sion][transcribe] WS bind failed: {e}");
            return;
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    WS_PORT.store(port, Ordering::Relaxed);
    log::info!("[Sion][transcribe] WS server on 127.0.0.1:{port}");

    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_nodelay(true);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            let Ok(mut ws) = tungstenite::accept(stream) else {
                continue;
            };
            let (out_rx, mut input_tx) = {
                let _lifecycle = ENGINE_LIFECYCLE.lock().unwrap_or_else(|e| e.into_inner());
                (subscribe_output(), SEG_TX.lock().unwrap().clone())
            };
            log::info!("[Sion][transcribe] WS client connected");

            thread::spawn(move || {
                let _ = ws
                    .get_ref()
                    .set_read_timeout(Some(Duration::from_millis(20)));
                // A meeting output client does not need a second VAD.
                let mut segmenter: Option<Segmenter> = None;
                loop {
                    // Push whisper results queued for this client.
                    loop {
                        match out_rx.try_recv() {
                            Ok(line) => {
                                if ws.send(Message::Text(line.into())).is_err() {
                                    return;
                                }
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty) => break,
                            Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                        }
                    }
                    match ws.read() {
                        Ok(Message::Binary(data)) => {
                            if !ENGINE_RUNNING.load(Ordering::Relaxed)
                                || NATIVE_MODE.load(Ordering::Acquire)
                            {
                                continue;
                            }
                            // Mono 16 kHz f32le from a file, never from another microphone.
                            let samples: Vec<f32> = data
                                .chunks_exact(4)
                                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                                .collect();
                            segmenter
                                .get_or_insert_with(|| Segmenter::with_sender(input_tx.take()))
                                .feed(&samples);
                        }
                        Ok(Message::Text(t)) => {
                            // End of file: retain the final phrase.
                            if t.as_str().contains("flush") {
                                if let Some(segmenter) = segmenter.as_mut() {
                                    segmenter.close_segment();
                                }
                            }
                        }
                        Ok(Message::Ping(data)) => {
                            let _ = ws.send(Message::Pong(data));
                        }
                        Ok(Message::Close(_)) => return,
                        Err(tungstenite::Error::Io(ref e))
                            if e.kind() == std::io::ErrorKind::WouldBlock
                                || e.kind() == std::io::ErrorKind::TimedOut => {}
                        Err(_) => return,
                        _ => {}
                    }
                }
            });
        }
    });
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

/// Démarre l'ingestion du tap micro natif : le post-APM de
/// `sion-native-audio` alimente le segmenter global, dont les résultats
/// partent sur le WS (sortie `ready`/`segment`). `mic_enabled` reflète l'état
/// au démarrage (armement muet = tap fermé jusqu'au prochain unmute).

pub fn start_native(
    model_path: String,
    lang: String,
    mic_enabled: bool,
    vad_path: Option<std::path::PathBuf>,
) -> Result<u16, String> {
    let _lifecycle = ENGINE_LIFECYCLE.lock().unwrap_or_else(|e| e.into_inner());
    start_native_locked(model_path, lang, mic_enabled, vad_path).map(|(port, _output)| port)
}

/// Démarre l'ingestion native pour un client **direct** (GPUI) et rend, dans
/// la même section de cycle de vie, le récepteur de sortie du moteur qui vient
/// d'être installé.
///
/// `start_engine_locked` arrête le moteur précédent et vide `OUTPUT.senders` :
/// un abonnement pris **avant** ce démarrage est donc détruit et son lecteur
/// sort aussitôt sur `Disconnected`. Ici l'abonnement est pris après l'arrêt
/// et l'installation, sous `ENGINE_LIFECYCLE`, donc le récepteur appartient
/// bien au moteur rendu. Le statut `ready`/`error` diffusé plus tard est mis
/// en cache par `broadcast_status` et rejoué par `subscribe_output` s'il est
/// arrivé avant l'abonnement.
///
/// La capture démarre **fermée** : l'appelant doit revalider salon, session et
/// consentement puis appeler `note_native_mic_enabled` avant d'ouvrir la
/// publication. Ce contrat est distinct de `start_native` (Tauri), inchangé.
pub fn start_native_with_output(
    model_path: String,
    lang: String,
    vad_path: Option<std::path::PathBuf>,
) -> Result<(u16, Receiver<String>), String> {
    let _lifecycle = ENGINE_LIFECYCLE.lock().unwrap_or_else(|e| e.into_inner());
    start_native_locked(model_path, lang, false, vad_path)
}

/// Corps commun de `start_native`/`start_native_with_output` : à appeler avec
/// `ENGINE_LIFECYCLE` déjà tenu. `mic_enabled` n'est exposé qu'au contrat
/// Tauri ; le client direct démarre toujours capture fermée.
fn start_native_locked(
    model_path: String,
    lang: String,
    mic_enabled: bool,
    vad_path: Option<std::path::PathBuf>,
) -> Result<(u16, Receiver<String>), String> {
    *VAD_MODEL_PATH.lock().unwrap_or_else(|e| e.into_inner()) = vad_path;
    let port = start_engine_locked(model_path, lang)?;
    // Abonnement APRÈS le stop/start : le démarrage a déjà vidé les anciens
    // diffuseurs, donc ce récepteur survit à l'installation du moteur.
    let output = subscribe_output();
    NATIVE_MODE.store(true, Ordering::Release);
    let rx = sion_native_audio::transcription_tap::subscribe();
    sion_native_audio::transcription_tap::enable();
    sion_native_audio::transcription_tap::set_mic_enabled(mic_enabled);
    NATIVE_MIC_ENABLED.store(mic_enabled, Ordering::Release);
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    *NATIVE_INGEST_STOP.lock().unwrap_or_else(|e| e.into_inner()) = Some(stop.clone());
    let handle = match thread::Builder::new()
        .name("sion-transcribe-native".into())
        .spawn(move || native_ingest_worker(rx, stop))
    {
        Ok(handle) => handle,
        Err(e) => {
            stop_engine_locked();
            return Err(format!("thread transcription: {e}"));
        }
    };
    *NATIVE_INGEST_THREAD
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(handle);
    log::info!(
        "[Sion][transcribe] ingestion native démarrée (micro={})",
        mic_enabled
    );
    Ok((port, output))
}

/// État micro pour le tap natif (appelé par `voice_engine` à chaque
/// mute/unmute/deafen). Le worker ferme le segment en cours au passage muet.
pub fn note_native_mic_enabled(enabled: bool) {
    // Coupe le forward immédiatement (callback audio) ET ferme le segment en
    // cours au prochain poll du worker.
    sion_native_audio::transcription_tap::set_mic_enabled(enabled);
    NATIVE_MIC_ENABLED.store(enabled, Ordering::Release);
}

/// Coupe le tap et arrête le thread d'ingestion natif (idempotent).
fn stop_native_ingest() {
    sion_native_audio::transcription_tap::disable();
    sion_native_audio::transcription_tap::set_mic_enabled(false);
    NATIVE_MIC_ENABLED.store(false, Ordering::Release);
    if let Some(stop) = NATIVE_INGEST_STOP
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    {
        stop.store(true, Ordering::Release);
    }
    sion_native_audio::transcription_tap::unsubscribe();
    if let Some(handle) = NATIVE_INGEST_THREAD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    {
        let _ = handle.join();
    }
}

/// Segmenter global du tap natif : rééchantillonné en 16 kHz par
/// `sion-native-audio`, il ferme le segment dès que le micro est coupé pour
/// transcrire la fin de phrase sans jamais voir l'audio muet.
fn native_ingest_worker(rx: Receiver<Vec<f32>>, stop: std::sync::Arc<AtomicBool>) {
    let mut segmenter = Segmenter::new();
    let mut mic_enabled = NATIVE_MIC_ENABLED.load(Ordering::Acquire);
    loop {
        if stop.load(Ordering::Acquire) {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(samples) => segmenter.feed(&samples),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let now = NATIVE_MIC_ENABLED.load(Ordering::Acquire);
        if mic_enabled && !now {
            segmenter.close_segment();
            segmenter.vad.reset();
        }
        mic_enabled = now;
    }
    segmenter.close_segment();
    log::info!("[Sion][transcribe] ingestion native arrêtée");
}

/// Start the transcription engine: boots the WS server if needed, loads the
/// model on a worker thread (a `ready` message is pushed over the WS when
/// loaded) and returns the WS port to stream audio to. Restarting with a
/// different model/lang stops the previous worker first.

pub fn start_engine(model_path: String, lang: String) -> Result<u16, String> {
    let _lifecycle = ENGINE_LIFECYCLE.lock().unwrap_or_else(|e| e.into_inner());
    start_engine_locked(model_path, lang)
}

fn start_engine_locked(model_path: String, lang: String) -> Result<u16, String> {
    // Un seul moteur à la fois : le mode natif et le mode fichier (transcribeRef)
    // partagent `SEG_TX`.
    if !std::path::Path::new(&model_path).exists() {
        return Err(format!("modèle introuvable: {model_path}"));
    }
    ensure_ws_server();
    let port = WS_PORT.load(Ordering::Relaxed);
    if port == 0 {
        return Err("serveur WS indisponible".into());
    }

    // Cancel and join the previous worker before loading another model.
    stop_engine_locked();

    // Bounded to a handful of pending segments (~1 min of speech max) —
    // see the try_send comment in `close_segment`.
    let (tx, rx) = std::sync::mpsc::sync_channel::<SegJob>(6);
    *SEG_TX.lock().unwrap() = Some(tx);
    ENGINE_RUNNING.store(true, Ordering::Relaxed);
    let cancel = CancelToken::new();
    *ENGINE_CANCEL.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
    let handle = match thread::Builder::new()
        .name("sion-transcribe-asr".into())
        .spawn(move || asr_worker(model_path, lang, rx, cancel))
    {
        Ok(handle) => handle,
        Err(e) => {
            stop_engine_locked();
            return Err(format!("thread ASR: {e}"));
        }
    };
    *ENGINE_THREAD.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
    Ok(port)
}

/// Stop the engine and unload the model. The WS server stays up (cheap) so a
/// later start reuses the same port.

pub fn shutdown() {
    let _lifecycle = ENGINE_LIFECYCLE.lock().unwrap_or_else(|e| e.into_inner());
    stop_engine_locked();
}

fn stop_engine_locked() {
    stop_native_ingest();
    ENGINE_RUNNING.store(false, Ordering::Relaxed);
    if let Some(cancel) = ENGINE_CANCEL
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    {
        cancel.cancel();
    }
    *SEG_TX.lock().unwrap() = None;
    if let Some(handle) = ENGINE_THREAD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    {
        let _ = handle.join();
    }
    NATIVE_MODE.store(false, Ordering::Release);
    // Open WebSockets belong to the engine that just stopped.
    let mut output = OUTPUT.lock().unwrap();
    output.status = None;
    output.senders.clear();
    log::info!("[Sion][transcribe] stop requested");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_monologue_is_cut_at_a_breath_before_the_hard_cap() {
        // Short phrases still wait for the full hangover.
        assert!(!segment_complete(3_000, SOFT_PAUSE_MS));
        assert!(segment_complete(3_000, HANGOVER_MS));
        // Past the soft length, a breath is enough.
        assert!(!segment_complete(SOFT_SEGMENT_MS, SOFT_PAUSE_MS - 1));
        assert!(segment_complete(SOFT_SEGMENT_MS, SOFT_PAUSE_MS));
        // Without any pause, the hard cap still bounds the segment.
        assert!(segment_complete(MAX_SEGMENT_MS, 0));
    }

    #[test]
    fn stop_joins_ingest_and_asr_and_releases_their_owners_repeatedly() {
        let _lifecycle = ENGINE_LIFECYCLE.lock().unwrap();
        stop_engine_locked();
        *VAD_MODEL_PATH.lock().unwrap() = None;
        for _ in 0..16 {
            let (tx, rx) = std::sync::mpsc::sync_channel::<SegJob>(6);
            *SEG_TX.lock().unwrap() = Some(tx);
            let cancel = CancelToken::new();
            *ENGINE_CANCEL.lock().unwrap() = Some(cancel.clone());
            ENGINE_RUNNING.store(true, Ordering::Release);
            let owner = std::sync::Arc::new(());
            let weak = std::sync::Arc::downgrade(&owner);
            *ENGINE_THREAD.lock().unwrap() = Some(thread::spawn(move || {
                let _owner = owner;
                while !cancel.is_cancelled() {
                    if rx.recv_timeout(Duration::from_millis(5)).is_err() {
                        continue;
                    }
                }
            }));
            let rx = sion_native_audio::transcription_tap::subscribe();
            sion_native_audio::transcription_tap::enable();
            let stop = std::sync::Arc::new(AtomicBool::new(false));
            let weak_stop = std::sync::Arc::downgrade(&stop);
            *NATIVE_INGEST_STOP.lock().unwrap() = Some(stop.clone());
            *NATIVE_INGEST_THREAD.lock().unwrap() =
                Some(thread::spawn(move || native_ingest_worker(rx, stop)));
            stop_engine_locked();
            assert!(
                weak.upgrade().is_none(),
                "le worker ASR doit être détruit avant le retour"
            );
            assert!(
                weak_stop.upgrade().is_none(),
                "le worker micro doit être détruit avant le retour"
            );
            assert!(ENGINE_THREAD.lock().unwrap().is_none());
            assert!(NATIVE_INGEST_THREAD.lock().unwrap().is_none());
            assert!(!ENGINE_RUNNING.load(Ordering::Acquire));
        }
    }

    #[test]
    fn late_listener_receives_ready_and_a_stalled_listener_is_bounded() {
        let _lifecycle = ENGINE_LIFECYCLE.lock().unwrap();
        stop_engine_locked();
        broadcast_status("{\"type\":\"ready\"}");
        let rx = subscribe_output();
        assert_eq!(rx.try_recv().unwrap(), "{\"type\":\"ready\"}");
        for _ in 0..100 {
            broadcast_json("segment");
        }
        assert_eq!(rx.try_iter().count(), 32);
        assert!(OUTPUT.lock().unwrap().senders.is_empty());
        stop_engine_locked();
    }

    #[test]
    fn an_old_segment_cannot_enter_a_replacement_workers_queue() {
        let _lifecycle = ENGINE_LIFECYCLE.lock().unwrap();
        stop_engine_locked();
        *VAD_MODEL_PATH.lock().unwrap() = None;
        let (old_tx, old_rx) = std::sync::mpsc::sync_channel(6);
        *SEG_TX.lock().unwrap() = Some(old_tx);
        let mut old = Segmenter::new();
        let (new_tx, new_rx) = std::sync::mpsc::sync_channel(6);
        *SEG_TX.lock().unwrap() = Some(new_tx);
        old.segment = vec![0.2; SAMPLE_RATE];
        old.speech_ms = 1000;
        old.close_segment();
        assert!(old_rx.try_recv().is_ok());
        assert!(new_rx.try_recv().is_err());
        stop_engine_locked();
    }

    /// Le bug de démarrage GPUI : `Session::start` s'abonnait **avant**
    /// `start_native`, dont le `stop_engine_locked` vide `OUTPUT.senders` ;
    /// le lecteur sortait aussitôt sur `Disconnected` et Parakeet tournait
    /// sans personne pour recevoir ses segments. La route directe rend le
    /// récepteur du moteur déjà installé, sous le même verrou de cycle de vie.
    #[test]
    fn direct_output_subscription_survives_a_restart_and_stays_bounded() {
        // Modèle existant mais invalide : le worker échoue vite et diffuse un
        // statut `error`, sans charger un vrai GGUF.
        let bad = std::env::temp_dir().join(format!(
            "sion-asr-invalid-lifecycle-{}.gguf",
            std::process::id()
        ));
        std::fs::write(&bad, b"not a gguf").unwrap();
        let model = bad.to_string_lossy().into_owned();

        shutdown();

        // Ancien ordre : l'abonnement est pris avant le démarrage. Le start
        // suivant le détruit — preuve rouge du symptôme observé.
        let old = subscribe_output();
        let port = start_engine(model.clone(), "fr".into()).expect("démarrage accepté");
        assert_ne!(port, 0);
        assert!(matches!(
            old.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));

        // Nouvelle route directe : récepteur pris après l'arrêt/installation.
        let (port, first) =
            start_native_with_output(model.clone(), "fr".into(), None).expect("démarrage direct");
        assert_ne!(port, 0);
        let status = first
            .recv_timeout(Duration::from_secs(20))
            .expect("le récepteur direct doit recevoir le statut du moteur");
        assert!(status.contains("\"error\""), "statut inattendu: {status}");

        // Deuxième démarrage : le récepteur du premier est détruit, celui du
        // second reçoit bien le statut du moteur qui vient d'être installé.
        let (_, second) =
            start_native_with_output(model, "fr".into(), None).expect("second démarrage");
        assert!(matches!(
            first.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
        let status = second
            .recv_timeout(Duration::from_secs(20))
            .expect("statut du second moteur");
        assert!(status.contains("\"error\""), "statut inattendu: {status}");

        // File bornée : un lecteur qui n'évacue pas ne bloque jamais le
        // moteur ; le diffuseur est retiré après 32 lignes en attente.
        for _ in 0..100 {
            broadcast_json("{\"type\":\"segment\",\"text\":\"x\",\"t0\":1,\"t1\":2}");
        }
        assert_eq!(second.try_iter().count(), 32);
        assert!(OUTPUT.lock().unwrap().senders.is_empty());

        shutdown();
        let _ = std::fs::remove_file(bad);
    }

    /// E2E local : `SION_TEST_ASR_MODEL` = GGUF, `SION_TEST_ASR_PCM` = f32le
    /// mono 48 kHz (ex. `espeak-ng` + ffmpeg). Vérifie que le tap natif →
    /// segmenter → ASR produit un segment. Ignoré par défaut (modèle lourd).
    #[test]
    #[ignore = "nécessite SION_TEST_ASR_MODEL et SION_TEST_ASR_PCM"]
    fn native_tap_end_to_end() {
        let model = std::env::var("SION_TEST_ASR_MODEL").expect("SION_TEST_ASR_MODEL");
        let pcm_path = std::env::var("SION_TEST_ASR_PCM").expect("SION_TEST_ASR_PCM");
        let bytes = std::fs::read(&pcm_path).expect("lecture PCM");
        let samples: Vec<f32> = bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        assert!(samples.len() > 48_000, "PCM trop court");

        let vad_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("resources/silero-vad-v6.2-F32.gguf");
        let port = start_native(model, "fr".into(), true, Some(vad_path)).expect("start");
        let (mut ws, _) =
            tungstenite::connect(format!("ws://127.0.0.1:{port}")).expect("connexion WS");
        if let tungstenite::stream::MaybeTlsStream::Plain(stream) = ws.get_ref() {
            stream
                .set_read_timeout(Some(Duration::from_secs(60)))
                .unwrap();
        }

        let mut ready = false;
        while !ready {
            match ws.read() {
                Ok(Message::Text(t)) => ready = t.contains("\"ready\""),
                Ok(_) => {}
                Err(e) => panic!("attente ready: {e}"),
            }
        }
        println!(
            "[test] moteur prêt, injection de {} éch. @48 kHz",
            samples.len()
        );

        for frame in samples.chunks(480) {
            if frame.len() == 480 {
                let scaled: Vec<f32> = frame.iter().map(|s| s * 32768.0).collect();
                sion_native_audio::transcription_tap::forward(&scaled);
            }
            // Use real-time pacing to avoid artificially saturating the tap channel.
            std::thread::sleep(Duration::from_millis(10));
        }
        // Fin d'élocution : le worker ferme le segment (hangover simulé).
        note_native_mic_enabled(false);

        let mut segment: Option<String> = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(90);
        while std::time::Instant::now() < deadline && segment.is_none() {
            match ws.read() {
                Ok(Message::Text(t)) => {
                    if t.contains("\"segment\"") {
                        segment = Some(t.to_string());
                    }
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(ref e))
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(e) => panic!("lecture segment: {e}"),
            }
        }
        shutdown();
        let segment = segment.expect("aucun segment transcrit");
        println!("[test] SEGMENT: {segment}");
    }
}
