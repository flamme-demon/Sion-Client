//! Explicit native executable overrides, shared by imports, playback and cues.
use crate::config::Preferences;
use std::sync::{OnceLock, RwLock};

static PATHS: OnceLock<RwLock<[String; 2]>> = OnceLock::new();
static DIRECTORY: OnceLock<RwLock<std::path::PathBuf>> = OnceLock::new();
pub fn configure_directory(directory: &std::path::Path) {
    *DIRECTORY
        .get_or_init(|| RwLock::new(directory.into()))
        .write()
        .unwrap_or_else(|e| e.into_inner()) = directory.into();
}
fn managed() -> Option<std::path::PathBuf> {
    Some(
        DIRECTORY
            .get()?
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .join("bin")
            .join(if cfg!(windows) {
                "yt-dlp.exe"
            } else {
                "yt-dlp"
            }),
    )
}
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
        .or_else(|| {
            (tool == "yt-dlp")
                .then(managed)
                .flatten()
                .filter(|p| p.is_file())
                .map(|p| p.to_string_lossy().into())
        })
        .unwrap_or_else(|| tool.into())
}

pub async fn latest_ytdlp() -> anyhow::Result<serde_json::Value> {
    let response = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .user_agent("Sion-GPUI")
        .build()?
        .get("https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest")
        .send()
        .await?
        .error_for_status()?;
    Ok(response.json().await?)
}

/// Install into our own profile, leaving an explicit system override untouched.
pub async fn install_ytdlp(
    directory: &std::path::Path,
    progress: impl Fn(u64),
) -> anyhow::Result<()> {
    use tokio::io::AsyncWriteExt;
    static INSTALL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = INSTALL.lock().await;
    let asset = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "yt-dlp_linux",
        ("linux", "aarch64") => "yt-dlp_linux_aarch64",
        ("windows", "x86_64") => "yt-dlp.exe",
        ("windows", "aarch64") => "yt-dlp_arm64.exe",
        ("macos", _) => "yt-dlp_macos",
        _ => anyhow::bail!(crate::i18n::t("gpui.advanced.unsupportedTool")),
    };
    let release = latest_ytdlp().await?;
    let url = release["assets"]
        .as_array()
        .and_then(|assets| assets.iter().find(|a| a["name"] == asset))
        .and_then(|a| a["browser_download_url"].as_str())
        .ok_or_else(|| anyhow::anyhow!(crate::i18n::t("gpui.advanced.unsupportedTool")))?;
    anyhow::ensure!(
        url.starts_with("https://github.com/yt-dlp/yt-dlp/releases/download/"),
        "Unexpected yt-dlp release URL"
    );
    let folder = directory.join("bin");
    tokio::fs::create_dir_all(&folder).await?;
    let temporary = tempfile::NamedTempFile::new_in(&folder)?;
    let mut file = tokio::fs::File::from_std(temporary.reopen()?);
    let mut response = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(300))
        .user_agent("Sion-GPUI")
        .build()?
        .get(url)
        .send()
        .await?
        .error_for_status()?;
    let total = response.content_length();
    let mut written = 0u64;
    let mut last = 0;
    progress(0);
    while let Some(chunk) = response.chunk().await? {
        written += chunk.len() as u64;
        anyhow::ensure!(written <= 100 * 1024 * 1024, "yt-dlp download too large");
        file.write_all(&chunk).await?;
        let percent = total
            .filter(|n| *n > 0)
            .map(|n| (written * 95 / n).min(95))
            .unwrap_or(0);
        if percent != last {
            progress(percent);
            last = percent;
        }
    }
    anyhow::ensure!(written > 0, "Empty yt-dlp download");
    file.sync_all().await?;
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(temporary.path(), std::fs::Permissions::from_mode(0o700))?;
    }
    let candidate = temporary.path().to_path_buf();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let output = sion_inference::decode_media(
            &mut crate::hidden_command(&candidate).arg("--version"),
            std::time::Duration::from_secs(5),
            32 * 1024,
        )
        .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            output.status.success() && !output.stdout.is_empty(),
            "Downloaded yt-dlp did not run"
        );
        Ok(())
    })
    .await??;
    temporary
        .persist(folder.join(if cfg!(windows) {
            "yt-dlp.exe"
        } else {
            "yt-dlp"
        }))
        .map_err(|e| e.error)?;
    progress(100);
    Ok(())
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
