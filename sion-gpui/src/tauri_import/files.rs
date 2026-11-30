//! Fichiers du profil Tauri : fonds de panneaux, fonds caméra et position PiP.
//!
//! Les modèles ASR/TTS ne sont pas dupliqués : `model_storage.rs` les lit déjà
//! sur place. Les images sont copiées dans les dossiers GPUI et les chemins
//! repris dans `Preferences` sont réécrits vers ces copies.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::Value;

use crate::config::Preferences;

use super::{ImportReport, TauriProfile};

const LIMITE_FICHIER: u64 = 100 * 1024 * 1024;

/// Copie les fonds et la position PiP, puis réécrit les chemins repris.
pub fn copy_assets(
    profile: &TauriProfile,
    gpui_dir: &Path,
    prefs: &mut Preferences,
    report: &mut ImportReport,
) -> Result<()> {
    let mut correspondances = BTreeMap::new();
    let mut fonds = 0;
    let mut camera = 0;

    // 1. Tous les fichiers des deux dossiers Tauri. On reprend aussi ceux qui
    //    ne sont plus référencés : l'utilisateur peut les avoir gardés.
    fonds += copier_dossier(
        &profile.data_dir.join("fonds"),
        &gpui_dir.join("backgrounds"),
        &mut correspondances,
        report,
        "fonds",
    );
    camera += copier_dossier(
        &profile.data_dir.join("camera-backgrounds"),
        &gpui_dir.join("camera-backgrounds"),
        &mut correspondances,
        report,
        "camera-backgrounds",
    );
    report
        .files
        .insert("fonds".into(), fonds);
    report
        .files
        .insert("camera-backgrounds".into(), camera);

    // 2. Chemins repris : un fond de panneau peut venir d'un profil importé,
    //    hors des deux dossiers.
    let scopes: Vec<String> = prefs.layout.backgrounds.keys().cloned().collect();
    for scope in scopes {
        let Some(config) = prefs.layout.backgrounds.get(&scope).cloned() else {
            continue;
        };
        match copier_reference(
            &config.path,
            &gpui_dir.join("backgrounds"),
            &mut correspondances,
            report,
        ) {
            Some(path) => {
                if let Some(config) = prefs.layout.backgrounds.get_mut(&scope) {
                    config.path = path;
                }
            }
            None => {
                prefs.layout.backgrounds.remove(&scope);
                report.notes.push(crate::i18n::args(
                    "gpui.tauriImport.backgroundMissing",
                    &[("scope", scope)],
                ));
            }
        }
    }

    // 3. Fond caméra (même objet JSON que le moteur d'effets).
    if let Some(path) = prefs.camera_settings["backgroundPath"]
        .as_str()
        .map(str::to_owned)
        .filter(|path| !path.is_empty())
    {
        match copier_reference(
            &path,
            &gpui_dir.join("camera-backgrounds"),
            &mut correspondances,
            report,
        ) {
            Some(path) => {
                if let Some(object) = prefs.camera_settings.as_object_mut() {
                    object.insert("backgroundPath".into(), Value::String(path));
                }
                let copied = report
                    .files
                    .entry("camera-backgrounds".into())
                    .or_default();
                *copied += 1;
            }
            None => {
                if let Some(object) = prefs.camera_settings.as_object_mut() {
                    object.insert("backgroundPath".into(), Value::String(String::new()));
                    object.insert("backgroundName".into(), Value::String(String::new()));
                    if object.get("background").and_then(Value::as_str) == Some("image") {
                        object.insert("background".into(), Value::String("none".into()));
                    }
                }
                report
                    .notes
                    .push(crate::i18n::t("gpui.tauriImport.cameraBackgroundMissing").into());
            }
        }
    }

    // 4. Position et taille de l'incrustation PiP.
    let pip = profile.data_dir.join("pip-state.json");
    if let Ok(bytes) = std::fs::read(&pip) {
        if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
            let x = value.get("x").and_then(Value::as_f64);
            let y = value.get("y").and_then(Value::as_f64);
            if let (Some(x), Some(y)) = (x, y) {
                prefs.layout.pip_origin = Some([x as f32, y as f32]);
            }
            let width = value.get("width").and_then(Value::as_f64);
            let height = value.get("height").and_then(Value::as_f64);
            if let (Some(width), Some(height)) = (width, height)
                && width > 0.
                && height > 0.
            {
                prefs.layout.pip_size = Some([width as f32, height as f32]);
            }
            if let Some(large) = value.get("large").and_then(Value::as_bool) {
                prefs.layout.pip_large = large;
            }
            report.imported.insert(
                "pip-state.json".into(),
                "layout.pip_origin/pip_size/pip_large".into(),
            );
        } else {
            report.ignore("pip-state.json", "JSON illisible");
        }
    }

    Ok(())
}

fn copier_dossier(
    source: &Path,
    destination: &Path,
    correspondances: &mut BTreeMap<String, String>,
    report: &mut ImportReport,
    categorie: &str,
) -> usize {
    let Ok(entries) = std::fs::read_dir(source) else {
        return 0;
    };
    let mut copies = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        if metadata.len() > LIMITE_FICHIER {
            report.notes.push(crate::i18n::args(
                "gpui.tauriImport.fileTooLarge",
                &[("name", entry.file_name().to_string_lossy().into_owned())],
            ));
            continue;
        }
        match copier_fichier(&path, destination) {
            Ok(copied) => {
                correspondances.insert(
                    cle_chemin(&path),
                    copied.to_string_lossy().into_owned(),
                );
                correspondances.insert(
                    path.to_string_lossy().into_owned(),
                    copied.to_string_lossy().into_owned(),
                );
                copies += 1;
            }
            Err(error) => report.notes.push(format!(
                "{} {} : {error}",
                categorie,
                entry.file_name().to_string_lossy()
            )),
        }
    }
    copies
}

fn copier_reference(
    source: &str,
    destination: &Path,
    correspondances: &mut BTreeMap<String, String>,
    report: &mut ImportReport,
) -> Option<String> {
    if source.trim().is_empty() {
        return None;
    }
    let path = PathBuf::from(source);
    if let Some(copied) = correspondances
        .get(&cle_chemin(&path))
        .or_else(|| correspondances.get(source))
    {
        return Some(copied.clone());
    }
    if !path.is_file() {
        return None;
    }
    let Ok(metadata) = std::fs::metadata(&path) else {
        return None;
    };
    if metadata.len() > LIMITE_FICHIER {
        report.notes.push(crate::i18n::args(
            "gpui.tauriImport.fileTooLarge",
            &[("name", source.into())],
        ));
        return None;
    }
    match copier_fichier(&path, destination) {
        Ok(copied) => {
            let value = copied.to_string_lossy().into_owned();
            correspondances.insert(cle_chemin(&path), value.clone());
            correspondances.insert(source.to_owned(), value.clone());
            Some(value)
        }
        Err(error) => {
            report
                .notes
                .push(format!("{source} : {error}"));
            None
        }
    }
}

fn copier_fichier(source: &Path, destination: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(destination)
        .with_context(|| format!("création de {}", destination.display()))?;
    let extension = source
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    anyhow::ensure!(
        !extension.is_empty(),
        "fichier sans extension, ignoré : {}",
        source.display()
    );
    let stem: String = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
        .take(40)
        .collect();
    let stem = if stem.is_empty() { "fond" } else { &stem };
    let name = format!(
        "{stem}-{}.{extension}",
        &uuid::Uuid::new_v4().simple().to_string()[..8]
    );
    let target = destination.join(name);
    std::fs::copy(source, &target)
        .with_context(|| format!("copie de {}", source.display()))?;
    Ok(target)
}

fn cle_chemin(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let value = canonical.to_string_lossy().into_owned();
    #[cfg(windows)]
    {
        value.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Preferences;

    #[test]
    fn backgrounds_and_camera_files_are_copied_and_paths_rewritten() {
        let root = tempfile::tempdir().unwrap();
        let tauri_dir = root.path().join("tauri");
        let gpui_dir = root.path().join("gpui");
        std::fs::create_dir_all(tauri_dir.join("fonds")).unwrap();
        std::fs::create_dir_all(tauri_dir.join("camera-backgrounds")).unwrap();
        std::fs::create_dir_all(&gpui_dir).unwrap();
        std::fs::write(tauri_dir.join("fonds/sion_fond_abc.webp"), b"webp").unwrap();
        std::fs::write(tauri_dir.join("camera-backgrounds/fond.png"), b"png").unwrap();
        std::fs::write(
            tauri_dir.join("pip-state.json"),
            br#"{"x":3772,"y":356,"large":true,"width":807,"height":483}"#,
        )
        .unwrap();

        let profile = TauriProfile::new(tauri_dir.clone(), tauri_dir.clone());
        let mut prefs = Preferences::default();
        prefs.layout.backgrounds.insert(
            "chat".into(),
            crate::layout::Background {
                path: tauri_dir
                    .join("fonds/sion_fond_abc.webp")
                    .to_string_lossy()
                    .into_owned(),
                ..Default::default()
            },
        );
        prefs.camera_settings = serde_json::json!({
            "background": "image",
            "backgroundPath": tauri_dir.join("camera-backgrounds/fond.png"),
            "backgroundName": "fond.png"
        });
        let mut report = ImportReport::default();
        copy_assets(&profile, &gpui_dir, &mut prefs, &mut report).unwrap();

        let chat = PathBuf::from(&prefs.layout.backgrounds["chat"].path);
        assert!(chat.starts_with(gpui_dir.join("backgrounds")));
        assert!(chat.is_file());
        let camera = PathBuf::from(
            prefs.camera_settings["backgroundPath"].as_str().unwrap(),
        );
        assert!(camera.starts_with(gpui_dir.join("camera-backgrounds")));
        assert!(camera.is_file());
        assert_eq!(prefs.layout.pip_origin, Some([3772., 356.]));
        assert_eq!(prefs.layout.pip_size, Some([807., 483.]));
        assert!(prefs.layout.pip_large);
        assert_eq!(report.files["fonds"], 1);
        assert!(report.files["camera-backgrounds"] >= 1);
    }

    #[test]
    fn a_missing_reference_is_removed_instead_of_breaking_the_panel() {
        let root = tempfile::tempdir().unwrap();
        let tauri_dir = root.path().join("tauri");
        let gpui_dir = root.path().join("gpui");
        std::fs::create_dir_all(&tauri_dir).unwrap();
        std::fs::create_dir_all(&gpui_dir).unwrap();
        let profile = TauriProfile::new(tauri_dir.clone(), tauri_dir);
        let mut prefs = Preferences::default();
        prefs.layout.backgrounds.insert(
            "chat".into(),
            crate::layout::Background {
                path: "/absent/fond.webp".into(),
                ..Default::default()
            },
        );
        let mut report = ImportReport::default();
        copy_assets(&profile, &gpui_dir, &mut prefs, &mut report).unwrap();
        assert!(prefs.layout.backgrounds.is_empty());
        assert!(!report.notes.is_empty());
    }
}
