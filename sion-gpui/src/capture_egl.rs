//! Gives back the graphics memory that the Wayland screen share leaves behind.
//!
//! To read the DMA-BUF pictures of the portal, libwebrtc (`EglDmaBuf`) opens two
//! kinds of EGL displays at each share and never calls `eglTerminate` on any:
//!
//! - a "platform" display: `eglGetPlatformDisplay(EGL_PLATFORM_WAYLAND_KHR,
//!   EGL_DEFAULT_DISPLAY)`, initialised at creation;
//! - a GBM display per graphics card (`EglDrmDevice`), initialised when the portal
//!   delivers buffers of this card: `gbm_create_device` on the render node, then
//!   `eglGetPlatformDisplayEXT(EGL_PLATFORM_GBM_KHR, gbm)`. Its destructor destroys
//!   the context, then the GBM device, but leaves the display initialised.
//!
//! Above all, `EglDrmDevice::ImageFromDmaBuf` makes its GL context current on the
//! PipeWire thread at each picture and never releases it (checked in the compiled
//! code: a single `eglMakeCurrent` in the function). The destructor runs on another
//! thread: its `eglMakeCurrent(NONE)` releases nothing, and `eglDestroyContext` can
//! only mark a context that is still current elsewhere. The context (and its `gl0`
//! thread) therefore never dies, and even `eglTerminate` can no longer free the DRI
//! screen: each share adds one.
//!
//! Mesa then keeps the DRI screen, its threads (`gl0`, `cs0`, `gdrv0`, `sh0`…), a
//! connection to the render node (three descriptors) and the buffer cache of the
//! driver until Sion closes: 78 to 104 MB of GTT (system RAM reserved for the GPU,
//! absent from the RSS) and 55 to 60 MB of VRAM on a Radeon after a 1440p share. On
//! amdgpu, this memory appears on the DRM client of wgpu and not on that of EGL:
//! libdrm_amdgpu keeps a single device per GPU and per process, that of the first
//! descriptor opened (the EGL client only shows 2 MB).
//!
//! libwebrtc is shipped compiled: its destructors cannot be fixed. Sion therefore
//! terminates these displays itself:
//!
//! - after each picture, it releases the current context of the PipeWire thread:
//!   libwebrtc gives the buffer back there (`pw_stream_queue_buffer`, lazy loading
//!   stub linked in the binary), and `build.rs` routes this call through
//!   `__wrap_pw_stream_queue_buffer`. libwebrtc binds the context again at the next
//!   picture;
//! - the GBM display just before libwebrtc destroys its device
//!   (`__wrap_gbm_device_destroy`, same principle);
//! - the Wayland display once the last capturer is destroyed (`Garde`).
//!
//! Mesa returns the same display for the same parameters, and a later share
//! initialises it again normally. Only an initialised display is terminated
//! (`eglQueryString` fails on the others). The state of the GPU (Mesa threads, DRM
//! connections) is logged at the end of the share, then 3 s later, to check the
//! release on the machine of the user. Terminating the Wayland display alone gives
//! nothing back: `gl0` and the memory stay. Reproduced in C with the real behaviour
//! (context never released): `eglTerminate` alone frees nothing and each share adds
//! 14 to 32 MB of GTT and 3 to 8 threads; with the release after each picture too,
//! everything goes back to zero after each share. wgpu is not concerned: its OpenGL
//! fallback on Wayland opens the display of the window, not these ones.

use crate::sync_ext::LockExt;
use std::sync::Mutex;

/// Living captures. The lock also covers the release: a capturer created during
/// it waits until it is finished.
static CAPTURES: Mutex<usize> = Mutex::new(0);

/// To create before the `DesktopCapturer` and to destroy after it: the last
/// guard destroyed terminates the EGL display left by libwebrtc.
pub struct Garde(());

impl Garde {
    pub fn new() -> Self {
        *CAPTURES.lock_or_recover() += 1;
        Self(())
    }
}

impl Drop for Garde {
    fn drop(&mut self) {
        let mut captures = CAPTURES.lock_or_recover();
        *captures = captures.saturating_sub(1);
        if *captures == 0 {
            liberer();
        }
    }
}

#[cfg(test)]
static LIBERATIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(test)]
fn liberer() {
    LIBERATIONS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

#[cfg(all(not(test), target_os = "linux"))]
fn liberer() {
    const EGL_PLATFORM_WAYLAND_KHR: u32 = 0x31D8;
    // The DMA-BUF path only exists on Wayland.
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return;
    }
    if terminer(EGL_PLATFORM_WAYLAND_KHR, std::ptr::null_mut()) {
        log::info!("[Sion][partage] affichage EGL Wayland de la capture terminé");
    }
    log::info!("[Sion][partage] état GPU à la fin du partage : {}", etat_gpu());
    let _ = std::thread::Builder::new()
        .name("sion-egl-etat".into())
        .spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(3));
            log::info!("[Sion][partage] état GPU 3 s après le partage : {}", etat_gpu());
        });
}

/// Terminates the EGL display `(platform, native)` when it was initialised, and
/// tells whether it did. `RTLD_NOLOAD` loads nothing: without a libEGL already
/// loaded (share through shared memory, or EGL unavailable), there is nothing
/// to give back.
#[cfg(target_os = "linux")]
fn terminer(platform: u32, native: *mut std::ffi::c_void) -> bool {
    use std::ffi::{c_char, c_int, c_void};
    const RTLD_NOW: c_int = 2;
    const RTLD_NOLOAD: c_int = 4;
    const EGL_VERSION: i32 = 0x3054;
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> c_int;
    }
    type GetPlatformDisplay =
        unsafe extern "C" fn(u32, *mut c_void, *const isize) -> *mut c_void;
    type QueryString = unsafe extern "C" fn(*mut c_void, i32) -> *const c_char;
    type Terminate = unsafe extern "C" fn(*mut c_void) -> u32;
    // SAFETY: the pointers come from the libEGL of the process and have the EGL
    // 1.5 signatures; the attribute list is empty, as in libwebrtc.
    unsafe {
        let egl = dlopen(c"libEGL.so.1".as_ptr(), RTLD_NOW | RTLD_NOLOAD);
        if egl.is_null() {
            return false;
        }
        let get = dlsym(egl, c"eglGetPlatformDisplay".as_ptr());
        let query = dlsym(egl, c"eglQueryString".as_ptr());
        let terminate = dlsym(egl, c"eglTerminate".as_ptr());
        let mut done = false;
        if !get.is_null() && !query.is_null() && !terminate.is_null() {
            let get: GetPlatformDisplay = std::mem::transmute(get);
            let query: QueryString = std::mem::transmute(query);
            let terminate: Terminate = std::mem::transmute(terminate);
            let display = get(platform, native, std::ptr::null());
            // EGL_VERSION can only be read on an initialised display.
            if !display.is_null() && !query(display, EGL_VERSION).is_null() {
                done = terminate(display) != 0;
            }
        }
        dlclose(egl);
        done
    }
}

/// `build.rs` routes the calls of libwebrtc to `gbm_device_destroy` through
/// here (`-Wl,--wrap`): the EGL display built on this device is terminated
/// before its destruction, otherwise Mesa keeps it initialised until the exit.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __wrap_gbm_device_destroy(device: *mut std::ffi::c_void) {
    const EGL_PLATFORM_GBM_KHR: u32 = 0x31D7;
    unsafe extern "C" {
        fn __real_gbm_device_destroy(device: *mut std::ffi::c_void);
    }
    if !device.is_null() && terminer(EGL_PLATFORM_GBM_KHR, device) {
        log::info!("[Sion][partage] affichage EGL GBM de la capture terminé");
    }
    // SAFETY: same call as libwebrtc, to the trampoline of libgbm.
    unsafe { __real_gbm_device_destroy(device) }
}

/// EGL functions of the current thread, resolved in the libEGL already loaded
/// by libwebrtc. Kept as soon as they are found; without libEGL (share through
/// shared memory), nothing is kept and there is nothing to release.
#[cfg(target_os = "linux")]
struct EglCourant {
    current_context: unsafe extern "C" fn() -> *mut std::ffi::c_void,
    current_display: unsafe extern "C" fn() -> *mut std::ffi::c_void,
    make_current: unsafe extern "C" fn(
        *mut std::ffi::c_void,
        *mut std::ffi::c_void,
        *mut std::ffi::c_void,
        *mut std::ffi::c_void,
    ) -> u32,
}

#[cfg(target_os = "linux")]
fn egl_courant() -> Option<&'static EglCourant> {
    use std::ffi::{c_char, c_int, c_void};
    static EGL: std::sync::OnceLock<EglCourant> = std::sync::OnceLock::new();
    if let Some(egl) = EGL.get() {
        return Some(egl);
    }
    const RTLD_NOW: c_int = 2;
    const RTLD_NOLOAD: c_int = 4;
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    // SAFETY: RTLD_NOLOAD loads nothing. The reference opened here is never
    // closed: the kept pointers stay valid until the exit.
    unsafe {
        let egl = dlopen(c"libEGL.so.1".as_ptr(), RTLD_NOW | RTLD_NOLOAD);
        if egl.is_null() {
            return None;
        }
        let context = dlsym(egl, c"eglGetCurrentContext".as_ptr());
        let display = dlsym(egl, c"eglGetCurrentDisplay".as_ptr());
        let make_current = dlsym(egl, c"eglMakeCurrent".as_ptr());
        if context.is_null() || display.is_null() || make_current.is_null() {
            return None;
        }
        Some(EGL.get_or_init(|| EglCourant {
            current_context: std::mem::transmute(context),
            current_display: std::mem::transmute(display),
            make_current: std::mem::transmute(make_current),
        }))
    }
}

/// `build.rs` routes the calls of libwebrtc to `pw_stream_queue_buffer` through
/// here (`-Wl,--wrap`). On the PipeWire thread of the share, the picture has
/// just been read by `ImageFromDmaBuf`, which leaves its context current: it is
/// released before the buffer is given back, so that the destructor of
/// libwebrtc can destroy it and `eglTerminate` free the screen at the end of
/// the share.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __wrap_pw_stream_queue_buffer(
    stream: *mut std::ffi::c_void,
    buffer: *mut std::ffi::c_void,
) -> std::ffi::c_int {
    unsafe extern "C" {
        fn __real_pw_stream_queue_buffer(
            stream: *mut std::ffi::c_void,
            buffer: *mut std::ffi::c_void,
        ) -> std::ffi::c_int;
    }
    if let Some(egl) = egl_courant() {
        // SAFETY: EGL functions of the current thread, without effect on the
        // other threads; EGL_NO_SURFACE and EGL_NO_CONTEXT are NULL.
        unsafe {
            if !(egl.current_context)().is_null() {
                let display = (egl.current_display)();
                if !display.is_null() {
                    let null = std::ptr::null_mut();
                    (egl.make_current)(display, null, null, null);
                }
            }
        }
    }
    // SAFETY: same call as libwebrtc, to the stub of libpipewire.
    unsafe { __real_pw_stream_queue_buffer(stream, buffer) }
}

/// Mesa threads (named "process:queue") and DRM connections of the process,
/// with their memory, to check the release in the log.
#[cfg(all(not(test), target_os = "linux"))]
fn etat_gpu() -> String {
    let mut fils = Vec::new();
    if let Ok(tasks) = std::fs::read_dir("/proc/self/task") {
        for task in tasks.flatten() {
            if let Ok(name) = std::fs::read_to_string(task.path().join("comm"))
                && let Some((_, queue)) = name.trim().split_once(':') {
                    fils.push(queue.to_string());
                }
        }
    }
    fils.sort();
    let mut clients: Vec<(String, String)> = Vec::new();
    if let Ok(fds) = std::fs::read_dir("/proc/self/fdinfo") {
        for fd in fds.flatten() {
            let Ok(info) = std::fs::read_to_string(fd.path()) else { continue };
            let field = |key: &str| {
                info.lines()
                    .find_map(|line| line.strip_prefix(key))
                    .map(|value| value.trim().to_string())
            };
            let Some(id) = field("drm-client-id:") else { continue };
            if clients.iter().any(|(known, _)| *known == id) {
                continue;
            }
            let memoire = format!(
                "gtt {} vram {}",
                field("drm-resident-gtt:").unwrap_or_default(),
                field("drm-resident-vram:").unwrap_or_default()
            );
            clients.push((id, memoire));
        }
    }
    let clients: Vec<String> =
        clients.into_iter().map(|(id, memoire)| format!("{id} ({memoire})")).collect();
    format!("fils Mesa [{}] ; clients DRM [{}]", fils.join(", "), clients.join(" ; "))
}

#[cfg(all(not(test), not(target_os = "linux")))]
fn liberer() {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    #[test]
    fn only_the_last_capture_releases_the_display() {
        let avant = LIBERATIONS.load(Ordering::SeqCst);
        let premiere = Garde::new();
        let seconde = Garde::new();
        drop(premiere);
        assert_eq!(LIBERATIONS.load(Ordering::SeqCst), avant);
        drop(seconde);
        assert_eq!(LIBERATIONS.load(Ordering::SeqCst), avant + 1);
    }
}
