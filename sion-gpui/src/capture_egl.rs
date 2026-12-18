//! Rend la mémoire graphique que le partage d'écran Wayland laisse derrière lui.
//!
//! Pour lire les images DMA-BUF du portail, libwebrtc (`EglDmaBuf`) ouvre à
//! chaque partage deux sortes d'affichages EGL et n'appelle jamais
//! `eglTerminate` sur aucun :
//!
//! - un affichage « plateforme » : `eglGetPlatformDisplay(EGL_PLATFORM_WAYLAND_KHR,
//!   EGL_DEFAULT_DISPLAY)`, initialisé dès la création ;
//! - un affichage GBM par carte graphique (`EglDrmDevice`), initialisé quand le
//!   portail livre des tampons de cette carte : `gbm_create_device` sur le nœud
//!   de rendu, puis `eglGetPlatformDisplayEXT(EGL_PLATFORM_GBM_KHR, gbm)`. Son
//!   destructeur détruit le contexte, puis le périphérique GBM, mais laisse
//!   l'affichage initialisé.
//!
//! Surtout, `EglDrmDevice::ImageFromDmaBuf` rend son contexte GL courant sur le
//! fil PipeWire à chaque image et ne le délie jamais (vérifié dans le code
//! compilé : un seul `eglMakeCurrent` dans la fonction). Le destructeur tourne
//! sur un autre fil : son `eglMakeCurrent(NONE)` ne délie rien, et
//! `eglDestroyContext` ne peut que marquer un contexte encore courant ailleurs.
//! Le contexte (et son fil `gl0`) ne meurt donc jamais, et même
//! `eglTerminate` ne peut plus libérer l'écran DRI : chaque partage en ajoute un.
//!
//! Mesa garde alors l'écran DRI, ses fils (`gl0`, `cs0`, `gdrv0`, `sh0`…), une
//! connexion au nœud de rendu (trois descripteurs) et le cache de tampons du
//! pilote jusqu'à la fermeture de Sion : 78 à 104 Mo de GTT (de la RAM système
//! réservée au GPU, absente du RSS) et 55 à 60 Mo de VRAM sur une Radeon après
//! un partage 1440p (relevés des 15 et 17/12). Sur amdgpu, cette mémoire
//! apparaît sur le client DRM de wgpu et non sur celui d'EGL : libdrm_amdgpu ne
//! garde qu'un périphérique par GPU et par processus, celui du premier
//! descripteur ouvert (le client EGL ne montre que 2 Mo).
//!
//! libwebrtc est livré compilé : on ne peut pas corriger ses destructeurs.
//! Sion termine donc lui-même ces affichages :
//!
//! - après chaque image, il délie le contexte courant du fil PipeWire : libwebrtc
//!   y rend alors le tampon (`pw_stream_queue_buffer`, stub de chargement
//!   différé lié dans le binaire), et `build.rs` fait passer cet appel par
//!   `__wrap_pw_stream_queue_buffer`. libwebrtc relie le contexte à l'image
//!   suivante ;
//! - l'affichage GBM juste avant que libwebrtc ne détruise son périphérique
//!   (`__wrap_gbm_device_destroy`, même principe) ;
//! - l'affichage Wayland une fois le dernier capturer détruit (`Garde`).
//!
//! Mesa rend le même affichage pour les mêmes paramètres, et un partage
//! suivant le réinitialise normalement. Seul un affichage initialisé est
//! terminé (`eglQueryString` échoue sur les autres). L'état du GPU (fils Mesa,
//! connexions DRM) est journalisé à la fin du partage, puis 3 s après, pour
//! vérifier la libération sur la machine de l'utilisateur. Le premier
//! correctif (17/12) ne terminait que l'affichage Wayland : il n'a rien rendu
//! dans une vraie session, `gl0` et la mémoire étaient toujours là. Reproduit
//! en C avec le comportement réel (contexte jamais délié) : `eglTerminate` seul
//! ne rend rien et chaque partage ajoute 14 à 32 Mo de GTT et 3 à 8 fils ; avec
//! la déliaison par image en plus, on revient à zéro après chaque partage.
//! wgpu n'est pas concerné : son repli OpenGL sous Wayland ouvre l'affichage de
//! la fenêtre, pas ces affichages.

use std::sync::Mutex;

/// Captures vivantes. Le verrou couvre aussi la libération : un capturer créé
/// pendant celle-ci attend qu'elle soit finie.
static CAPTURES: Mutex<usize> = Mutex::new(0);

/// À créer avant le `DesktopCapturer` et à détruire après lui : le dernier
/// gardien détruit termine l'affichage EGL laissé par libwebrtc.
pub struct Garde(());

impl Garde {
    pub fn new() -> Self {
        *CAPTURES.lock().unwrap_or_else(|poison| poison.into_inner()) += 1;
        Self(())
    }
}

impl Drop for Garde {
    fn drop(&mut self) {
        let mut captures = CAPTURES.lock().unwrap_or_else(|poison| poison.into_inner());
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
    // Le chemin DMA-BUF n'existe que sous Wayland.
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

/// Termine l'affichage EGL `(platform, native)` s'il a été initialisé, et dit
/// s'il l'a fait. `RTLD_NOLOAD` ne charge rien : sans libEGL déjà chargée
/// (partage en mémoire partagée, ou EGL indisponible), il n'y a rien à rendre.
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
    // SAFETY: les pointeurs viennent de la libEGL du processus et ont les
    // signatures EGL 1.5 ; la liste d'attributs est vide, comme chez libwebrtc.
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
            // EGL_VERSION n'est lisible que sur un affichage initialisé.
            if !display.is_null() && !query(display, EGL_VERSION).is_null() {
                done = terminate(display) != 0;
            }
        }
        dlclose(egl);
        done
    }
}

/// `build.rs` fait passer les appels de libwebrtc à `gbm_device_destroy` par
/// ici (`-Wl,--wrap`) : l'affichage EGL bâti sur ce périphérique est terminé
/// avant sa destruction, sans quoi Mesa le garde initialisé jusqu'à la sortie.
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
    // SAFETY: même appel que libwebrtc, vers le trampoline de libgbm.
    unsafe { __real_gbm_device_destroy(device) }
}

/// Fonctions EGL du fil courant, résolues dans la libEGL déjà chargée par
/// libwebrtc. Gardées dès qu'elles sont trouvées ; sans libEGL (partage en
/// mémoire partagée), rien n'est gardé et rien n'est à délier.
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
    // SAFETY: RTLD_NOLOAD ne charge rien. La référence ouverte ici n'est jamais
    // fermée : les pointeurs gardés restent valides jusqu'à la sortie.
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

/// `build.rs` fait passer les appels de libwebrtc à `pw_stream_queue_buffer`
/// par ici (`-Wl,--wrap`). Sur le fil PipeWire du partage, l'image vient d'être
/// lue par `ImageFromDmaBuf`, qui laisse son contexte courant : il est délié
/// avant de rendre le tampon, pour que le destructeur de libwebrtc puisse le
/// détruire et `eglTerminate` libérer l'écran à la fin du partage.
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
        // SAFETY: fonctions EGL du fil courant, sans effet sur les autres fils ;
        // EGL_NO_SURFACE et EGL_NO_CONTEXT valent NULL.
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
    // SAFETY: même appel que libwebrtc, vers le stub de libpipewire.
    unsafe { __real_pw_stream_queue_buffer(stream, buffer) }
}

/// Fils de Mesa (nommés « processus:file ») et connexions DRM du processus,
/// avec leur mémoire, pour vérifier la libération dans le journal.
#[cfg(all(not(test), target_os = "linux"))]
fn etat_gpu() -> String {
    let mut fils = Vec::new();
    if let Ok(tasks) = std::fs::read_dir("/proc/self/task") {
        for task in tasks.flatten() {
            if let Ok(name) = std::fs::read_to_string(task.path().join("comm")) {
                if let Some((_, queue)) = name.trim().split_once(':') {
                    fils.push(queue.to_string());
                }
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
