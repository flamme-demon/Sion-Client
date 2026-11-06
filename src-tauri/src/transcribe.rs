//! Adaptateur Tauri du moteur ASR partagé avec le client GPUI.
pub use sion_asr::{note_native_mic_enabled, shutdown};
use tauri::Manager;

#[tauri::command]
pub async fn transcribe_start_native(
    app: tauri::AppHandle<crate::TauriRuntime>,
    model_path: String,
    lang: String,
    mic_enabled: bool,
) -> Result<u16, String> {
    let vad_path = [
        "resources/silero-vad-v6.2-F32.gguf",
        "silero-vad-v6.2-F32.gguf",
    ]
    .into_iter()
    .filter_map(|name| {
        app.path()
            .resolve(name, tauri::path::BaseDirectory::Resource)
            .ok()
    })
    .find(|path| path.is_file());
    tauri::async_runtime::spawn_blocking(move || {
        sion_asr::start_native(model_path, lang, mic_enabled, vad_path)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn transcribe_start(model_path: String, lang: String) -> Result<u16, String> {
    tauri::async_runtime::spawn_blocking(move || sion_asr::start_engine(model_path, lang))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn transcribe_stop() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(sion_asr::shutdown)
        .await
        .map_err(|error| error.to_string())
}
