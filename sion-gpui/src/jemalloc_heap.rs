//! jemalloc, the allocator of the Rust allocations of this binary (`main.rs`).
//!
//! The `[resources]` report publishes its totals: what the Rust code really
//! holds (`allocated`) and what jemalloc keeps resident around it.
//!
//! To know *who* holds this memory: start Sion with
//! `_RJEM_MALLOC_CONF=prof:true` (jemalloc only samples the allocations under
//! this condition) and `SION_HEAP_PROFILE=<folder>`. A heap profile is then
//! written there two minutes after the start, then every five minutes, to read
//! with `jeprof --text --inuse_space <binary> <profile>`. Writing a name in
//! `<folder>/demande` gives `<name>.heap` and `<name>.json` (the `[resources]`
//! report) at once: a before and an after for each repeated action tell whether
//! it leaves memory behind.
use serde::Serialize;
use std::ffi::{CStr, CString, c_char};
use std::path::Path;

/// Totals of jemalloc for the `[resources]` lines.
#[derive(Serialize)]
pub struct Heap {
    /// Bytes allocated by the Rust code and not freed yet.
    allocated_bytes: u64,
    /// Pages taken by these allocations, fragmentation included.
    active_bytes: u64,
    /// Resident pages held by jemalloc: active ones, metadata and freed pages
    /// it has not given back to the system yet.
    resident_bytes: u64,
    /// Internal metadata of jemalloc.
    metadata_bytes: u64,
}

fn read(name: &CStr) -> Option<u64> {
    let mut value = 0usize;
    let mut size = size_of::<usize>();
    // SAFETY: `name` designates a read-only `size_t` statistic; the given size
    // is that of `value`.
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
    // jemalloc freezes its statistics at each "epoch": advancing it refreshes
    // them.
    let mut epoch = 1u64;
    let mut size = size_of::<u64>();
    // SAFETY: `epoch` is read and written as a `uint64_t`.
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

/// Writes the heap profile to `path`. Fails (`false`) when Sion was not started
/// with `_RJEM_MALLOC_CONF=prof:true`.
pub fn dump_profile(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut pointer: *const c_char = path.as_ptr();
    // SAFETY: `prof.dump` receives a `const char *` to a NUL-terminated path,
    // alive during the whole call.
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

/// Minutes after the start when `SION_HEAP_PROFILE` receives a profile: the
/// startup (two minutes), then every five minutes.
pub fn profile_due(minute: u64) -> bool {
    minute == 2 || (minute > 0 && minute.is_multiple_of(5))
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
