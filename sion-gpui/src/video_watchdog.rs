//! Reception watchdog of the remote screen shares.
//!
//! A share may freeze on the receiving side: the sender still publishes, but no
//! decoded picture arrives any more. This module decides, only from the
//! received pictures and the state of the publication, when to unsubscribe then
//! subscribe the track again to restart the decoder. It knows neither LiveKit
//! nor GPUI: `voice.rs` provides the clock (`Instant`), reports each picture
//! and runs the decisions.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Silence accepted before a share is considered frozen.
pub const STALL_AFTER: Duration = Duration::from_secs(10);
/// Delay between the unsubscription and the new subscription.
pub const RESUBSCRIBE_GAP: Duration = Duration::from_secs(1);
/// Smallest gap between two recoveries of a same key, limited to the last one.
pub const BACKOFF: [Duration; 5] = [
    Duration::from_secs(10),
    Duration::from_secs(20),
    Duration::from_secs(40),
    Duration::from_secs(80),
    Duration::from_secs(120),
];
/// Smooth period that resets the recovery counter.
pub const HEALTHY_RESET: Duration = Duration::from_secs(30);
/// Gap between two pictures that interrupts the smooth period.
pub const HEALTHY_GAP: Duration = Duration::from_secs(2);
/// Logging window of the received rate.
pub const RATE_WINDOW: Duration = Duration::from_secs(30);

/// What the event loop must do with a watched share.
#[derive(Clone, Debug, PartialEq)]
pub enum StallAction {
    /// The stream is frozen: unsubscribe the track and remove its pump.
    Unsubscribe {
        key: String,
        attempt: u32,
        silent_for: Duration,
    },
    /// The unsubscription delay is over: subscribe the track again.
    Resubscribe { key: String, attempt: u32 },
    /// Rate received during the last logging window.
    Rate {
        key: String,
        frames: u32,
        per_second: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Silence being measured.
    Surveille,
    /// Track unsubscribed, new subscription to come.
    Desabonne { depuis: Instant },
    /// New subscription requested, first picture expected.
    Reabonne { depuis: Instant },
}

/// A watched key: a single entry, whatever the number of attempts.
#[derive(Debug)]
struct Entree {
    sid: String,
    /// Since when the silence is counted (subscription, new subscription, shown
    /// again).
    armee_depuis: Instant,
    derniere_image: Option<Instant>,
    eligible: bool,
    essais: u32,
    dernier_essai: Option<Instant>,
    phase: Phase,
    /// The first picture of the new pump must report the recovery, only once.
    attend_premiere: bool,
    fenetre_debut: Instant,
    fenetre_images: u32,
    /// Start of the current smooth period (pictures without a gap longer than
    /// `HEALTHY_GAP`).
    fluide_depuis: Option<Instant>,
}

#[derive(Default, Debug)]
pub struct StallWatchdog {
    entrees: HashMap<String, Entree>,
}

impl StallWatchdog {
    /// Subscription (or new subscription) of a share. A different SID is a new
    /// track: the attempts of the old one are not inherited. The same SID is a
    /// new pump after a recovery: the attempt counter and the wait for the
    /// first picture stay, but the silence starts again from zero.
    pub fn watch(&mut self, key: &str, sid: &str, now: Instant) {
        if let Some(entree) = self.entrees.get_mut(key)
            && entree.sid == sid {
                entree.phase = Phase::Surveille;
                entree.armee_depuis = now;
                entree.derniere_image = None;
                entree.fluide_depuis = None;
                entree.fenetre_debut = now;
                entree.fenetre_images = 0;
                return;
            }
        self.entrees.insert(
            key.to_owned(),
            Entree {
                sid: sid.to_owned(),
                armee_depuis: now,
                derniere_image: None,
                eligible: true,
                essais: 0,
                dernier_essai: None,
                phase: Phase::Surveille,
                attend_premiere: false,
                fenetre_debut: now,
                fenetre_images: 0,
                fluide_depuis: None,
            },
        );
    }

    /// Records a received picture. Returns the attempt number for the first
    /// picture that follows a new subscription, only once per recovery.
    pub fn frame(&mut self, key: &str, now: Instant) -> Option<u32> {
        let entree = self.entrees.get_mut(key)?;
        entree.fenetre_images = entree.fenetre_images.saturating_add(1);
        // A gap longer than `HEALTHY_GAP` interrupts the smooth period:
        // pictures that trickle in never reset the counter.
        match entree.derniere_image {
            Some(previous) if now.saturating_duration_since(previous) <= HEALTHY_GAP => {
                if entree.fluide_depuis.is_none() {
                    entree.fluide_depuis = Some(previous);
                }
            }
            _ => entree.fluide_depuis = Some(now),
        }
        if entree.essais > 0
            && let Some(debut) = entree.fluide_depuis
                && now.saturating_duration_since(debut) >= HEALTHY_RESET {
                    entree.essais = 0;
                    entree.dernier_essai = None;
                }
        entree.derniere_image = Some(now);
        if std::mem::take(&mut entree.attend_premiere) {
            Some(entree.essais)
        } else {
            None
        }
    }

    /// Eligibility of the key (share displayed and not muted). An unknown key
    /// is ignored. Going from hidden to visible arms the delay again: no
    /// immediate recovery when it is shown again.
    pub fn set_eligible(&mut self, key: &str, eligible: bool, now: Instant) {
        let Some(entree) = self.entrees.get_mut(key) else {
            return;
        };
        if eligible && !entree.eligible {
            entree.armee_depuis = now;
        }
        entree.eligible = eligible;
    }

    /// True between the unsubscription and the return of the pump.
    pub fn is_recovering(&self, key: &str) -> bool {
        self.entrees
            .get(key)
            .is_some_and(|entree| !matches!(entree.phase, Phase::Surveille))
    }

    pub fn keys(&self) -> Vec<String> {
        self.entrees.keys().cloned().collect()
    }

    pub fn forget(&mut self, key: &str) {
        self.entrees.remove(key);
    }

    pub fn clear(&mut self) {
        self.entrees.clear();
    }

    /// Decisions to run now, by sorted key for a stable log.
    pub fn poll(&mut self, now: Instant) -> Vec<StallAction> {
        let mut cles: Vec<String> = self.entrees.keys().cloned().collect();
        cles.sort();
        let mut actions = Vec::new();
        for key in cles {
            let Some(entree) = self.entrees.get_mut(&key) else {
                continue;
            };
            // 1. New subscription as soon as the delay is over, whatever the
            //    eligibility: a track hidden in the meantime must get its
            //    subscription back so as to leave nothing suspended.
            if let Phase::Desabonne { depuis } = entree.phase
                && now.saturating_duration_since(depuis) >= RESUBSCRIBE_GAP {
                    entree.phase = Phase::Reabonne { depuis: now };
                    entree.armee_depuis = now;
                    entree.attend_premiere = true;
                    actions.push(StallAction::Resubscribe {
                        key: key.clone(),
                        attempt: entree.essais,
                    });
                }
            // 2. Freeze: silence since the last reference, and backoff delay
            //    elapsed since the last attempt. A pump that never came back
            //    (`Reabonne` phase) is recovered in the same way.
            let silence = now.saturating_duration_since(
                entree
                    .derniere_image
                    .map_or(entree.armee_depuis, |image| image.max(entree.armee_depuis)),
            );
            let delai_ecoule = if entree.essais == 0 {
                true
            } else {
                let index = ((entree.essais - 1) as usize).min(BACKOFF.len() - 1);
                entree.dernier_essai.is_some_and(|dernier| {
                    now.saturating_duration_since(dernier) >= BACKOFF[index]
                })
            };
            if matches!(entree.phase, Phase::Surveille | Phase::Reabonne { .. })
                && entree.eligible
                && silence >= STALL_AFTER
                && delai_ecoule
            {
                entree.essais += 1;
                entree.dernier_essai = Some(now);
                entree.phase = Phase::Desabonne { depuis: now };
                entree.fluide_depuis = None;
                actions.push(StallAction::Unsubscribe {
                    key: key.clone(),
                    attempt: entree.essais,
                    silent_for: silence,
                });
            }
            // 3. Rate: a full window is logged in a calm phase; in all cases
            //    the window starts again from now.
            if now.saturating_duration_since(entree.fenetre_debut) >= RATE_WINDOW {
                let images = entree.fenetre_images;
                if entree.eligible && matches!(entree.phase, Phase::Surveille) {
                    actions.push(StallAction::Rate {
                        key: key.clone(),
                        frames: images,
                        per_second: images as f32 / RATE_WINDOW.as_secs_f32(),
                    });
                }
                entree.fenetre_debut = now;
                entree.fenetre_images = 0;
            }
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "@alice:sion.test";

    fn s(n: u64) -> Duration {
        Duration::from_millis(n * 1000)
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn aucune_reprise_avant_dix_secondes() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        assert!(
            chien.poll(t0 + s(9)).is_empty(),
            "rien ne doit partir avant 10 s de silence"
        );
        assert_eq!(
            chien.poll(t0 + s(10)),
            vec![StallAction::Unsubscribe {
                key: KEY.to_owned(),
                attempt: 1,
                silent_for: s(10),
            }]
        );
    }

    #[test]
    fn une_image_repousse_le_delai() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        assert_eq!(chien.frame(KEY, t0 + s(5)), None);
        assert!(
            chien.poll(t0 + s(14)).is_empty(),
            "9 s de silence après la dernière image"
        );
        assert_eq!(
            chien.poll(t0 + s(15)),
            vec![StallAction::Unsubscribe {
                key: KEY.to_owned(),
                attempt: 1,
                silent_for: s(10),
            }]
        );
    }

    #[test]
    fn reabonnement_apres_une_seconde() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        assert_eq!(chien.poll(t0 + s(10)).len(), 1);
        assert!(
            chien.poll(t0 + ms(10_500)).is_empty(),
            "le réabonnement attend une seconde pleine"
        );
        assert_eq!(
            chien.poll(t0 + s(11)),
            vec![StallAction::Resubscribe {
                key: KEY.to_owned(),
                attempt: 1,
            }]
        );
    }

    #[test]
    fn delai_croissant_entre_reprises() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        let mut desabonnements = Vec::new();
        for seconde in 0..=600u64 {
            let now = t0 + s(seconde);
            for action in chien.poll(now) {
                match action {
                    StallAction::Resubscribe { key, attempt } => {
                        assert_eq!(key, KEY);
                        assert_eq!(attempt as usize, desabonnements.len());
                        chien.watch(&key, "sid-1", now);
                    }
                    StallAction::Unsubscribe { attempt, .. } => {
                        assert_eq!(attempt as usize, desabonnements.len() + 1);
                        desabonnements.push(seconde);
                    }
                    StallAction::Rate { .. } => {}
                }
            }
        }
        assert_eq!(
            desabonnements,
            vec![10, 21, 41, 81, 161, 281, 401, 521],
            "10, puis 20, 40, 80 puis 120 s entre deux reprises"
        );
    }

    #[test]
    fn masquee_ne_declenche_rien() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        chien.set_eligible(KEY, false, t0 + s(1));
        assert!(
            chien.poll(t0 + s(60)).is_empty(),
            "une vidéo masquée n'est jamais reprise"
        );
        chien.set_eligible(KEY, true, t0 + s(60));
        assert!(
            chien.poll(t0 + s(69)).is_empty(),
            "le délai repart du réaffichage"
        );
        assert_eq!(
            chien.poll(t0 + s(70)),
            vec![StallAction::Unsubscribe {
                key: KEY.to_owned(),
                attempt: 1,
                silent_for: s(10),
            }]
        );
    }

    #[test]
    fn trente_secondes_fluides_remettent_a_zero() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        assert_eq!(chien.poll(t0 + s(10)).len(), 1);
        assert_eq!(
            chien.poll(t0 + s(11)),
            vec![StallAction::Resubscribe {
                key: KEY.to_owned(),
                attempt: 1,
            }]
        );
        chien.watch(KEY, "sid-1", t0 + s(11));
        assert_eq!(
            chien.frame(KEY, t0 + s(12)),
            Some(1),
            "la première image signale la reprise"
        );
        let mut instant = t0 + s(12);
        while instant < t0 + s(42) {
            instant += ms(500);
            assert_eq!(chien.frame(KEY, instant), None);
        }
        assert_eq!(instant, t0 + s(42));
        // 30 s of pictures without a gap: the counter goes back to zero, the
        // next recovery starts again from attempt 1.
        let mut suivants = Vec::new();
        for seconde in 43..=60u64 {
            for action in chien.poll(t0 + s(seconde)) {
                if let StallAction::Unsubscribe { attempt, .. } = action {
                    suivants.push((seconde, attempt));
                }
            }
        }
        assert_eq!(suivants, vec![(52, 1)]);
    }

    #[test]
    fn images_au_compte_gouttes_ne_remettent_pas_a_zero() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        assert_eq!(chien.poll(t0 + s(10)).len(), 1);
        assert_eq!(
            chien.poll(t0 + s(11)),
            vec![StallAction::Resubscribe {
                key: KEY.to_owned(),
                attempt: 1,
            }]
        );
        chien.watch(KEY, "sid-1", t0 + s(11));
        // A picture every 5 s for 60 s: no gap under 2 s, the smooth period
        // cannot reach 30 s.
        let mut instant = t0 + s(16);
        let mut premiere = true;
        while instant <= t0 + s(76) {
            let reprise = chien.frame(KEY, instant);
            if premiere {
                assert_eq!(reprise, Some(1));
                premiere = false;
            } else {
                assert_eq!(reprise, None);
            }
            instant += s(5);
        }
        let mut prochains = Vec::new();
        for seconde in 77..=90u64 {
            for action in chien.poll(t0 + s(seconde)) {
                if let StallAction::Unsubscribe { attempt, .. } = action {
                    prochains.push((seconde, attempt));
                }
            }
        }
        assert_eq!(prochains, vec![(86, 2)]);
    }

    #[test]
    fn nouveau_sid_repart_de_zero() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "A", t0);
        assert_eq!(chien.poll(t0 + s(10)).len(), 1);
        assert_eq!(chien.poll(t0 + s(11)).len(), 1);
        chien.watch(KEY, "B", t0 + s(12));
        let mut reprises = Vec::new();
        for seconde in 13..=22u64 {
            for action in chien.poll(t0 + s(seconde)) {
                if let StallAction::Unsubscribe {
                    attempt,
                    silent_for,
                    ..
                } = action
                {
                    reprises.push((seconde, attempt, silent_for));
                }
            }
        }
        assert_eq!(reprises, vec![(22, 1, s(10))]);
    }

    #[test]
    fn cadence_toutes_les_trente_secondes() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        for image in 0..900u64 {
            let _ = chien.frame(KEY, t0 + ms(image * 1000 / 30));
        }
        assert_eq!(
            chien.poll(t0 + s(30)),
            vec![StallAction::Rate {
                key: KEY.to_owned(),
                frames: 900,
                per_second: 30.0,
            }]
        );
    }

    #[test]
    fn oubli() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        chien.forget(KEY);
        assert!(chien.poll(t0 + s(60)).is_empty());
        assert_eq!(chien.frame(KEY, t0 + s(60)), None);
        chien.watch(KEY, "sid-2", t0);
        chien.clear();
        assert!(chien.keys().is_empty());
        assert!(chien.poll(t0 + s(60)).is_empty());
        assert_eq!(chien.frame(KEY, t0 + s(60)), None);
    }

    #[test]
    fn pompe_jamais_revenue() {
        let t0 = Instant::now();
        let mut chien = StallWatchdog::default();
        chien.watch(KEY, "sid-1", t0);
        assert_eq!(chien.poll(t0 + s(10)).len(), 1);
        assert_eq!(
            chien.poll(t0 + s(11)),
            vec![StallAction::Resubscribe {
                key: KEY.to_owned(),
                attempt: 1,
            }]
        );
        assert!(chien.is_recovering(KEY), "phase réabonnement");
        assert_eq!(
            chien.poll(t0 + s(21)),
            vec![StallAction::Unsubscribe {
                key: KEY.to_owned(),
                attempt: 2,
                silent_for: s(10),
            }],
            "la pompe n'est jamais revenue : nouvelle reprise"
        );
    }
}
