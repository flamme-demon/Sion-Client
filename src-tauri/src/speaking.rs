//! Détection locale de parole partagée par Tauri et GPUI.
pub const RMS_START: f32 = 0.0018;
/// Silence threshold; hysteresis prevents ambient noise around 0.0005 from latching.
pub const RMS_SILENCE: f32 = 0.0008;
/// Consecutive ticks required before a state transition.
pub const STATE_FLIP_TICKS: u32 = 1;

/// RMS speech detector. Return Some(new_state) only on transitions;
/// confirmed state and empty input produce None.
#[derive(Debug, Default)]
pub struct RmsSpeakingDetector {
    speaking: bool,
    flip_counter: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn speech_changes_on_the_first_fresh_frame_and_uses_hysteresis() {
        let mut detector = RmsSpeakingDetector::new();
        assert_eq!(detector.push_rms(0.0005), None);
        assert_eq!(detector.push(&[0.01; 480]), Some(true));
        assert!(detector.is_speaking());
        assert_eq!(detector.push_rms(0.001), None);
        assert_eq!(detector.push_rms(0.), Some(false));
        assert!(!detector.is_speaking());
    }
}

impl RmsSpeakingDetector {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn is_speaking(&self) -> bool {
        self.speaking
    }

    #[cfg(test)]
    pub fn push(&mut self, samples: &[f32]) -> Option<bool> {
        if samples.is_empty() {
            return None;
        }
        let sum: f32 = samples.iter().map(|v| v * v).sum();
        self.push_rms((sum / samples.len() as f32).sqrt())
    }

    /// Accept precomputed RMS to avoid allocating f32 samples for native i16 frames.
    pub fn push_rms(&mut self, rms: f32) -> Option<bool> {
        let threshold = if self.speaking {
            RMS_SILENCE
        } else {
            RMS_START
        };
        if (rms > threshold) != self.speaking {
            self.flip_counter += 1;
            if self.flip_counter >= STATE_FLIP_TICKS {
                self.speaking = !self.speaking;
                self.flip_counter = 0;
                return Some(self.speaking);
            }
        } else {
            self.flip_counter = 0;
        }
        None
    }
}
