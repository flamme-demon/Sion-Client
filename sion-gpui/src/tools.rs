//! Explicit native executable overrides, shared by imports, playback and cues.
use crate::config::Preferences;
use std::sync::{OnceLock, RwLock};

static PATHS: OnceLock<RwLock<[String; 2]>> = OnceLock::new();
fn paths() -> &'static RwLock<[String; 2]> {
    PATHS.get_or_init(|| RwLock::new(Default::default()))
}
pub fn configure(p: &Preferences) {
    *paths().write().unwrap_or_else(|e| e.into_inner()) =
        [p.ffmpeg_path.clone(), p.ytdlp_path.clone()];
}
pub fn set(tool: &str, path: String) {
    if let Some(i) = index(tool) {
        paths().write().unwrap_or_else(|e| e.into_inner())[i] = path;
    }
}
fn index(tool: &str) -> Option<usize> {
    match tool {
        "ffmpeg" => Some(0),
        "yt-dlp" => Some(1),
        _ => None,
    }
}
pub fn resolve(tool: &str) -> String {
    if tool == "ffprobe" {
        let configured = paths().read().unwrap_or_else(|e| e.into_inner())[0].clone();
        if !configured.is_empty() {
            if let Some(parent) = std::path::Path::new(&configured).parent() {
                let probe = parent.join(if cfg!(windows) {
                    "ffprobe.exe"
                } else {
                    "ffprobe"
                });
                if probe.is_file() {
                    return probe.to_string_lossy().into();
                }
            }
        }
    }
    index(tool)
        .and_then(|i| {
            let p = paths().read().unwrap_or_else(|e| e.into_inner());
            (!p[i].trim().is_empty()).then(|| p[i].clone())
        })
        .unwrap_or_else(|| tool.into())
}
pub async fn status() -> anyhow::Result<serde_json::Value> {
    tokio::task::spawn_blocking(|| {
        let mut result=serde_json::Map::new();
        for (tool,flag) in [("ffmpeg","-version"),("yt-dlp","--version")] {
            let output=(|| {
                Ok::<_,anyhow::Error>(sion_inference::decode_media(crate::hidden_command(tool).arg(flag),std::time::Duration::from_secs(3),32*1024).map_err(anyhow::Error::msg)?)
            })();
            let version=output.ok().filter(|o|o.status.success()).and_then(|o|String::from_utf8(o.stdout).ok()).and_then(|s|s.lines().next().map(|line|line.chars().take(160).collect::<String>()));
            result.insert(tool.into(),serde_json::json!({"path":resolve(tool),"available":version.is_some(),"version":version}));
        }
        serde_json::Value::Object(result)
    }).await.map_err(Into::into)
}
