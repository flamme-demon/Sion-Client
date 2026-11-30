//! Share existing inference assets with Tauri without moving them or sharing
//! login credentials. All new files stay in GPUI's own profile.
use serde_json::Value;
use std::path::{Path, PathBuf};

pub fn asr_path(
    context: &sion_inference::Context,
    preferences: &crate::config::Preferences,
    id: &str,
) -> Option<String> {
    preferences
        .transcription_model
        .as_ref()
        .filter(|path| preferences.transcription_preset == id && Path::new(path).is_file())
        .cloned()
        .or_else(|| sion_inference::asr_assets::detect_asr_model(context.clone(), id.into()))
}

/// Paths come from the backend inventory, never from the UI command fields.
pub fn asset_paths(status: &Value, kind: &str, id: &str) -> Vec<PathBuf> {
    let path = match kind {
        "asr" | "tts" => status[kind]
            .as_array()
            .and_then(|items| items.iter().find(|m| m["id"].as_str() == Some(id)))
            .and_then(|m| m["path"].as_str()),
        "summary-model" => status["summary"]["model"].as_str(),
        "summary-engine" => status["summary"]["llama"].as_str(),
        "tts-engine" => status["tts_engine"].as_str(),
        _ => None,
    };
    if kind == "summary" {
        return [
            status["summary"]["llama"].as_str(),
            status["summary"]["model"].as_str(),
        ]
        .into_iter()
        .flatten()
        .map(PathBuf::from)
        .collect();
    }
    path.map(PathBuf::from).into_iter().collect()
}

pub fn owned(directory: &Path, path: &Path) -> bool {
    match (directory.canonicalize(), path.canonicalize()) {
        (Ok(root), Ok(path)) => path.starts_with(root),
        _ => false,
    }
}

pub fn remove(
    context: &sion_inference::Context,
    status: &Value,
    kind: &str,
    id: &str,
    confirmed_external: bool,
) -> anyhow::Result<()> {
    let directory = context.data_dir().map_err(anyhow::Error::msg)?;
    let paths = asset_paths(status, kind, id);
    anyhow::ensure!(
        !paths.is_empty(),
        "Cet élément n'est plus installé. Actualise son état."
    );
    anyhow::ensure!(
        confirmed_external || paths.iter().all(|p| owned(&directory, p)),
        "La suppression d'un actif partagé doit être confirmée."
    );
    for path in paths {
        let metadata = std::fs::symlink_metadata(&path)?;
        let engine_dir = if matches!(kind, "summary" | "summary-engine" | "tts-engine") {
            let folder = if kind == "tts-engine" {
                "audiocpp"
            } else {
                "llama"
            };
            context
                .asset_dirs()
                .map(|root| root.join("bin").join(folder))
                .find(|root| path.starts_with(root) && root.is_dir())
        } else {
            None
        };
        if let Some(root) = engine_dir {
            // remove_dir_all removes links themselves; it never follows them.
            std::fs::remove_dir_all(root)?;
        } else if metadata.is_dir() && !metadata.file_type().is_symlink() {
            std::fs::remove_dir_all(path)?;
        } else {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}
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
    use super::*;
    use serde_json::json;
    #[test]
    fn explicit_asr_path_wins_and_shared_deletion_requires_confirmation() {
        let native = tempfile::tempdir().unwrap();
        let shared = tempfile::tempdir().unwrap();
        let custom = shared.path().join("custom.gguf");
        std::fs::write(&custom, b"custom model").unwrap();
        let keep = shared.path().join("other.gguf");
        std::fs::write(&keep, b"other model").unwrap();
        let context = sion_inference::Context::new(native.path().into(), |_, _| {});
        let preferences = crate::config::Preferences {
            transcription_preset: "parakeet-v3".into(),
            transcription_model: Some(custom.display().to_string()),
            ..Default::default()
        };
        assert_eq!(
            asr_path(&context, &preferences, "parakeet-v3"),
            preferences.transcription_model
        );
        let inventory = json!({"asr":[{"id":"parakeet-v3","path":custom}]});
        assert!(remove(&context, &inventory, "asr", "parakeet-v3", false).is_err());
        assert!(custom.is_file());
        assert!(remove(&context, &inventory, "asr", "../../other.gguf", true).is_err());
        remove(&context, &inventory, "asr", "parakeet-v3", true).unwrap();
        assert!(!custom.exists());
        assert_eq!(std::fs::read(keep).unwrap(), b"other model");
    }
    #[test]
    fn deleting_one_engine_preserves_the_model_and_other_engines() {
        let native = tempfile::tempdir().unwrap();
        let engine_dir = native.path().join("bin/llama");
        std::fs::create_dir_all(&engine_dir).unwrap();
        let engine = engine_dir.join("llama-cli");
        std::fs::write(&engine, b"fixture engine").unwrap();
        std::fs::write(engine_dir.join("libggml.so"), b"fixture dependency").unwrap();
        let model = native.path().join("summary.gguf");
        std::fs::write(&model, b"fixture model").unwrap();
        let other = native.path().join("bin/another-engine");
        std::fs::create_dir_all(&other).unwrap();
        let context = sion_inference::Context::new(native.path().into(), |_, _| {});
        let inventory = json!({"summary":{"llama":engine,"model":model}});
        remove(&context, &inventory, "summary-engine", "", false).unwrap();
        assert!(!engine_dir.exists());
        assert!(other.is_dir());
        assert!(model.is_file());
    }
    #[test]
    #[cfg(unix)]
    fn deleting_a_model_directory_does_not_follow_its_symlinks() {
        let native = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        let keep = external.path().join("keep");
        std::fs::write(&keep, b"keep").unwrap();
        let model = native.path().join("model");
        std::fs::create_dir(&model).unwrap();
        std::os::unix::fs::symlink(&keep, model.join("link")).unwrap();
        let context = sion_inference::Context::new(native.path().into(), |_, _| {});
        remove(
            &context,
            &json!({"tts":[{"id":"fixture","path":model}]}),
            "tts",
            "fixture",
            false,
        )
        .unwrap();
        assert!(!model.exists());
        assert_eq!(std::fs::read(keep).unwrap(), b"keep");
        let link = native.path().join("linked-model");
        std::os::unix::fs::symlink(external.path(), &link).unwrap();
        remove(
            &context,
            &json!({"tts":[{"id":"linked","path":link}]}),
            "tts",
            "linked",
            true,
        )
        .unwrap();
        assert!(!link.exists());
        assert!(external.path().join("keep").is_file());
    }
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

    /// Le runtime doit résoudre le modèle comme `inference_status` : un
    /// chemin explicite périmé (fichier supprimé depuis l'enregistrement) ne
    /// doit pas être passé au moteur, sinon Paramètres montre un modèle
    /// installé que la transcription refuse d'utiliser.
    #[test]
    fn an_explicit_asr_path_is_ignored_when_its_file_disappeared() {
        let native = tempfile::tempdir().unwrap();
        let shared = tempfile::tempdir().unwrap();
        std::fs::create_dir(shared.path().join("models")).unwrap();
        let installed = shared
            .path()
            .join("models")
            .join("parakeet-tdt-0.6b-v3-Q5_K_M.gguf");
        std::fs::write(&installed, b"fixture").unwrap();
        let context = sion_inference::Context::new(native.path().into(), |_, _| {})
            .with_asset_roots(vec![shared.path().into()]);
        let stale = crate::config::Preferences {
            transcription_preset: "parakeet-v3".into(),
            transcription_model: Some(shared.path().join("deleted.gguf").display().to_string()),
            ..Default::default()
        };
        assert_eq!(
            asr_path(&context, &stale, "parakeet-v3"),
            Some(installed.display().to_string())
        );
        assert!(!shared.path().join("deleted.gguf").exists());
    }

    /// Sans modèle installé, la résolution renvoie `None` : le moteur doit
    /// afficher le message de choix, jamais télécharger en arrière-plan.
    #[test]
    fn no_asr_path_is_invented_when_no_model_is_installed() {
        let native = tempfile::tempdir().unwrap();
        let context = sion_inference::Context::new(native.path().into(), |_, _| {});
        let preferences = crate::config::Preferences::default();
        assert_eq!(
            asr_path(&context, &preferences, &preferences.transcription_preset),
            None
        );
        assert!(!native.path().join("models").exists());
    }
}
