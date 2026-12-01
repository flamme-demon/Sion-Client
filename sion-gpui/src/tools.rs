//! Explicit native executable overrides. `yt-dlp` is the only external tool
//! the client runs: media decoding, encoding and camera capture live in the
//! built-in `sion-video` module, never in a user-supplied program.
use crate::config::Preferences;
use std::sync::{OnceLock, RwLock};

static PATHS: OnceLock<RwLock<[String; 1]>> = OnceLock::new();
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
fn paths() -> &'static RwLock<[String; 1]> {
    PATHS.get_or_init(|| RwLock::new(Default::default()))
}
pub fn configure(p: &Preferences) {
    *paths().write().unwrap_or_else(|e| e.into_inner()) = [p.ytdlp_path.clone()];
}
pub fn set(tool: &str, path: String) {
    if let Some(i) = index(tool) {
        paths().write().unwrap_or_else(|e| e.into_inner())[i] = path;
    }
}
fn index(tool: &str) -> Option<usize> {
    match tool {
        "yt-dlp" => Some(0),
        _ => None,
    }
}
pub fn resolve(tool: &str) -> String {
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
        .or_else(|| locate(tool))
        .unwrap_or_else(|| tool.into())
}

/// Cherche l'outil sur le disque, indépendamment du PATH hérité.
///
/// Un client lancé par un bureau peut recevoir un PATH qui omet
/// `~/.local/bin` : `yt-dlp`, présent dans `/usr/bin`, fonctionnerait alors
/// pour l'analyse, tandis qu'une copie installée par l'utilisateur serait
/// introuvable et ferait échouer l'import sur un `os error 2` sec.
fn locate(tool: &str) -> Option<String> {
    let name = if cfg!(windows) {
        format!("{tool}.exe")
    } else {
        tool.to_owned()
    };
    let mut directories: Vec<std::path::PathBuf> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = std::path::PathBuf::from(home);
        directories.push(home.join(".local/bin"));
        directories.push(home.join(".cargo/bin"));
        directories.push(home.join("bin"));
    }
    for extra in ["/usr/local/bin", "/usr/bin", "/bin", "/opt/homebrew/bin"] {
        directories.push(extra.into());
    }
    directories
        .into_iter()
        .map(|directory| directory.join(&name))
        .find(|candidate| candidate.is_file())
        .map(|candidate| candidate.to_string_lossy().into())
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

/// yt-dlp utilisé plus ancien que la dernière version publiée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YtdlpUpdate {
    pub installed: String,
    pub latest: String,
}

/// `Some` quand le yt-dlp utilisé est en retard sur la dernière version :
/// l'installer dans le profil (`install_ytdlp`) le remplace, puisque la copie
/// gérée passe avant celle du système. Rien quand un chemin personnalisé est
/// réglé (Sion n'utiliserait pas la copie installée), quand la version est
/// illisible ou quand GitHub ne répond pas.
pub async fn ytdlp_update() -> Option<YtdlpUpdate> {
    let explicit = !paths().read().unwrap_or_else(|e| e.into_inner())[0]
        .trim()
        .is_empty();
    if explicit {
        return None;
    }
    let executable = resolve("yt-dlp");
    let installed = tokio::task::spawn_blocking(move || {
        let output = sion_inference::decode_media(
            crate::hidden_command(executable).arg("--version"),
            std::time::Duration::from_secs(5),
            4096,
        )
        .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .filter(|version| !version.is_empty())
    })
    .await
    .ok()??;
    let latest = latest_ytdlp_tag().await?;
    (version_key(&installed) < version_key(&latest)).then_some(YtdlpUpdate { installed, latest })
}

/// Dernière version publiée, mémorisée une heure : l'API GitHub sans jeton
/// est limitée à 60 requêtes par heure.
async fn latest_ytdlp_tag() -> Option<String> {
    static LATEST: std::sync::Mutex<Option<(std::time::Instant, String)>> =
        std::sync::Mutex::new(None);
    #[cfg(debug_assertions)]
    {
        if let Ok(tag) = std::env::var("SION_GPUI_TEST_YTDLP_LATEST") {
            return Some(tag);
        }
        // Essais hors ligne : jamais d'appel réseau sous un yt-dlp factice.
        if std::env::vars_os().any(|(name, _)| {
            name.to_string_lossy().starts_with("SION_GPUI_TEST_YTDLP")
        }) {
            return None;
        }
    }
    if let Some((at, tag)) = LATEST.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        if at.elapsed() < std::time::Duration::from_secs(3600) {
            return Some(tag);
        }
    }
    let tag = latest_ytdlp().await.ok()?["tag_name"].as_str()?.to_owned();
    *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), tag.clone()));
    Some(tag)
}

/// « 2026.11.23 » ou « 2026.11.23.1 » en nombres comparables.
fn version_key(version: &str) -> Vec<u64> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// Install into our own profile, leaving an explicit system override untouched.
pub async fn install_ytdlp(
    directory: &std::path::Path,
    progress: impl Fn(u64),
) -> anyhow::Result<()> {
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
    let version = release["tag_name"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("Missing yt-dlp version"))?;
    install_download(directory, url, version, progress).await
}

async fn install_download(
    directory: &std::path::Path,
    url: &str,
    version: &str,
    progress: impl Fn(u64),
) -> anyhow::Result<()> {
    use tokio::io::AsyncWriteExt;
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
    anyhow::ensure!(
        total.unwrap_or(0) <= 100 * 1024 * 1024,
        "yt-dlp download too large"
    );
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
    // Close NamedTempFile's original writable handle before executing the
    // candidate: Linux rejects exec while any writable descriptor is open.
    let temporary = temporary.into_temp_path();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o700))?;
    }
    let candidate = temporary.to_path_buf();
    let expected_version = version.to_owned();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let output = sion_inference::decode_media(
            &mut crate::hidden_command(&candidate).arg("--version"),
            std::time::Duration::from_secs(5),
            32 * 1024,
        )
        .map_err(anyhow::Error::msg)?;
        anyhow::ensure!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).trim() == expected_version,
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
/// Status of the only external tool the client runs. Media decoding,
/// encoding and camera capture report through `video_loader::status()`
/// instead: they are not programs.
pub async fn status() -> anyhow::Result<serde_json::Value> {
    tokio::task::spawn_blocking(|| {
        let mut result=serde_json::Map::new();
        let tool="yt-dlp";
        let output=sion_inference::decode_media(crate::hidden_command(tool).arg("--version"),std::time::Duration::from_secs(3),32*1024).map_err(anyhow::Error::msg);
        let version=output.ok().filter(|o|o.status.success()).and_then(|o|String::from_utf8(o.stdout).ok()).and_then(|s|s.lines().next().map(|line|line.chars().take(160).collect::<String>()));
        // D'où vient l'exécutable utilisé, dans l'ordre de `resolve`.
        let explicit=!paths().read().unwrap_or_else(|e|e.into_inner())[0].trim().is_empty();
        let source=if explicit {"custom"} else if managed().is_some_and(|p|p.is_file()) {"managed"} else if locate(tool).is_some() {"system"} else {"missing"};
        result.insert(tool.into(),serde_json::json!({"path":resolve(tool),"available":version.is_some(),"version":version,"source":source}));
        serde_json::Value::Object(result)
    }).await.map_err(Into::into)
}

/// État de yt-dlp pour Réglages › Avancé : exécutable utilisé, sa source, sa
/// version et la dernière publiée (mémorisée une heure, 4 s d'attente au
/// plus), pour dire d'un coup d'œil s'il est installé et à jour.
pub async fn settings_status() -> anyhow::Result<serde_json::Value> {
    let latest = async {
        tokio::time::timeout(std::time::Duration::from_secs(4), latest_ytdlp_tag())
            .await
            .ok()
            .flatten()
    };
    let (tools, latest) = tokio::join!(status(), latest);
    let mut tools = tools?;
    let entry = &mut tools["yt-dlp"];
    let outdated = entry["version"]
        .as_str()
        .zip(latest.as_deref())
        .is_some_and(|(installed, latest)| version_key(installed) < version_key(latest));
    entry["latest"] = latest.into();
    entry["checked"] = true.into();
    entry["outdated"] = outdated.into();
    Ok(tools)
}

#[cfg(all(test, unix))]
mod tests {

    #[test]
    fn yt_dlp_versions_compare_as_dates() {
        assert!(super::version_key("2026.10.26") < super::version_key("2026.11.23"));
        assert!(super::version_key("2026.11.23") < super::version_key("2026.11.23.1"));
        assert!(super::version_key("2026.11.10-test") < super::version_key("2026.11.23"));
        assert!(super::version_key("2026.11.23") == super::version_key("2026.11.23"));
    }
    use super::*;
    use std::io::{Read, Write};

    fn serve(
        body: &'static [u8],
        declared_length: Option<usize>,
    ) -> (String, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/yt-dlp", listener.local_addr().unwrap());
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut request = [0; 4096];
            stream.read(&mut request).unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                declared_length.unwrap_or(body.len())
            )
            .unwrap();
            let _ = stream.write_all(body);
        });
        (url, thread)
    }

    #[tokio::test]
    async fn installation_is_atomic_checks_the_version_and_cleans_up_failed_downloads() {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let directory = tempfile::tempdir().unwrap();
        std::fs::create_dir(directory.path().join("bin")).unwrap();
        let destination = directory.path().join("bin/yt-dlp");
        let original = b"old managed executable";
        std::fs::write(&destination, original).unwrap();
        for (body, length) in [
            (b"#!/bin/sh\necho wrong\n".as_slice(), None),
            (b"#!/bin/sh\nexit 3\n".as_slice(), None),
            (b"partial".as_slice(), Some(1000)),
            (b"".as_slice(), Some(100 * 1024 * 1024 + 1)),
        ] {
            let (url, server) = serve(body, length);
            assert!(
                install_download(directory.path(), &url, "2026.02.01", |_| {})
                    .await
                    .is_err()
            );
            server.join().unwrap();
            assert_eq!(std::fs::read(&destination).unwrap(), original);
            assert_eq!(
                std::fs::read_dir(directory.path().join("bin"))
                    .unwrap()
                    .count(),
                1
            );
        }
        let script = b"#!/bin/sh\necho 2026.02.01\n";
        let (url, server) = serve(script, None);
        let progress = std::sync::Mutex::new(vec![]);
        install_download(directory.path(), &url, "2026.02.01", |p| {
            progress.lock().unwrap().push(p)
        })
        .await
        .unwrap();
        server.join().unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), script);
        assert_eq!(*progress.lock().unwrap().last().unwrap(), 100);
        assert_eq!(
            std::fs::read_dir(directory.path().join("bin"))
                .unwrap()
                .count(),
            1
        );
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(destination).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[test]
    fn managed_tool_and_explicit_override_have_the_expected_priority() {
        let directory = tempfile::tempdir().unwrap();
        let previous_directory = DIRECTORY.get().map(|d| d.read().unwrap().clone());
        let previous_paths = paths().read().unwrap().clone();
        configure_directory(directory.path());
        set("yt-dlp", String::new());
        // Sans réglage ni binaire géré, la résolution cherche sur le disque :
        // elle renvoie un chemin absolu quand l'outil existe, sinon son nom.
        let found = resolve("yt-dlp");
        assert!(found.ends_with("yt-dlp"), "{found}");
        assert!(std::path::Path::new(&found).is_file() || found == "yt-dlp");
        std::fs::create_dir(directory.path().join("bin")).unwrap();
        let installed = directory.path().join("bin/yt-dlp");
        std::fs::write(&installed, b"managed").unwrap();
        assert_eq!(resolve("yt-dlp"), installed.to_string_lossy());
        set("yt-dlp", "/custom/yt-dlp".into());
        assert_eq!(resolve("yt-dlp"), "/custom/yt-dlp");
        set("yt-dlp", String::new());
        assert_eq!(resolve("yt-dlp"), installed.to_string_lossy());
        *paths().write().unwrap() = previous_paths;
        if let Some(previous) = previous_directory {
            configure_directory(&previous);
        }
    }

    #[tokio::test]
    async fn status_reports_the_only_external_tool() {
        let status = status().await.unwrap();
        let keys = status
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(keys, ["yt-dlp"], "{status}");
        assert!(status["yt-dlp"]["path"].is_string(), "{status}");
    }
}
