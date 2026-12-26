//! Where secrets are kept (access tokens, passphrase of the stores).
//!
//! Provided by the application: the system keyring on Linux, Windows and macOS
//! (`keyring`); none on Android, where the session keeps its secrets in its own
//! file.
use std::sync::Mutex;

pub trait Coffre: Send + Sync {
    /// The stored secret, if any.
    fn lire(&self) -> Option<String>;
    /// Like `lire`, but tells a MISSING secret (`Ok(None)`: the session is
    /// really lost) from an UNAVAILABLE keyring (`Err`: locked wallet, service
    /// not started yet…), where nothing may be erased. By default a keyring is
    /// always available.
    fn lire_verifie(&self) -> Result<Option<String>, String> {
        Ok(self.lire())
    }
    /// Stores the secret and returns `true` **only when reading it again
    /// confirms it**: a fake keyring that "succeeds" without keeping anything
    /// would lose the session at the next start.
    fn ecrire(&self, secret: &str) -> bool;
    fn effacer(&self);
}

/// Keyring in memory: tests, and platforms without one when losing the session
/// at each start is acceptable.
#[derive(Default)]
pub struct CoffreMemoire {
    secret: Mutex<Option<String>>,
    /// Simulates a keyring that refuses to write (Android, no keyring).
    pub refuse: bool,
    /// Simulates a keyring that cannot be read (locked wallet).
    pub indisponible: bool,
}

impl CoffreMemoire {
    /// A keyring that refuses any write (Android, no keyring).
    pub fn refusant() -> Self {
        Self { refuse: true, ..Default::default() }
    }

    /// A keyring that does not answer when read (locked wallet).
    pub fn indisponible() -> Self {
        Self { indisponible: true, ..Default::default() }
    }
}

impl Coffre for CoffreMemoire {
    fn lire(&self) -> Option<String> {
        self.secret.lock().unwrap().clone()
    }

    fn lire_verifie(&self) -> Result<Option<String>, String> {
        if self.indisponible {
            return Err("coffre verrouillé (simulé)".into());
        }
        Ok(self.lire())
    }

    fn ecrire(&self, secret: &str) -> bool {
        if self.refuse {
            return false;
        }
        *self.secret.lock().unwrap() = Some(secret.to_owned());
        true
    }

    fn effacer(&self) {
        *self.secret.lock().unwrap() = None;
    }
}
