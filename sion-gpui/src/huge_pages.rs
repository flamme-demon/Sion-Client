//! Transparent huge pages, opted out for this process.
//!
//! Arch, Manjaro and Fedora ship `transparent_hugepage=always` with
//! `khugepaged/max_ptes_none=511`: any 2 MiB-aligned range of anonymous memory
//! with a single touched page may be backed by a whole 2 MiB page. jemalloc,
//! glibc arenas and the GPU driver all hand out such ranges sparsely. An idle
//! development preview measured 235 MB anonymous, 164 MB of it in huge pages,
//! against 88 MB with them off; a real session held 182 MB of huge pages.
//!
//! The kernel switch below makes `always` behave like `madvise` for this
//! process: ranges that ask for huge pages with `MADV_HUGEPAGE` still get them.
//! Kernels older than 6.18 lack that refinement and refuse the flag; huge
//! pages are then turned off for the process. The setting is inherited by
//! child processes (`xdg-open`, yt-dlp, the updater), which then get the
//! `madvise` behaviour that Debian and Ubuntu use by default.

use std::ffi::{c_int, c_ulong};

const PR_SET_THP_DISABLE: c_int = 41;
/// `<linux/prctl.h>`, Linux 6.18.
const PR_THP_DISABLE_EXCEPT_ADVISED: c_ulong = 1 << 1;

unsafe extern "C" {
    fn prctl(option: c_int, ...) -> c_int;
}

/// Opts this process out of unrequested huge pages. Call first in `main`:
/// memory already backed by huge pages stays so until freed.
/// `SION_HUGE_PAGES=1` keeps the system behaviour, to compare.
pub fn opt_out() {
    if std::env::var_os("SION_HUGE_PAGES").is_some_and(|value| value == "1") {
        return;
    }
    let set = |flags: c_ulong| {
        // SAFETY: documented prctl option; the unused arguments must be zero.
        unsafe { prctl(PR_SET_THP_DISABLE, 1 as c_ulong, flags, 0 as c_ulong, 0 as c_ulong) == 0 }
    };
    if !set(PR_THP_DISABLE_EXCEPT_ADVISED) {
        set(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PR_GET_THP_DISABLE: c_int = 42;

    #[test]
    fn le_noyau_retient_le_refus_des_pages_geantes() {
        // Test binaries run each test in a thread of one process: the flag is
        // process-wide, harmless for the other tests.
        opt_out();
        // SAFETY: documented prctl option with zero arguments.
        let state = unsafe { prctl(PR_GET_THP_DISABLE, 0 as c_ulong, 0 as c_ulong, 0 as c_ulong, 0 as c_ulong) };
        assert!(state & 1 == 1, "état {state}");
    }
}
