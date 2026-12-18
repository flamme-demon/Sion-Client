//! glibc malloc, used by everything that is not Rust code of this binary.
//!
//! jemalloc (`main.rs`) only serves the Rust allocations of `sion-gpui`.
//! libwebrtc, FFmpeg, Mesa, PipeWire and `sion-video` (a cdylib loaded with
//! `RTLD_DEEPBIND`, so it keeps glibc's `malloc` whatever this binary exports)
//! still allocate from glibc, which grows one arena per contending thread.
//! A three-day session measured 16 arenas holding ~240 MB. Routing those
//! libraries to jemalloc is not an option: with `RTLD_DEEPBIND` a pointer
//! could be allocated by one allocator and freed by the other.
use serde::Serialize;

/// `M_ARENA_MAX` from `<malloc.h>`.
const M_ARENA_MAX: i32 = -8;
/// Arenas kept when the environment does not choose: enough for the decode
/// and WebRTC threads without one arena per thread.
const DEFAULT_ARENA_MAX: i32 = 4;

#[repr(C)]
struct Mallinfo2 {
    arena: usize,
    ordblks: usize,
    smblks: usize,
    hblks: usize,
    hblkhd: usize,
    usmblks: usize,
    fsmblks: usize,
    uordblks: usize,
    fordblks: usize,
    keepcost: usize,
}

unsafe extern "C" {
    fn mallopt(param: i32, value: i32) -> i32;
    fn malloc_trim(pad: usize) -> i32;
    fn mallinfo2() -> Mallinfo2;
}

/// Caps glibc arenas. Call first thing in `main`, before any thread exists.
/// `MALLOC_ARENA_MAX` or `GLIBC_TUNABLES` in the environment win: glibc has
/// already applied them and they stay the way to experiment.
pub fn limit_arenas() {
    if std::env::var_os("MALLOC_ARENA_MAX").is_some()
        || std::env::var_os("GLIBC_TUNABLES").is_some()
    {
        return;
    }
    // SAFETY: plain libc call with a documented parameter.
    unsafe {
        mallopt(M_ARENA_MAX, DEFAULT_ARENA_MAX);
    }
}

/// glibc heap totals over every arena, for the `[resources]` sample.
#[derive(Serialize)]
pub struct Heap {
    /// Bytes handed out and not freed yet.
    in_use_bytes: u64,
    /// Freed bytes glibc still keeps in its arenas.
    free_bytes: u64,
    /// Large blocks served by their own mmap.
    mmapped_bytes: u64,
}

pub fn sample() -> Heap {
    // SAFETY: mallinfo2 only reads allocator statistics.
    let info = unsafe { mallinfo2() };
    Heap {
        in_use_bytes: info.uordblks as u64,
        free_bytes: info.fordblks as u64,
        mmapped_bytes: info.hblkhd as u64,
    }
}

/// Gives the free pages of every arena back to the OS.
pub fn trim() {
    // SAFETY: plain libc call; it locks each arena in turn.
    unsafe {
        malloc_trim(0);
    }
}

#[cfg(test)]
mod staging;

#[cfg(test)]
mod tests {
    #[test]
    fn c_allocations_are_counted_and_trim_is_safe() {
        // 64 KiB stays under glibc's mmap threshold: these blocks live in an arena,
        // like the small allocations of libwebrtc or FFmpeg.
        const BLOCK: usize = 64 * 1024;
        const SLACK: u64 = 1024 * 1024;
        let before = super::sample();
        let blocks: Vec<_> = (0..64).map(|_| unsafe { libc_malloc(BLOCK) }).collect();
        assert!(blocks.iter().all(|block| !block.is_null()));
        let during = super::sample();
        assert!(during.in_use_bytes + SLACK >= before.in_use_bytes + (64 * BLOCK) as u64);
        for block in blocks {
            unsafe { libc_free(block) };
        }
        super::trim();
        let after = super::sample();
        assert!(after.in_use_bytes + (64 * BLOCK) as u64 <= during.in_use_bytes + SLACK);
    }

    unsafe extern "C" {
        #[link_name = "malloc"]
        fn libc_malloc(size: usize) -> *mut std::ffi::c_void;
        #[link_name = "free"]
        fn libc_free(pointer: *mut std::ffi::c_void);
    }
}
