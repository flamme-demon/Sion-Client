//! Local meeting transcription (desktop only).
//!
//! Each participant transcribes their OWN microphone locally: per-speaker
//! attribution comes for free and no audio ever leaves the machine. Only the
//! resulting text is published into the Matrix room (encrypted when the room is).
//!
//! Pipeline: the post-APM tap of `sion-native-audio` pushes the processed
//! microphone as 16 kHz mono f32 (`transcription_tap`) → Silero VAD (earshot as
//! a fallback) segments speech (pre-roll + hangover) → whisper/parakeet
//! transcribes each closed segment → one JSON line (`ready`, `error` or
//! `segment`) goes to the receiver returned by [`start`].
//!
//! Mute: the tap is cut inside the audio callback and the open segment is
//! closed at the next poll, so nothing said before the mute is lost and nothing
//! said after it reaches the model.
//!
//! The model (~200 MB to 1 GB of RAM) only lives between [`start`] and
//! [`shutdown`].

#![cfg(not(target_os = "android"))]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sion_native_audio::transcription_tap;
use transcribe_cpp::{
    CancelToken, Model, RunExtension, RunOptions, SessionOptions, TimestampKind, WhisperRunOptions,
};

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

/// Lines a stalled reader may leave pending before it is dropped.
const OUTPUT_QUEUE: usize = 32;

/// Microphone open during a session (updated at every mute/unmute/deafen).
static MIC_ENABLED: AtomicBool = AtomicBool::new(false);
/// The running engine. The lock serializes the whole start/stop lifecycle and
/// is never taken from an audio callback.
static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);

struct Engine {
    stop_ingest: Arc<AtomicBool>,
    ingest: thread::JoinHandle<()>,
    cancel: CancelToken,
    asr: thread::JoinHandle<()>,
}

impl Engine {
    /// Joins both workers: the model is unloaded when this returns.
    fn stop(self) {
        transcription_tap::disable();
        note_native_mic_enabled(false);
        self.stop_ingest.store(true, Ordering::Release);
        transcription_tap::unsubscribe();
        let _ = self.ingest.join();
        self.cancel.cancel();
        let _ = self.asr.join();
        log::info!("[Sion][transcribe] engine stopped");
    }
}

fn engine() -> MutexGuard<'static, Option<Engine>> {
    ENGINE.lock().unwrap_or_else(|e| e.into_inner())
}

struct SegJob {
    samples: Vec<f32>,
    t0_ms: u64,
    t1_ms: u64,
}

/// JSON lines for the reader of this engine. The queue is bounded and never
/// blocks: a reader that stops draining it is dropped.
struct Output(Option<SyncSender<String>>);

impl Output {
    fn send(&mut self, line: String) {
        if self.0.as_ref().is_some_and(|tx| tx.try_send(line).is_err()) {
            self.0 = None;
        }
    }

    fn error(&mut self, message: &str) {
        log::error!("[Sion][transcribe] {message}");
        self.send(serde_json::json!({ "type": "error", "message": message }).to_string());
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Segmenter: VAD state machine turning a continuous 16 kHz stream into
// discrete speech segments, fed on the ingest thread, outside the real-time
// audio callback.
// ---------------------------------------------------------------------------

struct Segmenter {
    tx: SyncSender<SegJob>,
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
    fn new(tx: SyncSender<SegJob>, vad_path: Option<&Path>) -> Self {
        Self {
            tx,
            vad: vad::SpeechDetector::new(vad_path),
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

    /// Closes and ships the current segment (no-op when idle). Also called on
    /// mute, so speech right before the mute still gets transcribed.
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
        // Bounded queue: when the model falls behind (undersized machine), drop
        // THIS segment rather than ballooning memory. The transcript loses a
        // sentence instead of the app dying.
        if let Err(TrySendError::Full(_)) = self.tx.try_send(job) {
            log::warn!("[Sion][transcribe] worker backlog full — dropping a segment");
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

/// Registers the compute modules before any model is loaded.
///
/// The `dynamic-backends` build compiles one CPU kernel variant per SIMD level
/// and ships them as separate libraries: without this call no device is
/// registered and loading fails with "backend error (status 8)".
/// `init_backends_default` finds the libtranscribe folder by itself.
///
/// It must not run twice in one process, hence the `Once`; it does nothing in a
/// static build.
fn ensure_backends() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| match transcribe_cpp::init_backends_default() {
        Ok(()) => log::info!(
            "[Sion][transcribe] backends registered ({} device(s))",
            transcribe_cpp::device_count()
        ),
        Err(e) => log::error!("[Sion][transcribe] init_backends_default: {e}"),
    });
}

fn asr_worker(
    model_path: String,
    lang: String,
    rx: Receiver<SegJob>,
    cancel: CancelToken,
    mut output: Output,
) {
    ensure_backends();
    let model = match Model::load(&model_path) {
        Ok(model) => model,
        Err(_) if cancel.is_cancelled() => return,
        Err(e) => return output.error(&format!("model load failed: {e}")),
    };
    let threads = thread::available_parallelism()
        .map(|n| n.get().min(4))
        .unwrap_or(4) as i32;
    let mut session = match model.session_with(&SessionOptions {
        n_threads: threads,
        ..Default::default()
    }) {
        Ok(session) => session,
        Err(_) if cancel.is_cancelled() => return,
        Err(e) => return output.error(&format!("session init failed: {e}")),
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
    output.send(serde_json::json!({ "type": "ready" }).to_string());

    loop {
        let job = match rx.recv_timeout(Duration::from_millis(300)) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) if !cancel.is_cancelled() => continue,
            Err(_) => break,
        };
        if cancel.is_cancelled() {
            break;
        }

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
            job.samples.len() as f32 / SAMPLE_RATE as f32,
            text.len(),
            started.elapsed().as_millis()
        );
        if text.is_empty() || looks_hallucinated(&text) {
            continue;
        }
        output.send(
            serde_json::json!({ "type": "segment", "text": text, "t0": job.t0_ms, "t1": job.t1_ms })
                .to_string(),
        );
    }
    log::info!("[Sion][transcribe] worker stopped, model unloaded");
}

// ---------------------------------------------------------------------------
// Lifecycle
// ---------------------------------------------------------------------------

/// Stops the previous engine, loads the model on a worker thread and returns
/// the output of the new one (`ready` or `error` once the model is loaded, then
/// one `segment` per closed phrase).
///
/// Capture starts **closed**: the caller checks the room, the session and the
/// consent again, then calls [`note_native_mic_enabled`].
pub fn start(
    model_path: String,
    lang: String,
    vad_path: Option<PathBuf>,
) -> Result<Receiver<String>, String> {
    if !Path::new(&model_path).exists() {
        return Err(format!("modèle introuvable: {model_path}"));
    }
    let mut engine = engine();
    if let Some(previous) = engine.take() {
        previous.stop();
    }

    let (output_tx, output) = sync_channel(OUTPUT_QUEUE);
    // A handful of pending segments, about one minute of speech at most.
    let (jobs_tx, jobs) = sync_channel::<SegJob>(6);
    let cancel = CancelToken::new();
    let asr = thread::Builder::new()
        .name("sion-transcribe-asr".into())
        .spawn({
            let cancel = cancel.clone();
            move || asr_worker(model_path, lang, jobs, cancel, Output(Some(output_tx)))
        })
        .map_err(|e| format!("thread ASR: {e}"))?;

    note_native_mic_enabled(false);
    let samples = transcription_tap::subscribe();
    transcription_tap::enable();
    let stop_ingest = Arc::new(AtomicBool::new(false));
    let ingest = thread::Builder::new()
        .name("sion-transcribe-native".into())
        .spawn({
            let stop = stop_ingest.clone();
            move || {
                ingest_worker(
                    &samples,
                    &stop,
                    Segmenter::new(jobs_tx, vad_path.as_deref()),
                )
            }
        });
    let ingest = match ingest {
        Ok(ingest) => ingest,
        Err(e) => {
            transcription_tap::disable();
            transcription_tap::unsubscribe();
            cancel.cancel();
            let _ = asr.join();
            return Err(format!("thread transcription: {e}"));
        }
    };
    *engine = Some(Engine {
        stop_ingest,
        ingest,
        cancel,
        asr,
    });
    log::info!("[Sion][transcribe] native ingest started");
    Ok(output)
}

/// Microphone state for the tap: the audio callback stops forwarding at once
/// and the ingest thread closes the open segment at its next poll.
pub fn note_native_mic_enabled(enabled: bool) {
    transcription_tap::set_mic_enabled(enabled);
    MIC_ENABLED.store(enabled, Ordering::Release);
}

/// Feeds the 16 kHz samples of the tap to the segmenter, and closes the open
/// segment as soon as the microphone is muted.
fn ingest_worker(rx: &Receiver<Vec<f32>>, stop: &AtomicBool, mut segmenter: Segmenter) {
    let mut mic_enabled = MIC_ENABLED.load(Ordering::Acquire);
    while !stop.load(Ordering::Acquire) {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(samples) => segmenter.feed(&samples),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let now = MIC_ENABLED.load(Ordering::Acquire);
        if mic_enabled && !now {
            segmenter.close_segment();
            segmenter.vad.reset();
        }
        mic_enabled = now;
    }
    segmenter.close_segment();
}

/// Stops the engine and unloads the model (no-op when idle).
pub fn shutdown() {
    if let Some(engine) = engine().take() {
        engine.stop();
    }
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
    fn a_stalled_reader_is_bounded_then_dropped() {
        let (tx, rx) = sync_channel(OUTPUT_QUEUE);
        let mut output = Output(Some(tx));
        for _ in 0..100 {
            output.send("segment".into());
        }
        assert!(output.0.is_none());
        assert_eq!(rx.try_iter().count(), OUTPUT_QUEUE);
    }

    #[test]
    fn a_phrase_open_at_mute_is_shipped() {
        let (tx, rx) = sync_channel(6);
        let mut segmenter = Segmenter::new(tx, None);
        segmenter.segment = vec![0.2; SAMPLE_RATE];
        segmenter.speech_ms = MIN_SPEECH_MS - 1;
        segmenter.close_segment();
        assert!(rx.try_recv().is_err(), "a breath is not worth an inference");
        segmenter.segment = vec![0.2; SAMPLE_RATE];
        segmenter.speech_ms = 1000;
        segmenter.close_segment();
        assert_eq!(rx.try_recv().unwrap().samples.len(), SAMPLE_RATE);
    }

    /// Each start replaces the engine, disconnects the previous reader and
    /// gives the status of the new engine to the new one.
    #[test]
    fn every_restart_disconnects_the_old_reader_and_reports_to_the_new_one() {
        // An existing but invalid model: the worker fails fast with an `error`
        // status, without loading a real GGUF.
        let bad =
            std::env::temp_dir().join(format!("sion-asr-invalid-{}.gguf", std::process::id()));
        std::fs::write(&bad, b"not a gguf").unwrap();
        let start = || start(bad.to_string_lossy().into_owned(), "fr".into(), None).expect("start");
        let mut previous: Option<Receiver<String>> = None;
        for _ in 0..3 {
            let output = start();
            if let Some(previous) = previous.take() {
                assert!(matches!(previous.try_iter().count(), 0 | 1));
                assert!(previous.recv().is_err());
            }
            let status = output
                .recv_timeout(Duration::from_secs(20))
                .expect("status of the engine just started");
            assert!(status.contains("\"error\""), "unexpected status: {status}");
            previous = Some(output);
        }
        shutdown();
        assert!(engine().is_none());
        assert!(previous.unwrap().recv().is_err());
        let _ = std::fs::remove_file(bad);
    }
}
