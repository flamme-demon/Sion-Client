//! Original Sion cue sounds, decoded once at preparation time to mono 48 kHz.
use crate::config::Preferences;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Clone, Copy, Debug)]
pub enum Cue {
    Join,
    Leave,
    Timeout,
    Poke,
    Kick,
    MemberKicked,
    Mute,
    Unmute,
    Deafen,
    Undeafen,
}
impl Cue {
    fn action(self) -> bool {
        matches!(
            self,
            Self::Mute | Self::Unmute | Self::Deafen | Self::Undeafen
        )
    }
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Join => include_bytes!("../assets/sounds/join.pcm"),
            Self::Leave => include_bytes!("../assets/sounds/leave.pcm"),
            Self::Timeout => include_bytes!("../assets/sounds/timeout.pcm"),
            Self::Poke => include_bytes!("../assets/sounds/poke.pcm"),
            Self::Kick => include_bytes!("../assets/sounds/kick.pcm"),
            Self::MemberKicked => include_bytes!("../assets/sounds/memberKicked.pcm"),
            Self::Mute => include_bytes!("../assets/sounds/mute.pcm"),
            Self::Unmute => include_bytes!("../assets/sounds/unmute.pcm"),
            Self::Deafen => include_bytes!("../assets/sounds/deafen.pcm"),
            Self::Undeafen => include_bytes!("../assets/sounds/undeafen.pcm"),
        }
    }
    pub fn allowed(self, preferences: &Preferences, deafened: bool) -> bool {
        if self.action() {
            return true;
        }
        (!matches!(self, Self::Join | Self::Leave | Self::Timeout)
            || preferences.voice_channel_sounds)
            && (!deafened || !preferences.mute_sounds_when_deafened)
    }
}

#[derive(Default)]
pub struct Player {
    actions: AtomicU64,
    automatic: AtomicU64,
}
impl Player {
    pub fn cancel_automatic(&self) {
        self.automatic.fetch_add(1, Ordering::AcqRel);
    }
    pub fn play(self: &Arc<Self>, cue: Cue, preferences: &Preferences, deafened: bool) {
        if !cue.allowed(preferences, deafened) || cfg!(test) {
            return;
        }
        let action = cue.action();
        let epoch = if action {
            self.actions.fetch_add(1, Ordering::AcqRel) + 1
        } else {
            self.automatic.load(Ordering::Acquire)
        };
        let weak = Arc::downgrade(self);
        let samples = cue
            .bytes()
            .chunks_exact(2)
            .map(|s| i16::from_le_bytes([s[0], s[1]]))
            .collect();
        let _ = crate::media::play_short_audio(samples, 0.7, move || {
            weak.upgrade().is_some_and(|player| {
                (if action {
                    &player.actions
                } else {
                    &player.automatic
                })
                .load(Ordering::Acquire)
                    == epoch
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_cues_are_bounded_and_action_feedback_survives_deafen() {
        let p = Preferences {
            voice_channel_sounds: false,
            mute_sounds_when_deafened: true,
            ..Default::default()
        };
        for cue in [
            Cue::Join,
            Cue::Leave,
            Cue::Timeout,
            Cue::Poke,
            Cue::Kick,
            Cue::MemberKicked,
            Cue::Mute,
            Cue::Unmute,
            Cue::Deafen,
            Cue::Undeafen,
        ] {
            assert!(!cue.bytes().is_empty() && cue.bytes().len() <= 5 * 48000 * 2);
            assert_eq!(cue.bytes().len() % 2, 0);
            assert_eq!(cue.allowed(&p, true), cue.action());
        }
        assert!(!Cue::Join.allowed(&p, false));
        assert!(Cue::Poke.allowed(&p, false));
    }
}
