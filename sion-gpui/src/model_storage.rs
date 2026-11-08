//! Share existing inference assets with Tauri without moving them or sharing
//! login credentials. All new files stay in GPUI's own profile.
use std::path::{Path, PathBuf};
pub fn roots(directory: &Path) -> Vec<PathBuf> {
    if cfg!(test)
        || directory
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("sion-gpui-preview-"))
    {
        return Vec::new();
    }
    directories::BaseDirs::new()
        .map(|base| base.data_dir().join("com.sion.client"))
        .into_iter()
        .filter(|root| root != directory && root.is_dir())
        .collect()
}
pub fn context(
    directory: PathBuf,
    progress: impl Fn(&str, serde_json::Value) + Send + Sync + 'static,
) -> sion_inference::Context {
    let roots = roots(&directory);
    sion_inference::Context::new(directory, progress).with_asset_roots(roots)
}

#[cfg(test)]
mod tests {
    #[test]
    fn existing_asr_and_summary_assets_are_reused_without_copying_or_downloading() {
        let native = tempfile::tempdir().unwrap();
        let tauri = tempfile::tempdir().unwrap();
        std::fs::create_dir(tauri.path().join("models")).unwrap();
        for file in ["parakeet-tdt-0.6b-v3-Q5_K_M.gguf", "Qwen3.5-4B-Q4_K_M.gguf"] {
            std::fs::write(tauri.path().join("models").join(file), b"fixture").unwrap();
        }
        let context = sion_inference::Context::new(native.path().into(), |_, _| {})
            .with_asset_roots(vec![tauri.path().into()]);
        let asr =
            sion_inference::asr_assets::detect_asr_model(context.clone(), "parakeet-v3".into())
                .unwrap();
        assert!(std::path::Path::new(&asr).starts_with(tauri.path()));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let detected = sion_inference::summarize::detect_summary_assets(context.clone())
                .await
                .unwrap()
                .model
                .expect("existing summary model");
            assert!(std::path::Path::new(&detected).starts_with(tauri.path()));
            assert_eq!(
                sion_inference::asr_assets::download_asr_model(
                    context.clone(),
                    "parakeet-v3".into()
                )
                .await
                .unwrap(),
                asr
            );
            let summary = sion_inference::summarize::download_summary_model(context)
                .await
                .unwrap();
            assert_eq!(summary, detected);
        });
        assert!(!native.path().join("models").exists());
        assert_eq!(std::fs::read(&asr).unwrap(), b"fixture");
    }
}
