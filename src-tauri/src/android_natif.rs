//! Java initialisations of Android, called by `SionNatif.initialiser` (Kotlin)
//! at the very start of `MainActivity.onCreate`, before Tauri starts anything.
//!
//! - **TLS**: `matrix-sdk` (reqwest 0.13) checks certificates with the store of
//!   the system through `rustls-platform-verifier`, which goes through a small
//!   Kotlin component (Gradle dependency `org.rustls:rustls-platform-verifier`)
//!   and must be initialised before the first request: without it, no
//!   connection to the Matrix server succeeds.
//! - **WebRTC**: microphone and speaker go through the Java classes of
//!   libwebrtc (`libwebrtc.jar`), which need the JavaVM and the Context of the
//!   application.

use std::sync::Mutex;
static AUDIO_VM: std::sync::OnceLock<jni::JavaVM> = std::sync::OnceLock::new();
static AUDIO_CONTEXT: std::sync::OnceLock<jni::objects::GlobalRef> = std::sync::OnceLock::new();
pub(crate) fn audio_vm() -> Option<&'static jni::JavaVM> { AUDIO_VM.get() }

/// Check before constructing a recorder: OpenSL ES cannot safely tear down a
/// recorder whose initialization failed because Android denied microphone access.
pub(crate) fn verifier_permission_micro() -> Result<(), String> {
    let vm = audio_vm().ok_or("interface audio Android indisponible")?;
    let context = AUDIO_CONTEXT.get().ok_or("contexte audio Android indisponible")?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let permission = env.new_string("android.permission.RECORD_AUDIO").map_err(|e| e.to_string())?;
    let status = env.call_method(context.as_obj(), "checkSelfPermission", "(Ljava/lang/String;)I",
        &[jni::objects::JValue::Object(permission.as_ref())])
        .and_then(|v| v.i()).map_err(|e| e.to_string())?;
    if status == 0 { Ok(()) } else { Err("autorisation du micro refusée".into()) }
}

use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::JNIEnv;

/// `SionNatif`, kept because `find_class` does not see the application classes
/// from a native thread.
static NATIVE_CLASS: std::sync::OnceLock<GlobalRef> = std::sync::OnceLock::new();

/// Calls a static method of `SionNatif` taking the context and two strings.
fn call_native(method: &str, signature: &str, first: &str, second: &str) -> Result<String, String> {
    let vm = audio_vm().ok_or("Android bridge unavailable")?;
    let context = AUDIO_CONTEXT.get().ok_or("Android context unavailable")?;
    let class: &JClass = NATIVE_CLASS.get().ok_or("Android bridge unavailable")?.as_obj().into();
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let mut call = || -> jni::errors::Result<String> {
        let first = env.new_string(first)?;
        let second = env.new_string(second)?;
        let result = env.call_static_method(class, method, signature, &[
            JValue::Object(context.as_obj()), JValue::Object(&first), JValue::Object(&second),
        ])?;
        match result.l() {
            Ok(text) if !text.is_null() => Ok(env.get_string(&JString::from(text))?.into()),
            _ => Ok(String::new()),
        }
    };
    let result = call().map_err(|e| format!("{method}: {e}"));
    if env.exception_check().unwrap_or(false) {
        // Logs the Java exception, then clears it: this thread goes back to its pool.
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    result
}

/// Copies a file to the phone's Downloads folder; returns its content URI.
pub(crate) fn save_to_downloads(path: &str, name: &str) -> Result<String, String> {
    call_native(
        "saveToDownloads",
        "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        path,
        name,
    )
}

/// Opens a content URI or a cached file with its default application.
pub(crate) fn open_file(source: &str, name: &str) -> Result<(), String> {
    call_native("openFile", "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)V", source, name).map(|_| ())
}

/// The initialisation comes before the log of Tauri: its messages wait here
/// until `journaliser_initialisation` writes them.
static RAPPORT: Mutex<Vec<(log::Level, String)>> = Mutex::new(Vec::new());

fn noter(niveau: log::Level, message: String) {
    RAPPORT.lock().unwrap_or_else(|e| e.into_inner()).push((niveau, message));
}

/// Writes to the log what the initialisation recorded (called once the log of
/// Tauri is installed).
pub fn journaliser_initialisation() {
    for (niveau, message) in RAPPORT.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
        log::log!(niveau, "{message}");
    }
}

#[no_mangle]
pub extern "system" fn Java_com_sion_client_SionNatif_initialiser<'local>(
    mut env: JNIEnv<'local>,
    classe: JClass<'local>,
    contexte: JObject<'local>,
) {
    if let Ok(vm) = env.get_java_vm() { let _ = AUDIO_VM.set(vm); }
    if let Ok(class) = env.new_global_ref(&classe) { let _ = NATIVE_CLASS.set(class); }
    // Keep only the application context for process-wide permission checks.
    if let Ok(context) = env.call_method(&contexte, "getApplicationContext", "()Landroid/content/Context;", &[])
        .and_then(|v| v.l()).and_then(|context| env.new_global_ref(context)) {
        let _ = AUDIO_CONTEXT.set(context);
    }
    initialiser_tls(&env, &contexte);
    initialiser_webrtc(&env, &contexte);
    if let Err(error) = crate::camera_capture::initialiser_android(&mut env) {
        noter(log::Level::Error, format!("[Sion][android] caméra : {error}"));
    }
}

fn initialiser_tls(env: &JNIEnv, contexte: &JObject) {
    // `rustls-platform-verifier` speaks jni 0.22, Tauri and libwebrtc jni 0.21:
    // the same JNIEnv, taken again through its raw pointer.
    let mut env22 = unsafe { jni22::EnvUnowned::from_raw(env.get_raw().cast()) };
    let brut = contexte.as_raw();
    let issue = env22
        .with_env(|e| -> Result<(), jni22::errors::Error> {
            let ctx = unsafe { jni22::objects::JObject::from_raw(e, brut.cast()) };
            rustls_platform_verifier::android::init_with_env(e, ctx)
        })
        .into_outcome();
    match issue {
        jni22::Outcome::Ok(()) => noter(log::Level::Info, "[Sion][android] vérification TLS du système prête".into()),
        jni22::Outcome::Err(e) => noter(log::Level::Error, format!("[Sion][android] vérification TLS indisponible : {e}")),
        jni22::Outcome::Panic(_) => noter(log::Level::Error, "[Sion][android] vérification TLS : panique à l'initialisation".into()),
    }
}

fn initialiser_webrtc(env: &JNIEnv, contexte: &JObject) {
    let vm = match env.get_java_vm() {
        Ok(vm) => vm,
        Err(e) => {
            noter(log::Level::Error, format!("[Sion][android] WebRTC : JavaVM introuvable : {e}"));
            return;
        }
    };
    if livekit::webrtc::android::initialize_android_context(&vm, contexte) {
        noter(log::Level::Info, "[Sion][android] WebRTC initialisé (micro et haut-parleur Java)".into());
    } else {
        noter(log::Level::Error, "[Sion][android] WebRTC : initialisation du Context refusée".into());
    }
}

/// Application killed (swiped from the recent ones):
/// `VoiceCallService.onTaskRemoved` calls this before stopping. Otherwise the
/// voice went on without an interface and the others saw a ghost participant.
#[no_mangle]
pub extern "system" fn Java_com_sion_client_SionNatif_quitterVoix<'local>(_env: JNIEnv<'local>, _classe: JClass<'local>) {
    log::info!("[Sion][android] appli fermée : départ de l'appel");
    // First the MatrixRTC membership (the others no longer see us), then the
    // LiveKit session (proper departure from the SFU).
    crate::matrix_pont::quitter_voix_bloquant(std::time::Duration::from_millis(1500));
    crate::voice_native::couper_voix_native();
    crate::audio_playback::shutdown();
}

#[no_mangle]
pub extern "system" fn Java_com_sion_client_SionNatif_sessionVoix(_env: JNIEnv, _class: JClass) -> jni::sys::jlong {
    crate::voice_native::android_voice_token() as jni::sys::jlong
}

#[no_mangle]
pub extern "system" fn Java_com_sion_client_SionNatif_microCoupe(_env: JNIEnv, _class: JClass, token: jni::sys::jlong) -> jni::sys::jboolean {
    crate::voice_native::android_voice_muted(token as u64) as jni::sys::jboolean
}

#[no_mangle]
pub extern "system" fn Java_com_sion_client_SionNatif_interruptionVoix(_env: JNIEnv, _class: JClass, token: jni::sys::jlong, interrupted: jni::sys::jboolean) {
    crate::voice_native::android_set_interrupted(token as u64, interrupted != 0);
}

#[no_mangle]
pub extern "system" fn Java_com_sion_client_SionNatif_actionCasque(_env: JNIEnv, _class: JClass, token: jni::sys::jlong, action: jni::sys::jint) {
    crate::voice_native::android_headset_action(token as u64, action);
}
