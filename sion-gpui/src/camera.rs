//! Capture caméra native du client GPUI.
//!
//! Reprend l'API publique de `src-tauri/src/camera_capture.rs` (`devices` et
//! `CameraCapture`) mais sans processus : la liste et le flux I420 viennent du
//! module `sion-video` (`sion_video_cameras_v1` / `sion_video_camera_v1`,
//! `libavdevice` v4l2 ou dshow). Les effets (`sion-camera-effects`) et la
//! publication LiveKit sont inchangés ; une seule image est en attente dans
//! `Latest` pour que le traitement ne retarde jamais la capture.
//!
//! Le fichier Tauri n'est ni modifié ni compilé ici : il garde son processus
//! `ffmpeg` pour le client Tauri.
use crate::sync_ext::LockExt;
use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use livekit::webrtc::video_frame::{VideoBuffer, native::VideoFrameBufferExt};
use livekit::webrtc::video_source::native::NativeVideoSource;
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::Instant;

pub const PREVIEW_KEY: &str = "camera:local-preview";
static SEQUENCE: AtomicU64 = AtomicU64::new(1);

/// Réveil coalescé de l'aperçu privé : le moteur l'appelle à chaque nouvelle
/// copie conforme mise dans le slot, et lors d'une invalidation (arrêt,
/// changement de capture, reconfiguration d'effets), jamais pour exposer une
/// trame brute, en attente ou en échec. L'UI s'y abonne au lieu de sonder à
/// intervalle fixe.
pub type PreviewNotify = Arc<dyn Fn() + Send + Sync>;

/// Convertit une image I420 (effets déjà appliqués) en `RenderImage` GPUI.
/// Utilisée par l'aperçu privé L2 et par la voie publique locale une fois la
/// piste publiée : une seule conversion, une seule convention de canaux.
pub fn preview_render_image(
    frame: PreviewFrame,
) -> Option<Arc<gpui::RenderImage>> {
    use livekit::webrtc::video_frame::{I420Buffer, VideoFormatType, native::VideoFrameBufferExt};
    if frame.width < 2 || frame.height < 2 {
        return None;
    }
    let expected = (frame.width * frame.height * 3 / 2) as usize;
    if frame.bytes.len() != expected {
        return None;
    }
    let mut buffer = I420Buffer::with_strides(
        frame.width,
        frame.height,
        frame.width,
        frame.width / 2,
        frame.width / 2,
    );
    let y = (frame.width * frame.height) as usize;
    let (dy, du, dv) = buffer.data_mut();
    dy.copy_from_slice(&frame.bytes[..y]);
    du.copy_from_slice(&frame.bytes[y..y + y / 4]);
    dv.copy_from_slice(&frame.bytes[y + y / 4..]);
    let mut rgba = vec![0; (frame.width * frame.height * 4) as usize];
    buffer.to_argb(
        VideoFormatType::ARGB,
        &mut rgba,
        frame.width * 4,
        frame.width as i32,
        frame.height as i32,
    );
    image::RgbaImage::from_raw(frame.width, frame.height, rgba)
        .map(|image| Arc::new(gpui::RenderImage::new(vec![image::Frame::new(image)])))
}

/// Dernière image réellement utilisable (I420, effets appliqués), conservée
/// pour l'aperçu privé de la future modale. Le port ne la convertit pas en
/// `RenderImage` ici : aucune image n'entre dans la carte `videos` partagée
/// tant que l'UI d'aperçu n'existe pas, donc aucun panneau/PiP ne peut
/// afficher la caméra locale.
#[allow(dead_code)] // Dimensions lues par la conversion `RenderImage` de l'UI L2.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewFrame {
    /// Copie partagée : le clone d'une frame par le consommateur ne recopie
    /// pas les plans I420 à 30 fps.
    pub bytes: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
    /// Numéro croissant de la copie d'aperçu dans cette capture. L'UI ne
    /// reconvertit une image que si ce numéro a changé.
    pub seq: u64,
    /// Révision des effets sous laquelle cette copie a été produite : une
    /// conversion qui se termine après une reconfiguration est rejetée.
    pub revision: u64,
    /// Instant de capture de la trame source, pour mesurer la latence de la
    /// voie d'aperçu sans horloge supplémentaire.
    pub captured: Instant,
}

/// Identité d'une copie d'aperçu, sans ses plans I420 : ce qu'il faut pour
/// décider si une conversion terminée peut encore être adoptée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewStamp {
    pub attempt: u64,
    pub seq: u64,
    pub revision: u64,
}

/// Règle d'admission d'une copie convertie, partagée par la tuile publique
/// locale et l'aperçu privé : la capture doit être la tentative courante, les
/// effets stables et de la même révision, le slot doit encore appartenir à
/// cette tentative/révision, et la copie doit être plus récente que la
/// dernière adoptée.
///
/// La séquence du slot peut avoir avancé : une conversion plus lente que la
/// source (30 im/s produites, 12,5 converties) n'est pas périmée pour autant.
/// Seule une copie d'un autre slot, d'une autre révision ou déjà adoptée est
/// refusée.
pub fn preview_admit(
    candidate: PreviewStamp,
    slot: Option<PreviewStamp>,
    last_seq: u64,
    attempt_current: bool,
    applying: bool,
    current_revision: u64,
) -> bool {
    if !attempt_current || applying || current_revision != candidate.revision {
        return false;
    }
    let Some(slot) = slot else {
        return false;
    };
    slot.attempt == candidate.attempt
        && slot.revision == candidate.revision
        && slot.seq >= candidate.seq
        && candidate.seq > last_seq
}

/// Tentative et séquence de référence pour adopter une copie : le moteur fait
/// foi même si l'UI n'a pas encore reçu l'événement d'état qui porte la
/// nouvelle tentative. Une copie d'une autre tentative repart de zéro ; une
/// rafale de la même tentative conserve la dernière séquence peinte.
pub fn preview_rebase(modal_attempt: u64, modal_seq_seen: u64, frame: PreviewStamp) -> (u64, u64) {
    if modal_attempt == frame.attempt {
        (modal_attempt, modal_seq_seen)
    } else {
        (frame.attempt, 0)
    }
}

/// Ce qu'une image est devenue. Une image non conforme n'est jamais poussée
/// dans la `NativeVideoSource` : le fond brut ne peut donc pas fuiter, ni en
/// aperçu, ni sur une piste déjà publiée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    /// Effets demandés mais pas encore prêts pour cette image.
    EffectsPending,
    EffectsFailed(String),
    /// Taille ou tampon invalide.
    Invalid,
}

/// Kept for the same API as the Tauri capture module; the GPUI voice surface
/// still builds its keys inline.
#[allow(dead_code)]
pub fn camera_key(identity: &str) -> String {
    format!("camera:{identity}")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraDevice {
    pub id: String,
    pub label: String,
    pub front: bool,
}

/// Cameras the native module can capture from. No process fallback: without
/// the module the settings page simply lists no camera and `toggle_camera`
/// reports the explicit error.
pub fn devices() -> Result<Vec<CameraDevice>, String> {
    let module = crate::video_loader::available()
        .ok_or_else(|| "Module vidéo natif indisponible : caméras inaccessibles".to_string())?;
    let listing = module
        .cameras()
        .map_err(|error| format!("Caméras indisponibles : {error}"))?;
    serde_json::from_value::<Vec<CameraDevice>>(listing)
        .map_err(|error| format!("Liste de caméras illisible : {error}"))
}

/// Device-side options for the module, from the same V4L2 mode probe the
/// Tauri client uses (fastest cadence first, then resolution, MJPEG wins ties).
#[cfg(target_os = "linux")]
fn capture_options(device: &CameraDevice) -> serde_json::Value {
    match sion_camera_effects::linux_camera::mode(&device.id) {
        Some(mode) => {
            log::info!(
                "[Sion][caméra] capture {} {}x{} à {:.1} im/s",
                mode.format,
                mode.width,
                mode.height,
                mode.fps
            );
            serde_json::json!({
                "input_format": mode.format,
                "width": mode.width,
                "height": mode.height,
                "fps": mode.fps,
            })
        }
        None => serde_json::json!({}),
    }
}

#[cfg(not(target_os = "linux"))]
fn capture_options(_device: &CameraDevice) -> serde_json::Value {
    serde_json::json!({})
}

pub struct CameraCapture {
    /// Première image **utilisable** (effets conformes) reçue. Jamais mis à
    /// vrai par un fil créé ou par une image de bootstrap.
    pub ready: Arc<AtomicBool>,
    pub error: Arc<Mutex<Option<String>>>,
    #[allow(dead_code)] // Conservé pour l'API de `camera_capture.rs` et les logs.
    pub device: CameraDevice,
    #[allow(dead_code)] // Idem : la sonde de 12 s part de la tentative, pas d'ici.
    pub started: Instant,
    /// Images brutes prises dans la file par le fil de traitement : distingue
    /// « le périphérique ne livre rien » de « les effets ne suivent pas ».
    pub frames: Arc<AtomicU64>,
    /// Dernière image utilisable, bornée à une copie (aperçu privé).
    pub preview: Arc<Mutex<Option<PreviewFrame>>>,
    token: u64,
    stopping: Arc<AtomicBool>,
    frames_queue: Arc<sion_camera_effects::latest::Latest<(Vec<u8>, Instant)>>,
    reader: Option<std::thread::JoinHandle<()>>,
    processor: Option<std::thread::JoinHandle<()>>,
}

impl CameraCapture {
    pub fn start(
        device: CameraDevice,
        source: NativeVideoSource,
        notify: PreviewNotify,
    ) -> Result<Self, String> {
        let module = crate::video_loader::available()
            .ok_or_else(|| "Module vidéo natif indisponible : caméra impossible".to_string())?;
        log::debug!(
            "[Sion][caméra] flux natif {}x{} à {} im/s",
            crate::video_loader::abi::CAMERA_WIDTH,
            crate::video_loader::abi::CAMERA_HEIGHT,
            crate::video_loader::abi::CAMERA_FPS
        );
        let options = capture_options(&device);
        let device_id = device.id.clone();
        let ready = Arc::new(AtomicBool::new(false));
        let stopping = Arc::new(AtomicBool::new(false));
        let error = Arc::new(Mutex::new(None));
        let frames_seen = Arc::new(AtomicU64::new(0));
        let preview = Arc::new(Mutex::new(None));
        let err = error.clone();
        let processor_error = error.clone();
        let token = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let frames = Arc::new(sion_camera_effects::latest::Latest::<
            (Vec<u8>, Instant),
        >::default());
        let queue = frames.clone();
        let first = ready.clone();
        let stopped = stopping.clone();
        let seen = frames_seen.clone();
        let preview_slot = preview.clone();
        let mut notified = false;
        let processor = match std::thread::Builder::new()
            .name("sion-camera-effects".into())
            .spawn(move || {
                let control = crate::camera_effects::control();
                let mut effects = sion_camera_effects::Processor::new(control.clone());
                let mut count = 0u32;
                let mut preview_seq = 0u64;
                let mut preview_revision = control.revision();
                let mut preview_shown = false;
                let mut since = Instant::now();
                let mut fps = 0.0;
                while let Some((bytes, captured)) = queue.take() {
                    if stopped.load(Ordering::Acquire) {
                        break;
                    }
                    // Une nouvelle configuration d'effets (préparation ou
                    // commit) invalide la copie précédente : elle est retirée
                    // avant tout nouveau traitement, pour qu'aucune trame
                    // brute ou ancien rendu ne reste exposé pendant la
                    // préparation.
                    let revision_now = control.revision();
                    if control.applying() || revision_now != preview_revision {
                        preview_revision = revision_now;
                        if preview_shown {
                            let cleared = {
                                let mut slot = preview_slot.lock_or_recover();
                                slot.take().is_some()
                            };
                            preview_shown = false;
                            if cleared {
                                notify();
                            }
                        }
                    }
                    seen.fetch_add(1, Ordering::Relaxed);
                    let start = Instant::now();
                    let queue_ms = captured.elapsed().as_secs_f32() * 1000.0;
                    let mut preview_frame = None;
                    // Révision lue avant le traitement : si une reconfiguration
                    // suit l'envoi, la copie garde l'ancienne révision et la
                    // tuile la rejette au lieu d'afficher un ancien rendu.
                    let frame_revision = revision_now;
                    let delivery = deliver_i420(
                        &source,
                        &bytes,
                        crate::video_loader::abi::CAMERA_WIDTH,
                        crate::video_loader::abi::CAMERA_HEIGHT,
                        0,
                        &mut effects,
                        &control,
                        Some(&mut preview_frame),
                    );
                    match &delivery {
                        Delivery::Sent => {
                            // Première image utilisable seulement : effets
                            // conformes et image réelle. Le module natif ne
                            // livre que des images décodées ; aucun seuil de
                            // luminance ne décide à sa place.
                            first.store(true, Ordering::Release);
                            if let Some(frame) = preview_frame {
                                preview_seq += 1;
                                store_preview(
                                    &preview_slot,
                                    &notify,
                                    frame,
                                    preview_seq,
                                    frame_revision,
                                    captured,
                                );
                                preview_shown = true;
                            }
                        }
                        Delivery::EffectsPending => {
                            first.store(false, Ordering::Release);
                        }
                        Delivery::EffectsFailed(message) => {
                            first.store(false, Ordering::Release);
                            *processor_error
                                .lock()
                                .unwrap_or_else(|error| error.into_inner()) =
                                Some(message.clone());
                            // Un échec d'effets doit arrêter la tentative sans
                            // attendre la sonde de 12 s ; une seule annonce.
                            if !notified {
                                notified = true;
                                std::thread::spawn(move || crate::voice::camera_failed(token));
                            }
                        }
                        Delivery::Invalid => {
                            first.store(false, Ordering::Release);
                        }
                    }
                    count += 1;
                    if since.elapsed().as_secs_f32() >= 1.0 {
                        fps = count as f32 / since.elapsed().as_secs_f32();
                        count = 0;
                        since = Instant::now();
                    }
                    {
                        let mut status =
                            control.status.lock().unwrap_or_else(|error| error.into_inner());
                        status.capture_ms = start.elapsed().as_secs_f32() * 1000.0;
                        status.queue_ms = queue_ms;
                        status.fps = fps;
                        status.dropped_frames = queue.dropped();
                    }
                    queue.recycle((bytes, captured));
                }
            }) {
            Ok(processor) => processor,
            Err(error) => {
                frames.close();
                return Err(format!("Traitement caméra : {error}"));
            }
        };
        let queue = frames.clone();
        let stopped = stopping.clone();
        let reader = match std::thread::Builder::new()
            .name("sion-camera-read".into())
            .spawn(move || {
                let mut spare: Option<Vec<u8>> = None;
                let result = module.camera(&device_id, &options, &stopped, |frame| {
                    let mut bytes = spare.take().unwrap_or_default();
                    bytes.clear();
                    bytes.extend_from_slice(frame.bytes);
                    spare = queue.push((bytes, Instant::now())).map(|(bytes, _)| bytes);
                    true
                });
                queue.close();
                if !stopped.load(Ordering::Acquire) {
                    // Same short error the former stderr reader kept: one
                    // line, bounded, never a growing log in memory.
                    let message = match result {
                        Err(error) => format!("{error:#}"),
                        Ok(()) => String::new(),
                    };
                    let message = if message.trim().is_empty() {
                        "La caméra a cessé de transmettre.".to_string()
                    } else {
                        message.chars().take(300).collect()
                    };
                    *err.lock_or_recover() = Some(message);
                    std::thread::spawn(move || crate::voice::camera_failed(token));
                }
            }) {
            Ok(reader) => reader,
            Err(error) => {
                stopping.store(true, Ordering::Release);
                frames.close();
                let _ = processor.join();
                return Err(format!("Capture caméra : {error}"));
            }
        };
        Ok(Self {
            ready,
            error,
            device,
            started: Instant::now(),
            frames: frames_seen,
            preview,
            token,
            stopping,
            frames_queue: frames,
            reader: Some(reader),
            processor: Some(processor),
        })
    }

    pub fn matches_token(&self, token: u64) -> bool {
        self.token == token
    }

    /// Drapeau d'arrêt partagé : l'intention de fermeture le lève
    /// immédiatement, sans attendre la boucle de commandes ni le `Drop`.
    pub fn stopping_handle(&self) -> Arc<AtomicBool> {
        self.stopping.clone()
    }

    /// Coupe la lecture et le traitement au plus vite. La libération des fils
    /// et du nœud V4L2 reste faite par `Drop`, sur la tâche d'arrêt.
    pub fn request_stop(&self) {
        self.stopping.store(true, Ordering::Release);
        self.frames_queue.close();
    }
}

impl Drop for CameraCapture {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        // The reader closes the queue on its own way out; closing again is
        // harmless and also covers a panicked reader.
        self.frames_queue.close();
        if let Some(processor) = self.processor.take() {
            let _ = processor.join();
        }
    }
}

/// Une frame n'est envoyable que si la configuration n'a pas changé depuis
/// l'instantané pris avant le traitement **et** qu'aucune configuration n'est
/// en cours de préparation (révision stable mais snapshot encore ancien).
fn frame_config_is_current(revision: u64, control: &sion_camera_effects::Control) -> bool {
    !control.applying() && control.revision() == revision
}

pub fn deliver_i420(
    source: &NativeVideoSource,
    bytes: &[u8],
    width: u32,
    height: u32,
    rotation: i32,
    effects: &mut sion_camera_effects::Processor,
    control: &Arc<sion_camera_effects::Control>,
    mut preview: Option<&mut Option<PreviewFrame>>,
) -> Delivery {
    if width < 2 || height < 2 || width > 1920 || height > 1920 || width % 2 != 0 || height % 2 != 0
    {
        return Delivery::Invalid;
    }
    let y = (width * height) as usize;
    if bytes.len() != y * 3 / 2 {
        return Delivery::Invalid;
    }
    let mut buffer = I420Buffer::with_strides(width, height, width, width / 2, width / 2);
    let (dy, du, dv) = buffer.data_mut();
    dy.copy_from_slice(&bytes[..y]);
    du.copy_from_slice(&bytes[y..y + y / 4]);
    dv.copy_from_slice(&bytes[y + y / 4..]);
    // Appliquer la rotation aux pixels : le rendu natif lit les plans I420.
    if rotation == 90 || rotation == 180 || rotation == 270 {
        let (rw, rh) = if rotation == 180 {
            (width, height)
        } else {
            (height, width)
        };
        let mut rotated = I420Buffer::with_strides(rw, rh, rw, rw / 2, rw / 2);
        let (ry, ru, rv) = rotated.data_mut();
        let (sy, su, sv) = buffer.data();
        for (src, dst, w, h) in [
            (sy, ry, width as usize, height as usize),
            (su, ru, width as usize / 2, height as usize / 2),
            (sv, rv, width as usize / 2, height as usize / 2),
        ] {
            for y in 0..h {
                for x in 0..w {
                    let index = match rotation {
                        90 => x * h + h - 1 - y,
                        180 => (h - 1 - y) * w + w - 1 - x,
                        _ => (w - 1 - x) * h + y,
                    };
                    dst[index] = src[y * w + x];
                }
            }
        }
        buffer = rotated;
    }
    // Révision lue AVANT toute décision : si la configuration change pendant
    // le traitement (ou entre l'instantané « effets actifs » et l'envoi), la
    // frame a pu être calculée avec une autre configuration. Elle est alors
    // retenue pour cette image, jamais envoyée telle quelle. Une préparation
    // en cours (fond décodé hors verrou) retient aussi la frame : la révision
    // n'a pas encore bougé, mais le snapshot lu est déjà périmé.
    if control.applying() {
        return Delivery::EffectsPending;
    }
    let revision = control.revision();
    if effects.enabled() {
        use livekit::webrtc::video_frame::VideoFormatType;
        // Réduire les plans YUV en SIMD avant la conversion RGBA ; le
        // détourage ne travaille déjà que sur un côté de 640 pixels.
        let scale = (640.0 / buffer.width().max(buffer.height()) as f32).min(1.0);
        let (w, h) = (
            ((buffer.width() as f32 * scale) as u32 / 2 * 2).max(2),
            ((buffer.height() as f32 * scale) as u32 / 2 * 2).max(2),
        );
        if (w, h) != (buffer.width(), buffer.height()) {
            buffer = buffer.scale(w as i32, h as i32);
        }
        let (width, height) = (buffer.width(), buffer.height());
        let mut rgba = vec![0; (width * height * 4) as usize];
        buffer.to_argb(
            VideoFormatType::ABGR,
            &mut rgba,
            width * 4,
            width as i32,
            height as i32,
        );
        let Some(image) = sion_camera_effects::RgbaImage::from_raw(width, height, rgba) else {
            return Delivery::Invalid;
        };
        let processed = effects.process(image);
        // Statut et révision sont relus ensemble : une reconfiguration qui a
        // remplacé la configuration avant cette lecture a un numéro différent
        // et rejette l'image, même si `process` a rendu un fond de secours.
        let (ready, error) = {
            let status = control.status.lock_or_recover();
            (status.ready, status.error.clone())
        };
        if !frame_config_is_current(revision, control) {
            return Delivery::EffectsPending;
        }
        let (w, h) = processed.dimensions();
        let mut output = I420Buffer::with_strides(w, h, w, w / 2, w / 2);
        let (oy, ou, ov) = output.data_mut();
        livekit::webrtc::native::yuv_helper::abgr_to_i420(
            processed.as_raw(),
            w * 4,
            oy,
            w,
            ou,
            w / 2,
            ov,
            w / 2,
            w as i32,
            h as i32,
        );
        buffer = output;
        match crate::camera_state::frame_decision(true, ready, error.as_deref()) {
            crate::camera_state::FrameDecision::Send => {}
            crate::camera_state::FrameDecision::EffectsPending => return Delivery::EffectsPending,
            crate::camera_state::FrameDecision::EffectsFailed(message) => {
                return Delivery::EffectsFailed(message);
            }
        }
    } else if !frame_config_is_current(revision, control) {
        // Les effets viennent d'être activés pendant l'instantané : cette
        // image brute ne doit pas partir sous la nouvelle configuration.
        return Delivery::EffectsPending;
    }
    if !frame_config_is_current(revision, control) {
        return Delivery::EffectsPending;
    }
    if let Some(slot) = preview.as_deref_mut() {
        // Ce qui est copié est l'image RÉELLEMENT envoyée : effets appliqués,
        // jamais le fond brut quand le processeur a rendu un secours.
        *slot = Some(preview_from_buffer(&buffer));
    }
    source.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
    Delivery::Sent
}

/// Publie une copie conforme dans le slot « dernière image » puis réveille
/// les consommateurs. Le verrou est lâché avant le réveil : le consommateur
/// peut relire immédiatement sans attendre le fil de traitement.
fn store_preview(
    slot: &Mutex<Option<PreviewFrame>>,
    notify: &PreviewNotify,
    mut frame: PreviewFrame,
    seq: u64,
    revision: u64,
    captured: Instant,
) {
    frame.seq = seq;
    frame.revision = revision;
    frame.captured = captured;
    {
        let mut guard = slot.lock_or_recover();
        *guard = Some(frame);
    }
    notify();
}

/// Copie bornée de l'image envoyée, pour l'aperçu privé (I420, effets
/// appliqués). Aucune conversion GPU ici : la future modale choisit son
/// instant de conversion.
pub fn preview_from_buffer(buffer: &I420Buffer) -> PreviewFrame {
    let (width, height) = (buffer.width(), buffer.height());
    let (y, u, v) = buffer.data();
    let mut bytes = Vec::with_capacity(y.len() + u.len() + v.len());
    bytes.extend_from_slice(y);
    bytes.extend_from_slice(u);
    bytes.extend_from_slice(v);
    PreviewFrame {
        bytes: Arc::from(bytes),
        width,
        height,
        seq: 0,
        revision: 0,
        captured: Instant::now(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_and_share_of_the_same_participant_have_distinct_streams() {
        let identity = "@membre:example.org:appareil";
        assert_ne!(camera_key(identity), identity);
        assert_ne!(camera_key(identity), PREVIEW_KEY);
        assert_eq!(PREVIEW_KEY, "camera:local-preview");
    }

    #[test]
    fn l_apercu_privé_copie_l_image_effectivement_envoyée() {
        // Tampon I420 post-effets : l'aperçu doit refléter ce qui part vers
        // LiveKit, pas la trame brute du périphérique.
        let mut buffer = I420Buffer::with_strides(4, 2, 4, 2, 2);
        let (y, u, v) = buffer.data_mut();
        y.fill(120);
        u.fill(90);
        v.fill(70);
        let frame = preview_from_buffer(&buffer);
        assert_eq!((frame.width, frame.height), (4, 2));
        assert_eq!(frame.bytes.len(), 4 * 2 * 3 / 2);
        assert_eq!(&frame.bytes[..8], &[120u8; 8]);
        assert_eq!(&frame.bytes[8..], &[90u8, 90, 70, 70]);
    }

    #[test]
    fn une_reconfiguration_invalide_la_frame_en_cours() {
        // Règle de revue : la frame lue avant `process` ne part que si la
        // configuration n'a pas été remplacée entre-temps. `Control::configure`
        // incrémente la révision avant d'écrire le statut, donc une frame
        // calculée pendant une bascule d'effets est rejetée.
        let control = std::sync::Arc::new(sion_camera_effects::Control::default());
        let revision = control.revision();
        assert!(frame_config_is_current(revision, &control));
        control
            .configure(sion_camera_effects::Settings::default())
            .expect("configuration par défaut");
        assert!(
            !frame_config_is_current(revision, &control),
            "une reconfiguration doit invalider l'instantané précédent"
        );
        assert!(frame_config_is_current(control.revision(), &control));
    }

    #[test]
    fn chaque_copie_conforme_est_publiee_et_reveille_le_consommateur() {
        // Une copie post-effets met à jour le slot « dernière image » et
        // réveille le consommateur exactement une fois ; le seq sert de
        // déduplicateur côté UI, la révision rejette une conversion tardive.
        let slot = Mutex::new(None);
        let calls = Arc::new(AtomicU64::new(0));
        let count = calls.clone();
        let notify: PreviewNotify = Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let captured = Instant::now() - std::time::Duration::from_millis(5);
        let frame = PreviewFrame {
            bytes: Arc::from(vec![7; 4 * 2 * 3 / 2]),
            width: 4,
            height: 2,
            seq: 0,
            revision: 0,
            captured: Instant::now(),
        };
        store_preview(&slot, &notify, frame, 3, 9, captured);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        let guard = slot.lock().unwrap();
        let stored = guard.as_ref().expect("copie publiée");
        assert_eq!(
            (stored.seq, stored.revision, stored.width, stored.height),
            (3, 9, 4, 2)
        );
        assert_eq!(stored.captured, captured);
    }

    #[test]
    fn une_conversion_plus_lente_que_la_source_reste_admissible() {
        // La source a déjà produit la copie 9 quand la conversion de la copie
        // 1 se termine : même tentative, même révision, le slot a seulement
        // avancé. Rejeter par égalité de séquence affamerait la tuile locale.
        let candidate = PreviewStamp {
            attempt: 7,
            seq: 1,
            revision: 3,
        };
        assert!(preview_admit(
            candidate,
            Some(PreviewStamp {
                seq: 9,
                ..candidate
            }),
            0,
            true,
            false,
            3,
        ));
        // La copie suivante, lue dans le slot après la conversion, passe
        // aussi ; une copie déjà adoptée ne repart pas.
        assert!(preview_admit(
            PreviewStamp {
                seq: 9,
                ..candidate
            },
            Some(PreviewStamp {
                seq: 9,
                ..candidate
            }),
            1,
            true,
            false,
            3,
        ));
        assert!(!preview_admit(
            candidate,
            Some(PreviewStamp {
                seq: 9,
                ..candidate
            }),
            1,
            true,
            false,
            3,
        ));
    }

    #[test]
    fn changer_d_effets_ou_de_tentative_refuse_la_conversion() {
        let candidate = PreviewStamp {
            attempt: 7,
            seq: 4,
            revision: 3,
        };
        let slot = Some(PreviewStamp {
            attempt: 7,
            seq: 9,
            revision: 3,
        });
        assert!(
            !preview_admit(candidate, slot, 0, true, true, 3),
            "préparation d'effets"
        );
        assert!(
            !preview_admit(candidate, slot, 0, true, false, 4),
            "révision remplacée"
        );
        assert!(
            !preview_admit(
                candidate,
                Some(PreviewStamp {
                    attempt: 8,
                    ..candidate
                }),
                0,
                true,
                false,
                3
            ),
            "slot d'une autre tentative"
        );
        assert!(
            !preview_admit(
                candidate,
                Some(PreviewStamp {
                    revision: 2,
                    ..candidate
                }),
                0,
                true,
                false,
                3
            ),
            "copie d'une autre révision"
        );
        assert!(
            !preview_admit(candidate, None, 0, true, false, 3),
            "slot vidé"
        );
        assert!(
            !preview_admit(candidate, slot, 0, false, false, 3),
            "tentative changée"
        );
    }

    #[test]
    fn une_premiere_trame_adopte_la_tentative_du_moteur_avant_l_evenement_state() {
        // L'UI n'a pas encore vu la tentative 5 : sa référence reste 0. La
        // copie du moteur est autoritaire et doit être adoptée sans attendre
        // une deuxième frame (caméra lente ou arrêtée après la première).
        let first = PreviewStamp {
            attempt: 5,
            seq: 1,
            revision: 2,
        };
        assert_eq!(preview_rebase(0, 0, first), (5, 0));
        assert!(preview_admit(first, Some(first), 0, true, false, 2));
        // Une rafale de la même tentative garde la dernière séquence peinte.
        let later = PreviewStamp { seq: 8, ..first };
        assert_eq!(preview_rebase(5, 1, later), (5, 1));
        assert!(preview_admit(later, Some(later), 1, true, false, 2));
    }

    /// End-to-end GPUI path: native module → `Latest` → effects thread →
    /// LiveKit `NativeVideoSource`, then `Drop` frees the V4L2 node. Ignored
    /// by default: it needs a real camera and must not run in the suite.
    #[test]
    #[ignore = "requires a real V4L2 camera"]
    fn real_camera_reaches_the_video_source_and_releases_the_device() {
        use livekit::webrtc::video_source::{VideoResolution, native::NativeVideoSource};
        // LiveKit's native source needs a Tokio reactor, as in the voice
        // service; the capture threads themselves are plain std threads.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("runtime tokio");
        let _guard = runtime.enter();
        let device = devices()
            .expect("la liste native doit fonctionner")
            .into_iter()
            .next()
            .expect("une caméra est branchée");
        let source = NativeVideoSource::new(
            VideoResolution {
                width: crate::video_loader::abi::CAMERA_WIDTH,
                height: crate::video_loader::abi::CAMERA_HEIGHT,
            },
            false,
        );
        let capture = CameraCapture::start(device.clone(), source, Arc::new(|| {}))
            .expect("capture native");
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while !capture.ready.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            capture.ready.load(Ordering::Acquire),
            "aucune image n'a atteint la source LiveKit"
        );
        assert!(capture.error.lock().unwrap().is_none());
        drop(capture);
        // The node must be free again: opening it with an already-cancelled
        // capture succeeds only when the previous descriptor was released.
        let module = crate::video_loader::available().expect("module natif");
        let stopped = AtomicBool::new(true);
        module
            .camera(&device.id, &serde_json::json!({}), &stopped, |_| true)
            .expect("la caméra doit être libérée après Drop");
    }
}
