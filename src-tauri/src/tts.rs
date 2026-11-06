//! Tauri adapter for the shared native inference engines.
use crate::{inference_context, TauriRuntime};
pub use sion_inference::tts::TtsModelInfo;

#[tauri::command]
pub fn list_tts_models(app: tauri::AppHandle<TauriRuntime>) -> Vec<TtsModelInfo> {
    sion_inference::tts::list_tts_models(match inference_context(&app) {
        Ok(context) => context,
        Err(_) => return Vec::new(),
    })
}

#[tauri::command]
pub async fn detect_tts_engine(
    app: tauri::AppHandle<TauriRuntime>,
    custom_path: Option<String>,
) -> Option<String> {
    sion_inference::tts::detect_tts_engine(inference_context(&app).ok()?, custom_path).await
}

#[tauri::command]
pub async fn pick_tts_engine_path() -> Option<String> {
    sion_inference::tts::pick_tts_engine_path().await
}

#[tauri::command]
pub async fn download_tts_engine(app: tauri::AppHandle<TauriRuntime>) -> Result<String, String> {
    sion_inference::tts::download_tts_engine(inference_context(&app)?).await
}

#[tauri::command]
pub fn delete_tts_model(app: tauri::AppHandle<TauriRuntime>, model: String) -> Result<(), String> {
    sion_inference::tts::delete_tts_model(inference_context(&app)?, model)
}

#[tauri::command]
pub async fn download_tts_model(
    app: tauri::AppHandle<TauriRuntime>,
    model: String,
) -> Result<String, String> {
    sion_inference::tts::download_tts_model(inference_context(&app)?, model).await
}

#[tauri::command]
pub async fn tts_generate(
    app: tauri::AppHandle<TauriRuntime>,
    model: String,
    text: String,
    voice_ref: String,
    reference_text: Option<String>,
    language: Option<String>,
    engine_path: Option<String>,
    request_id: Option<String>,
) -> Result<String, String> {
    sion_inference::tts::tts_generate(
        inference_context(&app)?,
        model,
        text,
        voice_ref,
        reference_text,
        language,
        engine_path,
        request_id,
    )
    .await
}

#[tauri::command]
pub fn cancel_tts_generation(request_id: String) {
    sion_inference::tts::cancel_tts_generation(request_id)
}
