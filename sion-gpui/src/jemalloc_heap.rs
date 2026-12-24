//! jemalloc, l'allocateur des allocations Rust de ce binaire (`main.rs`).
//!
//! Le relevé `[resources]` en publie les totaux : ce que le code Rust tient
//! vraiment (`allocated`) et ce que jemalloc garde résident autour.
//!
//! Pour savoir *qui* tient cette mémoire : lancer Sion avec
//! `_RJEM_MALLOC_CONF=prof:true` (jemalloc n'échantillonne les allocations
//! qu'à cette condition) et `SION_HEAP_PROFILE=<dossier>`. Un profil du tas y
//! est alors écrit deux minutes après le lancement puis toutes les cinq
//! minutes, à lire avec `jeprof --text --inuse_space <binaire> <profil>`.
//! Écrire un nom dans `<dossier>/demande` donne aussitôt `<nom>.heap` et
//! `<nom>.json` (le relevé `[resources]`) : un avant et un après chaque geste
//! répété disent si ce geste laisse de la mémoire derrière lui.
use serde::Serialize;
use std::ffi::{CStr, CString, c_char};
use std::path::Path;

/// Totaux de jemalloc pour le `[resources]`.
#[derive(Serialize)]
pub struct Heap {
    /// Octets alloués par le code Rust et pas encore libérés.
    allocated_bytes: u64,
    /// Pages occupées par ces allocations, fragmentation comprise.
    active_bytes: u64,
    /// Pages résidentes tenues par jemalloc : actives, métadonnées et pages
    /// libérées qu'il n'a pas encore rendues à l'OS.
    resident_bytes: u64,
    /// Métadonnées internes de jemalloc.
    metadata_bytes: u64,
}

fn read(name: &CStr) -> Option<u64> {
    let mut value = 0usize;
    let mut size = size_of::<usize>();
    // SAFETY: `name` désigne une statistique `size_t` en lecture seule ; la
    // taille passée est celle de `value`.
    let status = unsafe {
        tikv_jemalloc_sys::mallctl(
            name.as_ptr(),
            (&raw mut value).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (status == 0).then_some(value as u64)
}

pub fn sample() -> Option<Heap> {
    // jemalloc fige ses statistiques à chaque « epoch » : l'avancer les
    // rafraîchit.
    let mut epoch = 1u64;
    let mut size = size_of::<u64>();
    // SAFETY: `epoch` se lit et s'écrit comme un `uint64_t`.
    unsafe {
        tikv_jemalloc_sys::mallctl(
            c"epoch".as_ptr(),
            (&raw mut epoch).cast(),
            &mut size,
            (&raw mut epoch).cast(),
            size_of::<u64>(),
        );
    }
    Some(Heap {
        allocated_bytes: read(c"stats.allocated")?,
        active_bytes: read(c"stats.active")?,
        resident_bytes: read(c"stats.resident")?,
        metadata_bytes: read(c"stats.metadata")?,
    })
}

/// Écrit le profil du tas dans `path`. Échoue (`false`) si Sion n'a pas été
/// lancé avec `_RJEM_MALLOC_CONF=prof:true`.
pub fn dump_profile(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut pointer: *const c_char = path.as_ptr();
    // SAFETY: `prof.dump` reçoit un `const char *` vers un chemin terminé par
    // NUL, vivant pendant tout l'appel.
    unsafe {
        tikv_jemalloc_sys::mallctl(
            c"prof.dump".as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            (&raw mut pointer).cast(),
            size_of::<*const c_char>(),
        ) == 0
    }
}

/// Minutes après le lancement où `SION_HEAP_PROFILE` reçoit un profil : le
/// démarrage (deux minutes), puis toutes les cinq minutes.
pub fn profile_due(minute: u64) -> bool {
    minute == 2 || (minute > 0 && minute % 5 == 0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn les_allocations_rust_sont_comptees() {
        const BLOCK: u64 = 64 << 20;
        const SLACK: u64 = 8 << 20;
        let before = super::sample().expect("statistiques jemalloc");
        let block = std::hint::black_box(vec![1u8; BLOCK as usize]);
        let during = super::sample().expect("statistiques jemalloc");
        assert!(during.allocated_bytes + SLACK >= before.allocated_bytes + BLOCK);
        assert!(during.resident_bytes >= during.active_bytes);
        assert!(during.active_bytes >= during.allocated_bytes);
        drop(block);
    }

    #[test]
    fn profils_au_demarrage_puis_toutes_les_cinq_minutes() {
        let due: Vec<u64> = (0..=16).filter(|m| super::profile_due(*m)).collect();
        assert_eq!(due, [2, 5, 10, 15]);
    }
}
