//! Byte-bounded LRU metadata. Recency is updated when a texture is actually
//! visible, not while constructing every off-screen library card.
use std::collections::HashMap;

/// A picture that has not been on screen for this long is given back; when it
/// is needed again, it is read from the media cache.
pub const IMAGE_IDLE: std::time::Duration = std::time::Duration::from_secs(15 * 60);

struct Entry {
    bytes: usize,
    used: u64,
    /// Last frame of the interface where it was seen, and when.
    frame: u64,
    seen: std::time::Instant,
}

pub struct ImageBudget {
    entries: HashMap<String, Entry>,
    clock: u64,
    frame: u64,
    bytes: usize,
    limit: usize,
}
impl Default for ImageBudget {
    fn default() -> Self {
        Self::new(32 * 1024 * 1024)
    }
}
impl ImageBudget {
    pub fn new(limit: usize) -> Self {
        Self {
            entries: HashMap::new(),
            clock: 0,
            frame: 0,
            bytes: 0,
            limit,
        }
    }
    /// The interface is redrawn: what stays visible will be seen again in this
    /// frame, the rest starts ageing.
    pub fn next_frame(&mut self) {
        self.frame = self.frame.wrapping_add(1);
    }
    pub fn touch(&mut self, key: &str) {
        self.touch_at(key, std::time::Instant::now());
    }
    fn touch_at(&mut self, key: &str, now: std::time::Instant) {
        self.clock = self.clock.wrapping_add(1);
        if let Some(entry) = self.entries.get_mut(key) {
            entry.used = self.clock;
            entry.frame = self.frame;
            entry.seen = now;
        }
    }
    pub fn insert(&mut self, key: String, bytes: usize) -> Vec<String> {
        self.clock = self.clock.wrapping_add(1);
        let entry = Entry {
            bytes,
            used: self.clock,
            frame: self.frame,
            seen: std::time::Instant::now(),
        };
        if let Some(old) = self.entries.insert(key.clone(), entry) {
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;
        let mut removed = vec![];
        while self.bytes > self.limit || self.entries.len() > 256 {
            let Some(victim) = self
                .entries
                .iter()
                .filter(|(candidate, _)| **candidate != key)
                .min_by_key(|(_, entry)| entry.used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some(entry) = self.entries.remove(&victim) {
                self.bytes -= entry.bytes;
                removed.push(victim);
            }
        }
        removed
    }
    /// Removes and returns the pictures off screen for `idle`. Those of the last
    /// drawn frame are still displayed, however old it is: a still interface is
    /// not redrawn.
    pub fn take_idle(&mut self, now: std::time::Instant, idle: std::time::Duration) -> Vec<String> {
        let frame = self.frame;
        let removed: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                entry.frame != frame && now.saturating_duration_since(entry.seen) >= idle
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in &removed {
            if let Some(entry) = self.entries.remove(key) {
                self.bytes -= entry.bytes;
            }
        }
        removed
    }
    #[cfg(any(debug_assertions, test))]
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

/// Cooldown of a failed media: same value as the sion-matrix engine
/// (`medias.rs`: `FRAICHEUR_ECHEC` 30 s), so that a media reachable again is
/// requested without waiting for a restart.
pub const IMAGE_FAILURE_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30);
/// Link preview: a failure is only remembered for 10 s.
pub const PREVIEW_FAILURE_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(10);

/// Longest cooldown of a key that keeps failing: a dead link (permanent 403)
/// visible on screen is no longer requested every 10 s during the whole
/// session, only every 30 min at worst.
pub const MAX_FAILURE_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// Recent failures, limited in number: a key is only requested again once its
/// cooldown has elapsed, otherwise a broken picture would send a request per
/// frame. The cooldown doubles at each consecutive failure of the same key.
pub struct Failures {
    /// Last failure and number of consecutive failures.
    entries: HashMap<String, (std::time::Instant, u32)>,
    cooldown: std::time::Duration,
    limit: usize,
}
impl Failures {
    pub fn new(cooldown: std::time::Duration) -> Self {
        Self {
            entries: HashMap::new(),
            cooldown,
            limit: 512,
        }
    }
    /// Pure: `true` when nothing is remembered or the cooldown has elapsed.
    pub fn is_ready(at: Option<std::time::Instant>, now: std::time::Instant, cooldown: std::time::Duration) -> bool {
        match at {
            None => true,
            Some(at) => now.saturating_duration_since(at) >= cooldown,
        }
    }
    /// Cooldown after `failures` consecutive failures: base, ×2, ×4… limited.
    fn backoff(&self, failures: u32) -> std::time::Duration {
        self.cooldown
            .saturating_mul(1 << failures.saturating_sub(1).min(16))
            .min(MAX_FAILURE_COOLDOWN.max(self.cooldown))
    }
    pub fn note(&mut self, key: &str) {
        self.note_at(key, std::time::Instant::now());
    }
    fn note_at(&mut self, key: &str, at: std::time::Instant) {
        if !self.entries.contains_key(key) && self.entries.len() >= self.limit
            && let Some(oldest) = self.entries.iter().min_by_key(|(_, (at, _))| *at).map(|(key, _)| key.clone()) {
                self.entries.remove(&oldest);
            }
        let entry = self.entries.entry(key.to_owned()).or_insert((at, 0));
        *entry = (at, entry.1.saturating_add(1));
    }
    /// `true` when the key can be requested again. The entry stays after its
    /// cooldown so that the next failure lengthens the wait; `forget` erases
    /// it.
    pub fn ready(&mut self, key: &str) -> bool {
        match self.entries.get(key).copied() {
            None => true,
            Some((at, failures)) => {
                Self::is_ready(Some(at), std::time::Instant::now(), self.backoff(failures))
            }
        }
    }
    /// Success: the key starts from the base cooldown at the next failure.
    pub fn forget(&mut self, key: &str) {
        self.entries.remove(key);
    }
    pub fn clear(&mut self) {
        self.entries.clear();
    }
    #[cfg(test)]
    pub fn count(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::{Failures, IMAGE_IDLE, ImageBudget};
    use std::time::{Duration, Instant};

    #[test]
    fn images_off_screen_for_a_while_are_released_but_never_the_visible_ones() {
        let start = Instant::now();
        let mut budget = ImageBudget::new(1000);
        for key in ["visible", "ancienne", "recente"] {
            budget.insert(key.to_owned(), 100);
        }
        budget.next_frame();
        budget.touch_at("recente", start + IMAGE_IDLE);
        budget.next_frame();
        budget.touch_at("visible", start);
        // "visible" has not moved for a long time, but it is on screen.
        let later = start + IMAGE_IDLE + Duration::from_secs(60);
        assert_eq!(budget.take_idle(later, IMAGE_IDLE), ["ancienne"]);
        assert_eq!(budget.bytes(), 200);
        assert!(budget.take_idle(later, IMAGE_IDLE).is_empty());
        // The room changes: it ages in turn.
        budget.next_frame();
        assert_eq!(budget.take_idle(later, IMAGE_IDLE), ["visible"]);
        assert_eq!(budget.bytes(), 100);
    }

    #[test]
    fn a_failed_key_waits_for_the_cooldown_then_is_ready_again() {
        let base = Instant::now();
        let cooldown = Duration::from_secs(30);
        assert!(Failures::is_ready(None, base, cooldown));
        assert!(!Failures::is_ready(Some(base), base + Duration::from_secs(29), cooldown));
        assert!(Failures::is_ready(Some(base), base + cooldown, cooldown));
        let mut failures = Failures::new(cooldown);
        failures.note("mxc://sion.test/lent");
        assert!(!failures.ready("mxc://sion.test/lent"));
        assert_eq!(failures.count(), 1);
        assert!(failures.ready("mxc://sion.test/jamais-vu"));
        failures.clear();
        assert!(failures.ready("mxc://sion.test/lent"));
    }

    #[test]
    fn repeated_failures_double_the_cooldown_up_to_the_cap() {
        let failures = Failures::new(Duration::from_secs(10));
        assert_eq!(failures.backoff(1), Duration::from_secs(10));
        assert_eq!(failures.backoff(2), Duration::from_secs(20));
        assert_eq!(failures.backoff(4), Duration::from_secs(80));
        assert_eq!(failures.backoff(40), super::MAX_FAILURE_COOLDOWN);

        let base = Instant::now() - Duration::from_secs(15);
        let mut failures = Failures::new(Duration::from_secs(10));
        failures.note_at("lien", base);
        assert!(failures.ready("lien"), "15 s > 10 s après un seul échec");
        failures.note_at("lien", base);
        assert!(!failures.ready("lien"), "deux échecs : 20 s d'attente");
        failures.forget("lien");
        assert!(failures.ready("lien"));
    }

    #[test]
    fn failures_stay_bounded_and_the_oldest_one_is_forgotten() {
        let base = Instant::now();
        let mut failures = Failures::new(Duration::from_secs(30));
        for index in 0..513 {
            failures.note_at(&format!("k{index}"), base + Duration::from_millis(index));
        }
        assert_eq!(failures.count(), 512);
        // "k0" is the oldest: evicted, so it can be requested again at once.
        assert!(failures.ready("k0"));
        assert!(!failures.ready("k1"));
    }

    #[test]
    fn visible_images_survive_an_offscreen_cache_turnover() {
        let mut cache = ImageBudget::new(300);
        cache.insert("visible".into(), 100);
        cache.insert("offscreen".into(), 100);
        cache.insert("other".into(), 100);
        cache.touch("visible");
        assert_eq!(cache.insert("new".into(), 100), vec!["offscreen"]);
        assert_eq!(cache.bytes(), 300);
        assert!(cache.insert("visible".into(), 100).is_empty());
        assert_eq!(cache.bytes(), 300);
    }
}
