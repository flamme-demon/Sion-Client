//! Native camera capture of the GPUI client.
//!
//! Offers the public API of `src-tauri/src/camera_capture.rs` (`devices` and
//! `CameraCapture`) but without a process: the list and the I420 stream come
//! from the `sion-video` module (`sion_video_cameras_v1` /
//! `sion_video_camera_v1`, `libavdevice` v4l2 or dshow). The effects
//! (`sion-camera-effects`) and the LiveKit publication are unchanged; a single
//! frame waits in `Latest` so that the processing never delays the capture.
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

/// Coalesced wake-up of the private preview: the engine calls it at each new
/// conforming copy placed in the slot, and on an invalidation (stop, change of
/// capture, reconfigured effects), never to expose a raw, pending or failed
/// frame. The UI subscribes to it instead of polling.
pub type PreviewNotify = Arc<dyn Fn() + Send + Sync>;

/// Converts an I420 frame (effects already applied) into a GPUI `RenderImage`.
/// Used by the private preview and by the local public path once the track is
/// published: a single conversion, a single channel convention.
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

/// Last really usable frame (I420, effects applied), kept for the private
/// preview of the dialog. It is not converted into a `RenderImage` here: no
/// frame enters the shared `videos` map, so no panel or PiP can show the local
/// camera before it is published.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewFrame {
    /// Shared copy: cloning a frame does not copy the I420 planes at 30 fps.
    pub bytes: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
    /// Growing number of the preview copy in this capture. The UI only converts
    /// a frame again when this number has changed.
    pub seq: u64,
    /// Revision of the effects under which this copy was made: a conversion
    /// that ends after a reconfiguration is rejected.
    pub revision: u64,
    /// Capture time of the source frame, to measure the latency of the preview
    /// path without another clock.
    pub captured: Instant,
}

/// Identity of a preview copy, without its I420 planes: what is needed to
/// decide whether a finished conversion can still be adopted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewStamp {
    pub attempt: u64,
    pub seq: u64,
    pub revision: u64,
}

/// Admission rule of a converted copy, shared by the local public tile and the
/// private preview: the capture must be the current attempt, the effects stable
/// and of the same revision, the slot must still belong to this
/// attempt/revision, and the copy must be more recent than the last adopted
/// one.
///
/// The sequence of the slot may have moved on: a conversion slower than the
/// source (30 fps produced, 12.5 converted) is not stale for that reason. Only
/// a copy of another slot, of another revision or already adopted is refused.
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

/// Attempt and reference sequence to adopt a copy: the engine decides even when
/// the UI has not received the state event with the new attempt yet. A copy of
/// another attempt starts from zero; a burst of the same attempt keeps the last
/// painted sequence.
pub fn preview_rebase(modal_attempt: u64, modal_seq_seen: u64, frame: PreviewStamp) -> (u64, u64) {
    if modal_attempt == frame.attempt {
        (modal_attempt, modal_seq_seen)
    } else {
        (frame.attempt, 0)
    }
}

/// What a frame became. A non-conforming frame is never pushed into the
/// `NativeVideoSource`: the raw background can therefore not leak, neither in
/// the preview nor on a track already published.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery {
    Sent,
    /// Effects requested but not ready yet for this frame.
    EffectsPending,
    EffectsFailed(String),
    /// Invalid size or buffer.
    Invalid,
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
        .ok_or_else(|| crate::i18n::t("gpui.errors.cameraModuleMissing").to_owned())?;
    let listing = module
        .cameras()
        .map_err(|error| crate::i18n::args("gpui.errors.camerasUnavailable", &[("error", error.to_string())]))?;
    serde_json::from_value::<Vec<CameraDevice>>(listing)
        .map_err(|error| crate::i18n::args("gpui.errors.camerasUnavailable", &[("error", error.to_string())]))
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
    /// First **usable** frame (conforming effects) received. Never set by a
    /// created thread or by a bootstrap frame.
    pub ready: Arc<AtomicBool>,
    pub error: Arc<Mutex<Option<String>>>,
    /// Raw frames taken from the queue by the processing thread: tells "the
    /// device delivers nothing" from "the effects cannot keep up".
    pub frames: Arc<AtomicU64>,
    /// Last usable frame, limited to one copy (private preview).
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
            .ok_or_else(|| crate::i18n::t("gpui.errors.cameraModuleMissing").to_owned())?;
        log::debug!(
            "[Sion][caméra] flux natif {}x{} à {} im/s",
            crate::video_loader::abi::CAMERA_WIDTH,
            crate::video_loader::abi::CAMERA_HEIGHT,
            crate::video_loader::abi::CAMERA_FPS
        );
        let options = capture_options(&device);
        let device_id = device.id;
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
                    // A new effect configuration (preparation or commit)
                    // invalidates the previous copy: it is removed before any
                    // new processing, so that neither a raw frame nor an old
                    // rendering stays exposed during the preparation.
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
                    // Revision read before the processing: when a
                    // reconfiguration follows the sending, the copy keeps the
                    // old revision and the tile rejects it instead of showing
                    // an old rendering.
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
                            // First usable frame only: conforming effects and
                            // real frame. The native module only delivers
                            // decoded frames; no luminance threshold decides in
                            // its place.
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
                                .lock_or_recover() =
                                Some(message.clone());
                            // A failure of the effects must stop the attempt
                            // without waiting for the 12 s probe; a single
                            // announcement.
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
                            control.status.lock_or_recover();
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
                return Err(crate::i18n::args("gpui.errors.cameraFailed", &[("error", error.to_string())]));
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
                        crate::i18n::t("gpui.errors.cameraStopped").to_owned()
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
                return Err(crate::i18n::args("gpui.errors.cameraFailed", &[("error", error.to_string())]));
            }
        };
        Ok(Self {
            ready,
            error,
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

    /// Shared stop flag: the intent to close raises it at once, without waiting
    /// for the command loop or for the `Drop`.
    pub fn stopping_handle(&self) -> Arc<AtomicBool> {
        self.stopping.clone()
    }

    /// Cuts the reading and the processing as soon as possible. Releasing the
    /// threads and the V4L2 node is still done by `Drop`, on the stop task.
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

/// A frame can only be sent when the configuration has not changed since the
/// snapshot taken before the processing **and** no configuration is being
/// prepared (stable revision but snapshot still old).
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
    if width < 2 || height < 2 || width > 1920 || height > 1920 || !width.is_multiple_of(2) || !height.is_multiple_of(2)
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
    // Apply the rotation to the pixels: the native render reads the I420
    // planes.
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
    // Revision read BEFORE any decision: when the configuration changes during
    // the processing (or between the "active effects" snapshot and the
    // sending), the frame may have been computed with another configuration. It
    // is then held back, never sent as it is. A preparation in progress
    // (background decoded outside the lock) holds the frame back too: the
    // revision has not moved yet, but the snapshot read is already stale.
    if control.applying() {
        return Delivery::EffectsPending;
    }
    let revision = control.revision();
    if effects.enabled() {
        use livekit::webrtc::video_frame::VideoFormatType;
        // Reduce the YUV planes with SIMD before the RGBA conversion; the
        // segmentation already works on a 640 pixel side.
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
        // Status and revision are read again together: a reconfiguration that
        // replaced the configuration before this reading has a different number
        // and rejects the frame, even when `process` returned a fallback
        // background.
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
        // The effects have just been turned on during the snapshot: this raw
        // frame must not leave under the new configuration.
        return Delivery::EffectsPending;
    }
    if !frame_config_is_current(revision, control) {
        return Delivery::EffectsPending;
    }
    if let Some(slot) = preview.as_deref_mut() {
        // What is copied is the frame REALLY sent: effects applied, never the
        // raw background when the processor returned a fallback.
        *slot = Some(preview_from_buffer(&buffer));
    }
    source.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
    Delivery::Sent
}

/// Publishes a conforming copy in the "last frame" slot then wakes the
/// consumers. The lock is released before the wake-up: the consumer can read
/// again at once without waiting for the processing thread.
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

/// Bounded copy of the sent frame, for the private preview (I420, effects
/// applied). No GPU conversion here: the dialog chooses when to convert.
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
    fn l_apercu_privé_copie_l_image_effectivement_envoyée() {
        // I420 buffer after the effects: the preview must reflect what leaves
        // for LiveKit, not the raw frame of the device.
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
        // The frame read before `process` only leaves when the configuration
        // was not replaced in the meantime. `Control::configure` increments the
        // revision before writing the status, so a frame computed during a
        // change of effects is rejected.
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
        // A copy after the effects updates the "last frame" slot and wakes the
        // consumer exactly once; the seq deduplicates on the UI side, the
        // revision rejects a late conversion.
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
        // The source has already produced copy 9 when the conversion of copy 1
        // ends: same attempt, same revision, the slot has only moved on.
        // Rejecting by equality of the sequence would starve the local tile.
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
        // The next copy, read in the slot after the conversion, goes through
        // too; a copy already adopted does not leave again.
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
        // The UI has not seen attempt 5 yet: its reference stays 0. The copy of
        // the engine decides and must be adopted without waiting for a second
        // frame (slow camera, or stopped after the first one).
        let first = PreviewStamp {
            attempt: 5,
            seq: 1,
            revision: 2,
        };
        assert_eq!(preview_rebase(0, 0, first), (5, 0));
        assert!(preview_admit(first, Some(first), 0, true, false, 2));
        // A burst of the same attempt keeps the last painted sequence.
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
