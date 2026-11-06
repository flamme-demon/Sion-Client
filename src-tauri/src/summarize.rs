//! Tauri adapter for the shared native inference engines.
use crate::{inference_context, TauriRuntime};
pub use sion_inference::summarize::SummaryAssets;

#[tauri::command]
pub async fn detect_summary_assets(
    app: tauri::AppHandle<TauriRuntime>,
) -> Result<SummaryAssets, String> {
    sion_inference::summarize::detect_summary_assets(inference_context(&app)?).await
}

#[tauri::command]
pub async fn download_llama(app: tauri::AppHandle<TauriRuntime>) -> Result<String, String> {
    sion_inference::summarize::download_llama(inference_context(&app)?).await
}

#[tauri::command]
pub async fn llama_versions(app: tauri::AppHandle<TauriRuntime>) -> Result<String, String> {
    sion_inference::summarize::llama_versions(inference_context(&app)?).await
}

#[tauri::command]
pub fn delete_summary_assets(app: tauri::AppHandle<TauriRuntime>) -> Result<(), String> {
    sion_inference::summarize::delete_summary_assets(inference_context(&app)?)
}

#[tauri::command]
pub async fn download_summary_model(app: tauri::AppHandle<TauriRuntime>) -> Result<String, String> {
    sion_inference::summarize::download_summary_model(inference_context(&app)?).await
}

#[tauri::command]
pub async fn summarize_transcript(
    app: tauri::AppHandle<TauriRuntime>,
    transcript: String,
    lang: String,
    request_id: Option<String>,
) -> Result<String, String> {
    sion_inference::summarize::summarize_transcript(
        inference_context(&app)?,
        transcript,
        lang,
        request_id,
    )
    .await
}

#[tauri::command]
pub fn cancel_summary_generation(request_id: String) {
    sion_inference::summarize::cancel_summary_generation(request_id)
}
