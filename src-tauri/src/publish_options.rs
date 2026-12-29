//! Publication of the microphone and camera, shared by the APK and GPUI.
//!
//! No Tauri dependency here, only LiveKit, so that `sion-gpui` includes this
//! file through `#[path]`.
use livekit::options::{AudioEncoding, TrackPublishOptions, VideoCodec, VideoEncoding};
use livekit::track::TrackSource;

/// Publication options of the microphone, identical for the APK and GPUI.
///
/// `dtx=false` and `red=false` match what every Sion client publishes. With the
/// defaults of the Rust SDK (both `true`), the microphone track announces an
/// Opus with `usedtx=1` while the shared sound announces the same payload type
/// without it: WebRTC refuses the BUNDLE ("codec collision", INVALID_PARAMETER)
/// and the negotiation fails. Without `source: Microphone`, other clients also
/// show the microphone as muted.
pub fn mic_publish_options(max_bitrate: u64) -> TrackPublishOptions {
    TrackPublishOptions {
        source: TrackSource::Microphone,
        audio_encoding: Some(AudioEncoding { max_bitrate }),
        dtx: false,
        red: false,
        ..Default::default()
    }
}

/// Publication options of the camera, identical on computer and Android: VP8 at
/// 1.5 Mbit/s, 30 fps, simulcast enabled. The Rust SDK sets no bitrate or frame
/// rate by default (`video_encoding: None`). Screen sharing, on the other hand,
/// disables simulcast.
pub fn camera_publish_options() -> TrackPublishOptions {
    TrackPublishOptions {
        source: TrackSource::Camera,
        video_codec: VideoCodec::VP8,
        video_encoding: Some(VideoEncoding {
            max_bitrate: 1_500_000,
            max_framerate: 30.0,
        }),
        simulcast: true,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{camera_publish_options, mic_publish_options};
    use livekit::options::VideoCodec;
    use livekit::track::TrackSource;

    #[test]
    fn la_camera_garde_son_plafond() {
        // Explicit VP8, 1,500,000 bit/s, 30 fps, simulcast enabled.
        let options = camera_publish_options();
        assert_eq!(options.source, TrackSource::Camera);
        assert_eq!(options.video_codec, VideoCodec::VP8);
        let encoding = options.video_encoding.expect("plafond transmis");
        assert_eq!(encoding.max_bitrate, 1_500_000);
        assert_eq!(encoding.max_framerate, 30.0);
        assert!(options.simulcast);
    }

    #[test]
    fn mic_publish_options_desactive_dtx_et_red() {
        // Same payload type 111 as the shared sound: another Opus fmtp would
        // collide in the BUNDLE.
        let options = mic_publish_options(48_000);
        assert_eq!(options.source, TrackSource::Microphone);
        assert_eq!(options.audio_encoding.unwrap().max_bitrate, 48_000);
        assert!(!options.dtx);
        assert!(!options.red);
    }
}
