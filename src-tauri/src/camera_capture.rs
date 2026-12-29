//! Local camera capture: native I420 → WebRTC source, never through the
//! webview. The preview publishes nothing; the engine decides separately to
//! publish.
use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
use livekit::webrtc::video_frame::{VideoBuffer, native::VideoFrameBufferExt};
use livekit::webrtc::video_source::native::NativeVideoSource;
use serde::Serialize;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex};

pub const PREVIEW_KEY: &str = "camera:local-preview";
static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
pub fn camera_key(identity: &str) -> String { format!("camera:{identity}") }

#[derive(Clone, Debug, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraDevice { pub id: String, pub label: String, pub front: bool }

pub struct CameraCapture {
    pub ready: Arc<AtomicBool>,
    pub error: Arc<Mutex<Option<String>>>,
    pub device: CameraDevice,
    pub started: std::time::Instant,
    token: u64,
    stopping: Arc<AtomicBool>,
}



impl Drop for CameraCapture {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        #[cfg(target_os = "android")]
        android::stop(self.token);
    }
}

impl CameraCapture { pub fn matches_token(&self, token: u64) -> bool { self.token == token } }

pub fn deliver_i420(source: &NativeVideoSource, bytes: &[u8], width: u32, height: u32, rotation: i32, effects: &mut sion_camera_effects::Processor) {
    if width < 2 || height < 2 || width > 1920 || height > 1920 || !width.is_multiple_of(2) || !height.is_multiple_of(2) { return }
    let y = (width * height) as usize;
    if bytes.len() != y * 3 / 2 { return }
    let mut buffer = I420Buffer::with_strides(width, height, width, width / 2, width / 2);
    let (dy, du, dv) = buffer.data_mut();
    dy.copy_from_slice(&bytes[..y]); du.copy_from_slice(&bytes[y..y + y / 4]); dv.copy_from_slice(&bytes[y + y / 4..]);
    // Apply the rotation to the pixels: the native rendering reads the I420
    // planes.
    if rotation == 90 || rotation == 180 || rotation == 270 {
        let (rw, rh) = if rotation == 180 { (width, height) } else { (height, width) };
        let mut rotated = I420Buffer::with_strides(rw, rh, rw, rw / 2, rw / 2);
        let (ry, ru, rv) = rotated.data_mut();
        let (sy, su, sv) = buffer.data();
        for (src, dst, w, h) in [(sy, ry, width as usize, height as usize), (su, ru, width as usize / 2, height as usize / 2), (sv, rv, width as usize / 2, height as usize / 2)] {
            for y in 0..h { for x in 0..w {
                let index = match rotation { 90 => x * h + h - 1 - y, 180 => (h - 1 - y) * w + w - 1 - x, _ => (w - 1 - x) * h + y };
                dst[index] = src[y * w + x];
            } }
        }
        buffer = rotated;
    }
    if effects.enabled() {
        use livekit::webrtc::video_frame::VideoFormatType;
        // Shrink the YUV planes in SIMD before converting to RGBA; the
        // background removal only works on a side of 640 pixels.
        let scale=(640.0/buffer.width().max(buffer.height()) as f32).min(1.0);
        let (w,h)=(((buffer.width() as f32*scale) as u32/2*2).max(2),((buffer.height() as f32*scale) as u32/2*2).max(2));
        if (w,h)!=(buffer.width(),buffer.height()) { buffer=buffer.scale(w as i32,h as i32); }
        let (width,height)=(buffer.width(),buffer.height());
        let mut rgba=vec![0; (width*height*4) as usize];
        buffer.to_argb(VideoFormatType::ABGR,&mut rgba,width*4,width as i32,height as i32);
        if let Some(image)=sion_camera_effects::RgbaImage::from_raw(width,height,rgba) {
            let processed=effects.process(image);let (w,h)=processed.dimensions();
            let mut output=I420Buffer::with_strides(w,h,w,w/2,w/2);let (y,u,v)=output.data_mut();
            livekit::webrtc::native::yuv_helper::abgr_to_i420(processed.as_raw(),w*4,y,w,u,w/2,v,w/2,w as i32,h as i32);
            buffer=output;
        }
    }
    source.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, buffer));
}

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
pub use android::devices;
#[cfg(target_os = "android")]
pub use android::init as initialiser_android;
#[cfg(target_os = "android")]
pub use android::normaliser_video;

/// Host (unit tests): the camera goes through CameraX, on Android only.
#[cfg(not(target_os = "android"))]
pub fn devices() -> Result<Vec<CameraDevice>, String> {
    Err("caméra Android seulement".into())
}
#[cfg(not(target_os = "android"))]
pub fn normaliser_video(_input: &std::path::Path, _output: &std::path::Path) -> Result<(), String> {
    Err("conversion vidéo Android seulement".into())
}
#[cfg(not(target_os = "android"))]
impl CameraCapture {
    pub fn start(
        _device: CameraDevice,
        _source: NativeVideoSource,
    ) -> Result<Self, String> {
        Err("caméra Android seulement".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn camera_et_partage_du_meme_participant_ont_des_flux_distincts() {
        let identity = "@membre:example.org:appareil";
        assert_ne!(camera_key(identity), identity);
        assert_ne!(camera_key(identity), PREVIEW_KEY);
    }
}
