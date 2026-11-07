//! A room can have only one history/detail request of each kind in flight.
//! The permit is released on success, failure and task cancellation.
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

type Key = (&'static str, String);
#[derive(Clone, Default)]
pub struct RoomRequests(Arc<Mutex<HashSet<Key>>>);
pub struct Permit {
    requests: RoomRequests,
    key: Key,
}
impl RoomRequests {
    pub fn start(&self, kind: &'static str, room: &str) -> Option<Permit> {
        let key = (kind, room.to_owned());
        if !self.0.lock().unwrap().insert(key.clone()) {
            return None;
        }
        Some(Permit {
            requests: self.clone(),
            key,
        })
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        self.requests.0.lock().unwrap().remove(&self.key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn duplicate_history_is_blocked_until_a_cancelled_task_releases_it() {
        let requests = RoomRequests::default();
        let permit = requests.start("history", "!large:local").unwrap();
        assert!(requests.start("history", "!large:local").is_none());
        assert!(requests.start("details", "!large:local").is_some());
        assert!(requests.start("history", "!other:local").is_some());
        let (send, ready) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            let _permit = permit;
            let _ = send.send(());
            std::future::pending::<()>().await;
        });
        ready.await.unwrap();
        task.abort();
        let _ = task.await;
        assert!(requests.start("history", "!large:local").is_some());
    }
}
