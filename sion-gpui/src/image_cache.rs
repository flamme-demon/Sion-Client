//! Byte-bounded LRU metadata. Recency is updated when a texture is actually
//! visible, not while constructing every off-screen library card.
use std::collections::HashMap;

pub struct ImageBudget {
    entries: HashMap<String, (usize, u64)>,
    clock: u64,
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
            bytes: 0,
            limit,
        }
    }
    pub fn touch(&mut self, key: &str) {
        self.clock = self.clock.wrapping_add(1);
        if let Some((_, used)) = self.entries.get_mut(key) {
            *used = self.clock;
        }
    }
    pub fn insert(&mut self, key: String, bytes: usize) -> Vec<String> {
        self.clock = self.clock.wrapping_add(1);
        if let Some((old, _)) = self.entries.insert(key.clone(), (bytes, self.clock)) {
            self.bytes -= old;
        }
        self.bytes += bytes;
        let mut removed = vec![];
        while self.bytes > self.limit || self.entries.len() > 256 {
            let Some(victim) = self
                .entries
                .iter()
                .filter(|(candidate, _)| **candidate != key)
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            if let Some((bytes, _)) = self.entries.remove(&victim) {
                self.bytes -= bytes;
                removed.push(victim);
            }
        }
        removed
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::ImageBudget;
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
