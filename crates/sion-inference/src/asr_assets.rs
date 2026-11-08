use crate::Context;
use std::time::Duration;
fn asr_model_source(model: &str) -> Option<(&'static str, &'static str)> {
    match model {
        "whisper-base" | "base" => Some(("whisper-base-gguf", "whisper-base-Q5_K_M.gguf")), // ~64 MB
        "whisper-small" | "small" => Some(("whisper-small-gguf", "whisper-small-Q5_K_M.gguf")), // ~194 MB — default
        "whisper-medium" | "medium" => Some(("whisper-medium-gguf", "whisper-medium-Q5_K_M.gguf")), // ~583 MB
        "parakeet-v3" => Some((
            "parakeet-tdt-0.6b-v3-gguf",
            "parakeet-tdt-0.6b-v3-Q5_K_M.gguf",
        )), // About 549 MB; supports 25 languages and fast CPU inference.
        _ => None,
    }
}

/// Remove a downloaded ASR model from disk (settings 🗑️ button). The next
/// use simply re-downloads it.
pub fn delete_asr_model(app: Context, model: String) -> Result<(), String> {
    let (_, file) = asr_model_source(&model).ok_or("modèle inconnu")?;
    let path = app
        .data_dir()
        .map_err(|e| e.to_string())?
        .join("models")
        .join(file);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Return a downloaded ASR model under <app-data>/models, outside the
/// webview profile and its cache purges.
pub fn detect_asr_model(app: Context, model: String) -> Option<String> {
    let (_, file) = asr_model_source(&model)?;
    app.asset_dirs()
        .map(|root| root.join("models").join(file))
        .find(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
}

/// Download an ASR GGUF model from the handy-computer Hugging Face org into
/// `<app-data>/models/`, emitting `asr-model-progress` percent events (same
/// UX as the ffmpeg installer). Returns the model path.
pub async fn download_asr_model(app: Context, model: String) -> Result<String, String> {
    use std::io::Write;
    if let Some(path) = detect_asr_model(app.clone(), model.clone()) {
        return Ok(path);
    }

    let (repo, file) = asr_model_source(&model).ok_or("modèle inconnu")?;
    let models_dir = app.data_dir().map_err(|e| e.to_string())?.join("models");
    std::fs::create_dir_all(&models_dir).map_err(|e| e.to_string())?;
    let dest = models_dir.join(file);
    if dest.exists() {
        return Ok(dest.to_string_lossy().into_owned());
    }

    let url = format!("https://huggingface.co/handy-computer/{repo}/resolve/main/{file}");
    let _ = app.emit("asr-model-progress", 0u64);

    // Dedicated client: models are 60–540 MB, the shared client's timeout
    // would abort mid-body (same rationale as the yt-dlp download).
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3600))
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent("Mozilla/5.0 (Sion ASR installer)")
        .build()
        .map_err(|e| e.to_string())?;
    let mut resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let total = resp.content_length();
    // Stream to a .part file, rename on success — a killed download never
    // leaves a truncated model that whisper would then fail to load.
    let part = models_dir.join(format!("{file}.part"));
    let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut downloaded: u64 = 0;
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        out.write_all(&chunk).map_err(|e| e.to_string())?;
        downloaded += chunk.len() as u64;
        if let Some(t) = total {
            if t > 0 {
                let _ = app.emit("asr-model-progress", downloaded * 99 / t);
            }
        }
    }
    drop(out);
    std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    let _ = app.emit("asr-model-progress", 100u64);
    Ok(dest.to_string_lossy().into_owned())
}
