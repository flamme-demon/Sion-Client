//! Settings use the call's ADM and render mixer. No second microphone track
//! and no publication are created by the level meter or local previews.
use super::*;
use crate::sync_ext::LockExt;

pub(super) struct SettingsMeter {
    audio: PlatformAudio,
    selection: [String; 2],
    task: tokio::task::JoinHandle<()>,
}
impl Drop for SettingsMeter {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Default)]
pub(super) struct MutedSpeakDetector {
    last: Option<std::time::Instant>,
}
impl MutedSpeakDetector {
    pub(super) fn check(
        &mut self,
        fresh: bool,
        rms: f32,
        enabled: bool,
        threshold: f32,
        now: std::time::Instant,
    ) -> bool {
        if !fresh
            || !enabled
            || !rms.is_finite()
            || rms <= threshold
            || self
                .last
                .is_some_and(|t| now.duration_since(t) < Duration::from_secs(3))
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

pub(super) fn play_muted_alert() {
    let mut samples = vec![0_i16; 11_040];
    for start in [0, 7200] {
        for i in 0..3840 {
            samples[start + i] =
                ((std::f32::consts::TAU * 800. * i as f32 / 48_000.).sin() * 4915.) as i16;
        }
    }
    let _ = crate::media::play_short_audio(samples, 1., || true);
}

pub(super) fn audio_bitrate(quality: &str) -> u64 {
    match quality {
        "voice" => 24_000,
        "musicStereo" => 128_000,
        _ => 48_000,
    }
}

pub(super) async fn update_quality(session: &mut Session, quality: &str) -> Result<()> {
    if session.audio_quality == quality {
        return Ok(());
    }
    let participant = session.room.local_participant();
    let sid = session.microphone.sid();
    participant.unpublish_track(&sid).await?;
    let options = |quality: &str| mic_publish_options(audio_bitrate(quality));
    match participant
        .publish_track(
            LocalTrack::Audio(session.microphone.clone()),
            options(quality),
        )
        .await
    {
        Ok(_) => {
            session.audio_quality = quality.into();
            Ok(())
        }
        Err(error) => {
            // Preserve the previous working publication if renegotiation fails.
            let _ = participant
                .publish_track(
                    LocalTrack::Audio(session.microphone.clone()),
                    options(&session.audio_quality),
                )
                .await;
            Err(error.into())
        }
    }
}

impl VoiceService {
    pub(super) async fn update_meter_devices(&self, p: &Preferences) -> Result<()> {
        if self.session.lock().await.is_some() {
            return Ok(());
        }
        let requested = [p.input_device.clone(), p.output_device.clone()];
        let meter = self
            .settings_meter
            .lock_or_recover()
            .as_ref()
            .filter(|m| m.selection != requested)
            .map(|m| (m.audio.clone(), m.selection.clone()));
        if let Some((audio, previous)) = meter {
            let next = p.clone();
            let selection = tokio::task::spawn_blocking(move || {
                configure_devices(&audio, &next, Some(&previous))
            })
            .await??;
            if let Some(m) = self.settings_meter.lock_or_recover().as_mut() {
                m.selection = selection;
            }
        }
        Ok(())
    }
    pub fn preview_cue(&self, cue: crate::cues::Cue) {
        let mut preferences = self.preferences.lock_or_recover().clone();
        preferences.voice_channel_sounds = true;
        preferences.mute_sounds_when_deafened = false;
        self.cues.play(cue, &preferences, false);
    }

    pub async fn test_speaker(&self) -> Result<()> {
        let _transition = self.transition.lock().await;
        let outside_call = self.session.lock().await.is_none();
        let (output, output_name) = {
            let p = self.preferences.lock_or_recover();
            (p.output_device.clone(), p.output_device_name.clone())
        };
        tokio::task::spawn_blocking(move || -> Result<()> {
            let factory =
                webrtc_sys::peer_connection_factory::ffi::create_peer_connection_factory();
            let audio = factory.audio_device();
            if outside_call {
                anyhow::ensure!(
                    audio.acquire_platform_adm(),
                    t("gpui.audioOutputTestFailed")
                );
                audio.set_adm_playout_enabled(true);
                // Même recherche que pendant un appel : identifiant, puis nom,
                // sinon la sortie par défaut.
                let count = audio.playout_devices().clamp(0, 64) as u16;
                let outputs: Vec<(String, String)> = (0..count)
                    .map(|i| (audio.playout_device_guid(i), audio.playout_device_name(i)))
                    .collect();
                let found = crate::audio_device::find(&outputs, &output, &output_name, |d| {
                    (d.0.as_str(), d.1.as_str())
                });
                let selected = match found {
                    Some(found) => {
                        audio.set_playout_device_by_guid(outputs[found.index()].0.clone())
                    }
                    None => audio.set_playout_device(0),
                };
                if !selected || !audio.init_playout() || !audio.start_playout() {
                    audio.release_platform_adm();
                    anyhow::bail!(t("gpui.audioOutputTestFailed"));
                }
            }
            let mut samples = Vec::with_capacity(36_000);
            for frequency in [440_f32, 554., 659.] {
                for i in 0..12_000 {
                    let fade = (12_000 - i) as f32 / 12_000.;
                    samples.push(
                        ((std::f32::consts::TAU * frequency * i as f32 / 48_000.).sin()
                            * fade
                            * 9000.) as i16,
                    );
                }
            }
            let result = crate::media::play_short_audio(samples, 1., || true);
            if outside_call {
                std::thread::sleep(Duration::from_millis(900));
                audio.stop_playout();
                audio.release_platform_adm();
            }
            result
        })
        .await?
    }

    pub(super) async fn set_audio_settings(self: &Arc<Self>, active: bool) -> Result<()> {
        if let Some(previous) = self.settings_meter.lock_or_recover().take() {
            drop(previous);
        }
        if !active {
            return Ok(());
        }
        let audio = if let Some(session) = self.session.lock().await.as_ref() {
            session.audio.clone()
        } else {
            let preferences = self.preferences.lock_or_recover().clone();
            tokio::task::spawn_blocking(move || initialize_audio(&preferences)).await??
        };
        let selection = {
            let p = self.preferences.lock_or_recover();
            [p.input_device.clone(), p.output_device.clone()]
        };
        let weak = Arc::downgrade(self);
        let task = self.runtime.spawn(async move {
            let mut sequence = sion_native_audio::capture_level().0;
            let mut clock = tokio::time::interval(Duration::from_millis(50));
            clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                clock.tick().await;
                let Some(service) = weak.upgrade() else { break };
                let (next, level) = sion_native_audio::capture_level();
                let fresh = next != sequence;
                sequence = next;
                let _ = service
                    .events
                    .try_send(Event::Voice(VoiceEvent::AudioLevel(if fresh {
                        level
                    } else {
                        0.
                    })));
            }
        });
        *self.settings_meter.lock_or_recover() = Some(SettingsMeter {
            audio,
            selection,
            task,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn muted_alert_requires_fresh_speech_and_respects_cooldown() {
        let mut detector = super::MutedSpeakDetector::default();
        let now = std::time::Instant::now();
        assert!(!detector.check(false, 0.1, true, 0.015, now));
        assert!(!detector.check(true, 0.1, false, 0.015, now));
        assert!(!detector.check(true, 0.01, true, 0.015, now));
        assert!(detector.check(true, 0.1, true, 0.015, now));
        assert!(!detector.check(
            true,
            0.1,
            true,
            0.015,
            now + std::time::Duration::from_secs(2)
        ));
        assert!(detector.check(
            true,
            0.1,
            true,
            0.015,
            now + std::time::Duration::from_secs(3)
        ));
    }
    #[test]
    fn quality_presets_match_the_tauri_transport() {
        assert_eq!(super::audio_bitrate("voice"), 24_000);
        assert_eq!(super::audio_bitrate("voiceHD"), 48_000);
        assert_eq!(super::audio_bitrate("musicStereo"), 128_000);
        assert_eq!(super::audio_bitrate("unknown"), 48_000);
    }
}
