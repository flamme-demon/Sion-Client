//! Capture intent is updated synchronously, before any network operation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioControls {
    pub muted: bool,
    pub deafened: bool,
    push_to_talk: bool,
    push_held: bool,
}

impl AudioControls {
    pub fn set_push_to_talk(&mut self, enabled: bool) {
        if self.push_to_talk != enabled {
            self.push_held = false;
        }
        self.push_to_talk = enabled;
    }
    pub fn push(&mut self, held: bool) {
        self.push_held = held && self.push_to_talk;
    }
    pub fn release(&mut self) {
        self.push_held = false;
    }
    pub fn capture_muted(&self) -> bool {
        self.muted || self.deafened || (self.push_to_talk && !self.push_held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_press_cannot_reopen_capture_after_release() {
        let mut controls = AudioControls::default();
        controls.set_push_to_talk(true);
        controls.push(true);
        // Network work may not have consumed the press yet when release arrives.
        controls.push(false);
        for _delayed_command in 0..5 {
            assert!(controls.capture_muted());
        }
    }

    #[test]
    fn deafen_restores_user_mute_intent_and_dominates_push() {
        for muted in [false, true] {
            let mut controls = AudioControls {
                muted,
                ..Default::default()
            };
            controls.set_push_to_talk(true);
            controls.push(true);
            controls.deafened = true;
            assert!(controls.capture_muted());
            controls.deafened = false;
            assert_eq!(controls.capture_muted(), muted);
        }
    }

    #[test]
    fn rejoining_or_reenabling_push_never_reuses_a_held_key() {
        let mut controls = AudioControls::default();
        controls.set_push_to_talk(true);
        controls.push(true);
        controls.release();
        assert!(controls.capture_muted());
        controls.push(true);
        controls.set_push_to_talk(false);
        controls.set_push_to_talk(true);
        assert!(controls.capture_muted());
    }
}
