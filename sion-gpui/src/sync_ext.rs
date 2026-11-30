//! Poison-tolerant locks. A thread that panicked while holding a lock must not
//! take the voice engine or the interface down with it: the data it protects
//! stays usable, so the guard is recovered instead of propagating the panic.
use std::sync::{Mutex, MutexGuard, PoisonError};

pub(crate) trait LockExt<T: ?Sized> {
    /// `lock()`, recovering the guard of a poisoned mutex.
    fn lock_or_recover(&self) -> MutexGuard<'_, T>;
}

impl<T: ?Sized> LockExt<T> for Mutex<T> {
    fn lock_or_recover(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::LockExt;
    use std::sync::{Arc, Mutex};

    #[test]
    fn a_poisoned_mutex_still_hands_out_its_data() {
        let shared = Arc::new(Mutex::new(1));
        let clone = shared.clone();
        let _ = std::thread::spawn(move || {
            let _guard = clone.lock().unwrap();
            panic!("poison");
        })
        .join();
        assert!(shared.is_poisoned());
        *shared.lock_or_recover() += 1;
        assert_eq!(*shared.lock_or_recover(), 2);
    }
}
