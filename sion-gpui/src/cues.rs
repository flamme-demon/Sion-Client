//! Original Sion cue sounds, decoded once at preparation time to mono 48 kHz.
use crate::config::Preferences;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// A peer may be announced "gone" twice (reconnection triggered by a watchdog,
/// sent again after `full-reconnect`): only the first departure counts, within
/// this window.
const LEAVE_DEDUP_MS: u64 = 2500;
/// Grace window of a departure: when the peer comes back before, departure
/// **and** return stay silent: a reconnection is not a sound event.
pub const LEAVE_GRACE_MS: u64 = 1800;
/// [`LEAVE_GRACE_MS`] as a duration, for the delayed wake-up.
pub const LEAVE_GRACE: Duration = Duration::from_millis(LEAVE_GRACE_MS);
/// A return announced twice right after a flicker does not ring; beyond that,
/// the mark is stale (otherwise a real arrival later would be silenced).
const BOUNCE_DUP_MS: u64 = 3000;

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
    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "join" => Self::Join,
            "leave" => Self::Leave,
            "timeout" => Self::Timeout,
            "poke" => Self::Poke,
            "kick" => Self::Kick,
            "memberKicked" => Self::MemberKicked,
            "mute" => Self::Mute,
            "unmute" => Self::Unmute,
            "deafen" => Self::Deafen,
            "undeafen" => Self::Undeafen,
            _ => return None,
        })
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Join => "join",
            Self::Leave => "leave",
            Self::Timeout => "timeout",
            Self::Poke => "poke",
            Self::Kick => "kick",
            Self::MemberKicked => "memberKicked",
            Self::Mute => "mute",
            Self::Unmute => "unmute",
            Self::Deafen => "deafen",
            Self::Undeafen => "undeafen",
        }
    }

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
    next_id: AtomicU64,
}
impl Player {
    pub fn cancel_automatic(&self) {
        self.automatic.fetch_add(1, Ordering::AcqRel);
    }
    /// Current epoch of the automatic cues: a delayed departure only plays when
    /// no cancellation happened in the meantime.
    pub fn automatic_epoch(&self) -> u64 {
        self.automatic.load(Ordering::Acquire)
    }
    pub fn play(self: &Arc<Self>, cue: Cue, preferences: &Preferences, deafened: bool) {
        self.play_with_detail(cue, preferences, deafened, None);
    }
    /// Like [`Player::play`], adding a detail (`pair=… raison=…`) to the
    /// "requested" and "refused" log lines.
    pub fn play_with_detail(
        self: &Arc<Self>,
        cue: Cue,
        preferences: &Preferences,
        deafened: bool,
        detail: Option<&str>,
    ) {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let detail = detail.map(|d| format!(" {d}")).unwrap_or_default();
        if !cue.allowed(preferences, deafened) {
            log::info!(
                "[Sion][cue] {} #{id}: refusé (voice_channel_sounds={}, sourdine={deafened}, mute_sounds_when_deafened={}){detail}",
                cue.key(),
                preferences.voice_channel_sounds,
                preferences.mute_sounds_when_deafened
            );
            return;
        }
        if cfg!(test) {
            return;
        }
        let action = cue.action();
        let epoch = if action {
            self.actions.fetch_add(1, Ordering::AcqRel) + 1
        } else {
            self.automatic.load(Ordering::Acquire)
        };
        let weak = Arc::downgrade(self);
        let custom = preferences.voice_sounds.get(cue.key());
        use std::io::Read;
        let custom_path = custom.and_then(|c| c.path.as_ref());
        let custom_bytes = custom_path.and_then(|p| {
            let mut bytes = Vec::new();
            std::fs::File::open(p)
                .ok()?
                .take(5 * 48000 * 2 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            (!bytes.is_empty() && bytes.len() <= 5 * 48000 * 2).then_some(bytes)
        });
        if let Some(path) = custom_path
            && custom_bytes.is_none() {
                log::info!(
                    "[Sion][cue] {} #{id}: fichier perso ignoré, repli sur le son par défaut ({path})",
                    cue.key()
                );
            }
        let from_custom = custom_bytes.is_some();
        let bytes = custom_bytes.as_deref().unwrap_or_else(|| cue.bytes());
        let samples: Vec<i16> = bytes
            .chunks_exact(2)
            .map(|s| i16::from_le_bytes([s[0], s[1]]))
            .collect();
        let gain = custom
            .map(|c| c.gain)
            .filter(|g| g.is_finite())
            .unwrap_or(0.7)
            .clamp(0., 3.);
        log::info!(
            "[Sion][cue] {} #{id}: demandé (source={}, {} échantillons, gain={gain:.2}, époque={epoch}){detail}",
            cue.key(),
            if from_custom { "perso" } else { "défaut" },
            samples.len()
        );
        if let Err(error) = crate::media::play_short_audio_traced(
            samples,
            gain,
            format!("{} #{id}", cue.key()),
            move || {
                weak.upgrade().is_some_and(|player| {
                    (if action {
                        &player.actions
                    } else {
                        &player.automatic
                    })
                    .load(Ordering::Acquire)
                        == epoch
                })
            },
        ) {
            log::warn!(
                "[Sion][cue] {} #{id}: mise en lecture impossible : {error:#}",
                cue.key()
            );
        }
    }
}

/// Anti-flicker of the reconnections, deterministic and testable: the departure
/// of a peer is delayed by [`LEAVE_GRACE`] and a return within the window
/// cancels both cues. The caller provides `now`, nothing sleeps here.
#[derive(Default)]
pub struct AntiRebond {
    /// Departures waiting for the grace window: identity -> token.
    pending: HashMap<String, u64>,
    /// Last departure recorded per identity (duplicate announcements).
    recent_leaves: HashMap<String, Instant>,
    /// Peers who came back during their grace, and when.
    bounced_back: HashMap<String, Instant>,
    next_token: u64,
}

impl AntiRebond {
    /// Records a departure and returns the token to give to [`Self::fire`].
    /// `None`: departure already announced (within the [`LEAVE_DEDUP_MS`]) or
    /// already waiting, so nothing new to ring.
    pub fn on_left(&mut self, id: &str, now: Instant) -> Option<u64> {
        if self
            .recent_leaves
            .get(id)
            .is_some_and(|prev| ecart_ms(*prev, now) < LEAVE_DEDUP_MS)
        {
            return None;
        }
        if self.pending.contains_key(id) {
            return None;
        }
        self.recent_leaves.insert(id.to_owned(), now);
        self.next_token = self.next_token.wrapping_add(1).max(1);
        let token = self.next_token;
        self.pending.insert(id.to_owned(), token);
        Some(token)
    }

    /// Should the return of `id` be announced? A return within the grace window
    /// cancels the waiting departure and stays silent; so does a return
    /// announced twice right after a flicker.
    pub fn on_joined(&mut self, id: &str, now: Instant) -> bool {
        let depuis_depart = self.recent_leaves.remove(id);
        if self.pending.remove(id).is_some() {
            self.bounced_back.insert(id.to_owned(), now);
            log::info!(
                "[Sion][cue] rebond {id}: départ annulé, retour tu (écart {} ms)",
                depuis_depart.map_or(0, |depart| ecart_ms(depart, now))
            );
            return false;
        }
        if let Some(rebond) = self.bounced_back.remove(id) {
            let ecart = ecart_ms(rebond, now);
            if ecart < BOUNCE_DUP_MS {
                log::info!("[Sion][cue] retour {id} en double ignoré (rebond il y a {ecart} ms)");
                return false;
            }
        }
        true
    }

    /// The delayed departure is due: `true` when it is still the one that was
    /// scheduled (the peer did not come back, nothing replaced it).
    pub fn fire(&mut self, id: &str, token: u64) -> bool {
        if self.pending.get(id) != Some(&token) {
            return false;
        }
        self.pending.remove(id);
        true
    }

    /// Leaves the room: no waiting departure nor bounce mark any more.
    pub fn reset(&mut self) {
        self.pending.clear();
        self.recent_leaves.clear();
        self.bounced_back.clear();
        self.next_token = 0;
    }
}

fn ecart_ms(depuis: Instant, maintenant: Instant) -> u64 {
    u64::try_from(maintenant.saturating_duration_since(depuis).as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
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

    const TEL: &str = "@flamme:hs:TEL";

    #[test]
    fn un_clignotement_annule_le_depart_et_le_retour() {
        let mut anti = AntiRebond::default();
        let depart = Instant::now();
        let jeton = anti.on_left(TEL, depart).expect("départ programmé");
        // LiveKit: disconnected then reconnected within 2 ms.
        let retour = depart + Duration::from_millis(2);
        assert!(!anti.on_joined(TEL, retour), "clignotement : retour tu");
        assert!(anti.recent_leaves.is_empty() && anti.pending.is_empty());
        assert_eq!(anti.bounced_back.get(TEL), Some(&retour));
        assert!(!anti.fire(TEL, jeton), "le départ différé est annulé");
    }

    #[test]
    fn un_vrai_depart_part_apres_la_grace() {
        let mut anti = AntiRebond::default();
        let depart = Instant::now();
        let jeton = anti.on_left(TEL, depart).expect("départ programmé");
        let echeance = depart + LEAVE_GRACE;
        assert!(anti.fire(TEL, jeton));
        assert!(!anti.fire(TEL, jeton), "un jeton ne part qu'une fois");
        assert!(
            anti.on_left("@b:hs:X", echeance).is_some(),
            "la fenêtre écoulée ne bloque pas un autre pair"
        );
    }

    #[test]
    fn un_depart_annonce_deux_fois_ne_sonne_qu_une_fois() {
        let mut anti = AntiRebond::default();
        let depart = Instant::now();
        let jeton = anti.on_left(TEL, depart).expect("départ programmé");
        // Second ParticipantDisconnected of the same peer: ignored, even after
        // the grace, as long as it is within the 2500 ms.
        assert!(anti.on_left(TEL, depart + Duration::from_millis(2)).is_none());
        assert!(anti.fire(TEL, jeton));
        assert!(anti.on_left(TEL, depart + Duration::from_millis(2400)).is_none());
        assert!(
            anti.on_left(TEL, depart + Duration::from_millis(2500)).is_some(),
            "la fenêtre passée, un nouveau départ est un vrai départ"
        );
    }

    #[test]
    fn un_retour_en_double_pres_d_un_rebond_est_tu() {
        let mut anti = AntiRebond::default();
        let depart = Instant::now();
        assert!(anti.on_left(TEL, depart).is_some());
        let rebond = depart + Duration::from_millis(5);
        assert!(!anti.on_joined(TEL, rebond), "clignotement : silence");
        let doublon = rebond + Duration::from_millis(2000);
        assert!(
            !anti.on_joined(TEL, doublon),
            "le même retour, annoncé en double, reste tu"
        );
        assert!(anti.bounced_back.get(TEL).is_none(), "la marque est consommée");
    }

    #[test]
    fn un_retour_apres_la_fenetre_de_doublon_sonne() {
        let mut anti = AntiRebond::default();
        let depart = Instant::now();
        assert!(anti.on_left(TEL, depart).is_some());
        let rebond = depart + Duration::from_millis(5);
        assert!(!anti.on_joined(TEL, rebond));
        // Exactly 3000 ms: the mark is stale (strict comparison).
        assert!(anti.on_joined(TEL, rebond + Duration::from_millis(3000)));
    }

    #[test]
    fn un_vrai_depart_deux_secondes_apres_une_reconnexion_n_est_pas_avale() {
        // Case seen with a real phone: arrival, reconnection, real departure 2
        // s later, real return 20 s after that.
        let mut anti = AntiRebond::default();
        let arrivee = Instant::now();
        assert!(anti.on_joined(TEL, arrivee));

        let reconnexion = arrivee + Duration::from_secs(12);
        let jeton = anti.on_left(TEL, reconnexion).expect("départ programmé");
        assert!(!anti.on_joined(TEL, reconnexion + Duration::from_millis(1)));
        assert!(!anti.fire(TEL, jeton), "retour dans la grâce : annulé");

        let vrai_depart = reconnexion + Duration::from_secs(2);
        let jeton = anti
            .on_left(TEL, vrai_depart)
            .expect("le retour a effacé la marque de départ récent");
        assert!(anti.fire(TEL, jeton));

        let vrai_retour = vrai_depart + Duration::from_secs(20);
        assert!(
            anti.on_joined(TEL, vrai_retour),
            "la marque de rebond est périmée, la vraie arrivée sonne"
        );
    }

    #[test]
    fn reset_efface_les_departs_en_attente() {
        let mut anti = AntiRebond::default();
        let depart = Instant::now();
        let jeton = anti.on_left(TEL, depart).expect("départ programmé");
        anti.reset();
        assert!(!anti.fire(TEL, jeton), "plus rien ne sonne après un départ du salon");
        assert!(
            anti.on_left(TEL, depart).is_some(),
            "la marque de départ récent est effacée elle aussi"
        );
    }
}
