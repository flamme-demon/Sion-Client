//! Mises à jour du client GPUI depuis les releases GitHub.
//!
//! Même sélection que le client Tauri (`src/services/updateService.ts`) : la
//! plus haute version strictement supérieure à la version courante, les
//! préversions (alpha, bêta, rc) seulement si l'utilisateur les demande. Le
//! paquet de la plateforme (`Sion-GPUI-<version>-linux-x86_64.tar.gz` ou
//! `…-windows-x64.zip`) n'est installé qu'avec une signature minisign valide
//! de la clé des mises à jour, la même que Tauri : un paquet modifié ou sans
//! `.sig` est refusé avant toute écriture dans le dossier du client.
//!
//! L'installation remplace fichier par fichier. Chaque fichier en place est
//! renommé `*.sion-old` (Windows l'accepte même pour l'exécutable et les DLL
//! chargées), le nouveau prend son nom, et tout est défait à la première
//! erreur. Le nouveau processus attend la fin de l'ancien, puis efface les
//! `*.sion-old`. Hors paquet (build de développement, dossier en lecture
//! seule), seule la recherche est proposée, avec le lien de téléchargement.

use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::Engine;
use serde_json::Value;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

const REPO: &str = "flamme-demon/Sion-Client";
/// `plugins.updater.pubkey` de src-tauri/tauri.conf.json (vérifié par test).
const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEM4NDcxOUE2QzVBOUI0M0IKUldRN3RLbkZwaGxIeUh3emF2bVJIYmN0UTZHVUUrdGFPNi9VNzdVMVI4a3ZrQitTcEZvcWhlSWwK";
const PACKAGE_PREFIX: &str = "Sion-GPUI-";
const BUNDLE_DIR: &str = "sion-gpui";
const MAX_PACKAGE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_SIGNATURE_BYTES: usize = 4096;
const WORK_DIR: &str = ".sion-update";
const OLD_SUFFIX: &str = ".sion-old";
/// Posée sur le processus relancé : PID de l'ancien, qu'il attend.
const RELAUNCH_ENV: &str = "SION_GPUI_UPDATED_FROM";
const EXE_NAME: &str = if cfg!(windows) { "sion-gpui.exe" } else { "sion-gpui" };
const LAUNCHER: &str = if cfg!(windows) { "lancer.cmd" } else { "lancer.sh" };

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    /// "stable", "alpha", "beta", "rc" ou "experimental" (clés `update.channel.*`).
    pub channel: &'static str,
    pub package_name: String,
    pub package_url: String,
    pub package_size: u64,
    pub signature_url: String,
    pub release_url: String,
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn package_suffix() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("-linux-x86_64.tar.gz"),
        ("windows", "x86_64") => Some("-windows-x64.zip"),
        _ => None,
    }
}

fn channel(version: &semver::Version) -> &'static str {
    match version.pre.as_str().split('.').next().unwrap_or_default() {
        "" => "stable",
        "alpha" => "alpha",
        "beta" => "beta",
        "rc" => "rc",
        _ => "experimental",
    }
}

/// Essais de bout en bout (`build-scripts/check-gpui-update.py`, Windows) :
/// flux de releases local et clé de signature de test. Sans ces variables,
/// seules les releases GitHub signées de la clé Sion sont acceptées ; qui
/// pose l'environnement du processus peut de toute façon y lancer autre chose.
fn test_feed() -> Option<String> {
    std::env::var("SION_GPUI_UPDATE_FEED").ok().filter(|feed| !feed.is_empty())
}

/// Installer dès qu'une version est trouvée, sans clic : essais seulement,
/// jamais sans flux de test.
pub fn test_autoinstall() -> bool {
    test_feed().is_some() && std::env::var("SION_GPUI_UPDATE_AUTOINSTALL").as_deref() == Ok("1")
}

pub fn testing() -> bool {
    test_feed().is_some()
}

/// Release à proposer parmi la réponse de l'API GitHub, ou aucune.
pub fn select(releases: &[Value], current: &str, beta: bool, suffix: &str) -> Option<UpdateInfo> {
    select_from(
        releases,
        current,
        beta,
        suffix,
        &format!("https://github.com/{REPO}/releases/download/"),
    )
}

fn select_from(
    releases: &[Value],
    current: &str,
    beta: bool,
    suffix: &str,
    downloads: &str,
) -> Option<UpdateInfo> {
    let current = semver::Version::parse(current).ok()?;
    releases
        .iter()
        .filter_map(|release| {
            if release["draft"].as_bool().unwrap_or(false) {
                return None;
            }
            let tag = release["tag_name"].as_str()?;
            let version = semver::Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()?;
            if version <= current {
                return None;
            }
            let prerelease =
                release["prerelease"].as_bool().unwrap_or(false) || !version.pre.is_empty();
            if prerelease && !beta {
                return None;
            }
            let assets = release["assets"].as_array()?;
            let package = assets.iter().find(|asset| {
                asset["name"]
                    .as_str()
                    .is_some_and(|name| name.starts_with(PACKAGE_PREFIX) && name.ends_with(suffix))
            })?;
            let package_name = package["name"].as_str()?;
            let signature_name = format!("{package_name}.sig");
            let signature = assets.iter().find(|asset| asset["name"] == signature_name.as_str())?;
            let package_url = package["browser_download_url"].as_str()?;
            let signature_url = signature["browser_download_url"].as_str()?;
            if !package_url.starts_with(downloads) || !signature_url.starts_with(downloads) {
                return None;
            }
            let info = UpdateInfo {
                version: version.to_string(),
                channel: channel(&version),
                package_name: package_name.into(),
                package_url: package_url.into(),
                package_size: package["size"].as_u64().unwrap_or(0),
                signature_url: signature_url.into(),
                release_url: release["html_url"]
                    .as_str()
                    .filter(|url| url.starts_with(&format!("https://github.com/{REPO}/releases/")))
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("https://github.com/{REPO}/releases/tag/{tag}")),
            };
            Some((version, info))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, info)| info)
}

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .user_agent("Sion-GPUI")
        .build()?)
}

/// Cherche une version plus récente pour cette plateforme.
pub async fn check(beta: bool) -> Result<Option<UpdateInfo>> {
    let Some(suffix) = package_suffix() else {
        return Ok(None);
    };
    let client = client()?;
    if let Some(feed) = test_feed() {
        let releases: Vec<Value> = client
            .get(&feed)
            .timeout(Duration::from_secs(20))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let downloads = feed.rsplit_once('/').map(|(base, _)| format!("{base}/")).unwrap_or(feed);
        let update = select_from(&releases, current_version(), beta, suffix, &downloads);
        log::info!(
            "[Sion][mise-a-jour] flux de test, proposée={}",
            update.as_ref().map_or("aucune", |u| u.version.as_str())
        );
        return Ok(update);
    }
    let mut releases = Vec::new();
    // GitHub classe par date de publication, pas par SemVer : plusieurs pages.
    for page in 1..=5 {
        let batch: Vec<Value> = client
            .get(format!(
                "https://api.github.com/repos/{REPO}/releases?per_page=100&page={page}"
            ))
            .header("Accept", "application/vnd.github+json")
            .timeout(Duration::from_secs(20))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let complete = batch.len() < 100;
        releases.extend(batch);
        if complete {
            break;
        }
    }
    let update = select(&releases, current_version(), beta, suffix);
    log::info!(
        "[Sion][mise-a-jour] {} release(s), version={}, bêtas={beta}, proposée={}",
        releases.len(),
        current_version(),
        update.as_ref().map_or("aucune", |u| u.version.as_str())
    );
    Ok(update)
}

/// Dossier du paquet en cours d'exécution, si l'on peut le mettre à jour en
/// place : exécutable du paquet, lanceur et module vidéo à côté. Un build de
/// développement (`target/…`) n'en a pas.
pub fn install_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let root = exe.parent()?;
    (exe.file_name()? == EXE_NAME
        && root.join(LAUNCHER).is_file()
        && root.join("sion-gpui-libs").join("FFMPEG-STATIC.txt").is_file())
    .then(|| root.to_path_buf())
}

/// Clé publique au format de tauri.conf.json : le fichier `.pub` en base64.
fn decode_public_key(encoded: &str) -> Result<minisign_verify::PublicKey> {
    let text = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(encoded)?)?;
    minisign_verify::PublicKey::decode(&text).map_err(|error| anyhow!("public key: {error}"))
}

/// Un `.sig` Tauri est la signature minisign encodée en base64.
fn decode_signature(bytes: &[u8]) -> Result<minisign_verify::Signature> {
    let encoded = std::str::from_utf8(bytes)?.trim();
    let decoded = base64::engine::general_purpose::STANDARD.decode(encoded)?;
    minisign_verify::Signature::decode(std::str::from_utf8(&decoded)?)
        .map_err(|error| anyhow!("signature: {error}"))
}

fn verify_file(path: &Path, signature: &minisign_verify::Signature) -> Result<()> {
    let test_key = test_feed().and_then(|_| std::env::var("SION_GPUI_UPDATE_KEY").ok());
    verify_with(&decode_public_key(test_key.as_deref().unwrap_or(PUBLIC_KEY))?, path, signature)
}

fn verify_with(
    key: &minisign_verify::PublicKey,
    path: &Path,
    signature: &minisign_verify::Signature,
) -> Result<()> {
    use std::io::Read;
    match key.verify_stream(signature) {
        Ok(mut verifier) => {
            let mut file = std::fs::File::open(path)?;
            let mut buffer = vec![0; 256 * 1024];
            loop {
                let read = file.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                verifier.update(&buffer[..read]);
            }
            verifier.finalize()
        }
        // Signature non préhachée (ancien format minisign) : lecture entière.
        Err(minisign_verify::Error::UnsupportedLegacyMode) => {
            key.verify(&std::fs::read(path)?, signature, true)
        }
        Err(error) => Err(error),
    }
    .map_err(|error| anyhow!("{}: {error}", crate::i18n::t("gpui.update.badSignature")))
}

/// Télécharge, vérifie et décompresse le paquet dans `<root>/.sion-update/new`.
/// Rien n'est encore remplacé : voir [`apply`].
pub async fn download(
    info: &UpdateInfo,
    root: &Path,
    progress: impl Fn(u64, Option<u64>),
) -> Result<PathBuf> {
    use tokio::io::AsyncWriteExt;
    let work = root.join(WORK_DIR);
    let _ = tokio::fs::remove_dir_all(&work).await;
    tokio::fs::create_dir_all(&work)
        .await
        .with_context(|| format!("{} {}", crate::i18n::t("gpui.update.readOnly"), root.display()))?;
    let client = client()?;
    let signature = client
        .get(&info.signature_url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    ensure!(signature.len() <= MAX_SIGNATURE_BYTES, "signature too large");
    let signature = decode_signature(&signature)?;

    let package = work.join(&info.package_name);
    let mut response = client.get(&info.package_url).send().await?.error_for_status()?;
    let total = response
        .content_length()
        .or(Some(info.package_size).filter(|size| *size > 0));
    ensure!(total.unwrap_or(0) <= MAX_PACKAGE_BYTES, "package too large");
    let mut file = tokio::fs::File::create(&package).await?;
    let mut written = 0u64;
    let mut reported = 0u64;
    progress(0, total);
    while let Some(chunk) = response.chunk().await? {
        written += chunk.len() as u64;
        ensure!(written <= MAX_PACKAGE_BYTES, "package too large");
        file.write_all(&chunk).await?;
        if written - reported >= 512 * 1024 {
            reported = written;
            progress(written, total);
        }
    }
    file.sync_all().await?;
    drop(file);
    ensure!(
        info.package_size == 0 || written == info.package_size,
        "incomplete download ({written} / {} bytes)",
        info.package_size
    );
    progress(written, total);

    let staged = work.join("new");
    tokio::task::spawn_blocking(move || -> Result<PathBuf> {
        verify_file(&package, &signature)?;
        extract(&package, &staged)?;
        let _ = std::fs::remove_file(&package);
        Ok(staged)
    })
    .await?
}

/// Chemin dans le paquet sans le dossier `sion-gpui/` de tête. Refuse tout
/// ce qui sortirait du paquet (absolu, `..`).
fn bundle_relative(path: &Path) -> Result<Option<PathBuf>> {
    let mut components = path.components().filter(|c| !matches!(c, Component::CurDir));
    match components.next() {
        Some(Component::Normal(first)) if first == BUNDLE_DIR => {}
        _ => bail!("unexpected entry outside {BUNDLE_DIR}/: {}", path.display()),
    }
    let mut relative = PathBuf::new();
    for component in components {
        match component {
            Component::Normal(part) => relative.push(part),
            _ => bail!("unsafe path in package: {}", path.display()),
        }
    }
    Ok((!relative.as_os_str().is_empty()).then_some(relative))
}

fn extract(package: &Path, destination: &Path) -> Result<()> {
    let _ = std::fs::remove_dir_all(destination);
    std::fs::create_dir_all(destination)?;
    let name = package.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if name.ends_with(".tar.gz") {
        let file = std::fs::File::open(package)?;
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
        for entry in archive.entries()? {
            let mut entry = entry?;
            let kind = entry.header().entry_type();
            let path = entry.path()?.into_owned();
            let Some(relative) = bundle_relative(&path)? else {
                continue;
            };
            let target = destination.join(relative);
            if kind.is_dir() {
                std::fs::create_dir_all(&target)?;
            } else if kind.is_file() {
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                entry.unpack(&target)?;
            } else {
                bail!("unsupported entry in package: {}", path.display());
            }
        }
    } else if name.ends_with(".zip") {
        let mut archive = zip::ZipArchive::new(std::fs::File::open(package)?)?;
        for index in 0..archive.len() {
            let mut file = archive.by_index(index)?;
            // Les zip faits par PowerShell 5 séparent par « \ ».
            let path = PathBuf::from(file.name()?.replace('\\', "/"));
            let Some(relative) = bundle_relative(&path)? else {
                continue;
            };
            let target = destination.join(relative);
            if file.is_dir() {
                std::fs::create_dir_all(&target)?;
                continue;
            }
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut output = std::fs::File::create(&target)?;
            std::io::copy(&mut file, &mut output)?;
        }
    } else {
        bail!("unknown package format: {name}");
    }
    for required in [EXE_NAME, LAUNCHER, "sion-gpui-libs"] {
        ensure!(destination.join(required).exists(), "package without {required}");
    }
    #[cfg(unix)]
    for executable in [EXE_NAME, LAUNCHER] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            destination.join(executable),
            std::fs::Permissions::from_mode(0o755),
        )?;
    }
    Ok(())
}

fn files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        for entry in std::fs::read_dir(root.join(&relative))? {
            let entry = entry?;
            let path = relative.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                pending.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Nom libre pour ranger un fichier remplacé. Un ancien `.sion-old` encore
/// ouvert (Windows) ne peut pas être effacé : on en prend un autre.
fn old_name(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(OLD_SUFFIX);
    let candidate = PathBuf::from(&name);
    if !candidate.exists() || std::fs::remove_file(&candidate).is_ok() {
        return candidate;
    }
    name.push(format!("-{}", std::process::id()));
    PathBuf::from(name)
}

/// Remplace les fichiers de `root` par ceux de `staged`, en défaisant tout à
/// la première erreur. Les fichiers propres à l'ancienne version restent.
pub fn apply(root: &Path, staged: &Path) -> Result<()> {
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let result = (|| -> Result<()> {
        for relative in files(staged)? {
            let target = root.join(&relative);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let backup = if target.exists() {
                let backup = old_name(&target);
                std::fs::rename(&target, &backup)
                    .with_context(|| format!("rename {}", target.display()))?;
                Some(backup)
            } else {
                None
            };
            if let Err(error) = std::fs::rename(staged.join(&relative), &target) {
                if let Some(backup) = &backup {
                    let _ = std::fs::rename(backup, &target);
                }
                return Err(error).with_context(|| format!("install {}", target.display()));
            }
            done.push((target, backup));
        }
        Ok(())
    })();
    if result.is_err() {
        for (target, backup) in done.into_iter().rev() {
            let _ = std::fs::remove_file(&target);
            if let Some(backup) = backup {
                let _ = std::fs::rename(backup, &target);
            }
        }
    } else {
        let _ = std::fs::remove_dir_all(root.join(WORK_DIR));
    }
    result
}

/// Lance la version installée avec les mêmes arguments ; elle attendra la
/// fin de ce processus avant de démarrer.
pub fn relaunch(root: &Path) -> Result<()> {
    let mut command = std::process::Command::new(root.join(EXE_NAME));
    command
        .args(std::env::args_os().skip(1))
        .env(RELAUNCH_ENV, std::process::id().to_string())
        // Essai : une installation automatique par lancement, jamais en boucle.
        .env_remove("SION_GPUI_UPDATE_AUTOINSTALL");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn().context("relaunch")?;
    Ok(())
}

/// Au démarrage : attendre l'ancienne version qui vient de nous lancer, puis
/// effacer ce qu'elle a laissé. À appeler avant tout autre thread.
pub fn finish_previous_update() {
    if let Some(pid) = std::env::var(RELAUNCH_ENV).ok().and_then(|v| v.parse::<u32>().ok()) {
        // SAFETY: tout début de `main`, aucun autre thread ne lit l'environnement.
        unsafe { std::env::remove_var(RELAUNCH_ENV) };
        wait_for_exit(pid, Duration::from_secs(30));
    }
    if let Some(root) = install_root() {
        cleanup(&root);
    }
}

fn cleanup(root: &Path) {
    let _ = std::fs::remove_dir_all(root.join(WORK_DIR));
    for relative in files(root).unwrap_or_default() {
        if relative
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.contains(OLD_SUFFIX))
        {
            let _ = std::fs::remove_file(root.join(relative));
        }
    }
}

#[cfg(target_os = "linux")]
fn wait_for_exit(pid: u32, limit: Duration) {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Err(_) => return,
            // Zombie : il a fini, son parent ne l'a pas encore relevé.
            Ok(stat) if stat.rsplit(')').next().is_some_and(|s| s.trim_start().starts_with('Z')) => {
                return;
            }
            Ok(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

#[cfg(windows)]
fn wait_for_exit(pid: u32, limit: Duration) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    // SAFETY: handle ouvert ici, fermé ici ; aucun pointeur partagé.
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(handle, limit.as_millis().min(u32::MAX as u128) as u32);
            let _ = CloseHandle(handle);
        }
    }
    let _ = Instant::now();
}

#[cfg(not(any(target_os = "linux", windows)))]
fn wait_for_exit(_pid: u32, _limit: Duration) {
    let _ = Instant::now();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SUFFIX: &str = "-linux-x86_64.tar.gz";

    fn release(tag: &str, prerelease: bool, signed: bool) -> Value {
        let version = tag.trim_start_matches('v');
        let name = format!("Sion-GPUI-{version}{SUFFIX}");
        let base = format!("https://github.com/{REPO}/releases/download/{tag}");
        let mut assets = vec![json!({"name": name, "size": 10, "browser_download_url": format!("{base}/{name}")})];
        if signed {
            assets.push(json!({"name": format!("{name}.sig"), "browser_download_url": format!("{base}/{name}.sig")}));
        }
        json!({"tag_name": tag, "prerelease": prerelease, "draft": false, "assets": assets,
               "html_url": format!("https://github.com/{REPO}/releases/tag/{tag}")})
    }

    #[test]
    fn betas_are_offered_only_when_requested_and_ordered_by_semver() {
        let releases = [
            release("v2.1.0-beta.9", true, true),
            release("v2.1.0-beta.10", true, true),
            release("v2.0.4", false, true),
        ];
        let stable = select(&releases, "2.0.3", false, SUFFIX).unwrap();
        assert_eq!((stable.version.as_str(), stable.channel), ("2.0.4", "stable"));
        let beta = select(&releases, "2.1.0-beta.1", true, SUFFIX).unwrap();
        assert_eq!((beta.version.as_str(), beta.channel), ("2.1.0-beta.10", "beta"));
        assert!(select(&releases, "2.1.0-beta.10", true, SUFFIX).is_none());
        // Une bêta installée ne se voit pas proposer une stable plus ancienne.
        assert!(select(&releases, "2.1.0-beta.10", false, SUFFIX).is_none());
    }

    #[test]
    fn unsigned_foreign_or_other_platform_packages_are_ignored() {
        assert!(select(&[release("v2.2.0", false, false)], "2.1.0", false, SUFFIX).is_none());
        assert!(select(&[release("v2.2.0", false, true)], "2.1.0", false, "-windows-x64.zip").is_none());
        let mut foreign = release("v2.2.0", false, true);
        foreign["assets"][0]["browser_download_url"] = "https://example.com/Sion.tar.gz".into();
        assert!(select(&[foreign], "2.1.0", false, SUFFIX).is_none());
        let mut draft = release("v2.2.0", false, true);
        draft["draft"] = true.into();
        assert!(select(&[draft], "2.1.0", false, SUFFIX).is_none());
    }

    #[test]
    fn the_embedded_key_is_the_tauri_update_key() {
        let config: Value =
            serde_json::from_str(include_str!("../../src-tauri/tauri.conf.json")).unwrap();
        assert_eq!(config["plugins"]["updater"]["pubkey"], PUBLIC_KEY);
        decode_public_key(PUBLIC_KEY).unwrap();
    }

    // Clé jetable et signature produites par `tauri signer` (même outil que
    // la release) pour le contenu « hello sion ».
    const TEST_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDU0MTU4M0VCRkJFREY4QUYKUldTditPMzc2NE1WVkgrWHVWeUNETWNNU0NqYjFVdC9nME5XS1U2N1RYU1dTMm5ZQ3Mwa2s5QVYK";
    const TEST_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTditPMzc2NE1WVkMwRXNSS01JVjZIaVY2cm5LNFIyTWdlbjJDYmpIbm1SOVExa1NYQ20rWE9pQmVvQXdNQ09IcjlDdEZxbTVwYlZYM0ZEOFd6REhINms2N1JQdlB2VmcwPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk2MDczOTA3CWZpbGU6cGFja2FnZQo1dDU1UmYrVkpaQ3BUcnhJT2xsYVZTcTQ1Z2VITHh2dlZkTmVaM1J0TkVlSWJaWS8vcDJIZ21hT0VXRmlIZ0tkTXU2WEdqcjJhK2NNSUNXaG1QWFBBQT09Cg==";

    #[test]
    fn only_the_signed_package_passes_the_signature_check() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("package");
        let key = decode_public_key(TEST_KEY).unwrap();
        let signature = decode_signature(TEST_SIGNATURE.as_bytes()).unwrap();
        std::fs::write(&path, b"hello sion").unwrap();
        verify_with(&key, &path, &signature).unwrap();
        // Signé par une autre clé que celle des mises à jour Sion : refusé.
        assert!(verify_file(&path, &signature).is_err());
        std::fs::write(&path, b"hello sion!").unwrap();
        assert!(verify_with(&key, &path, &signature).is_err());
    }

    #[test]
    fn package_paths_stay_inside_the_bundle() {
        assert_eq!(
            bundle_relative(Path::new("sion-gpui/sion-gpui-libs/a.so")).unwrap(),
            Some(PathBuf::from("sion-gpui-libs/a.so"))
        );
        assert_eq!(bundle_relative(Path::new("./sion-gpui/")).unwrap(), None);
        assert!(bundle_relative(Path::new("sion-gpui/../evil")).is_err());
        assert!(bundle_relative(Path::new("/etc/passwd")).is_err());
        assert!(bundle_relative(Path::new("other/file")).is_err());
    }

    #[test]
    fn apply_replaces_files_and_rolls_back_on_failure() {
        let root = tempfile::tempdir().unwrap();
        let staged = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("keep.txt"), "old-only").unwrap();
        std::fs::write(root.path().join("app"), "v1").unwrap();
        std::fs::create_dir_all(staged.path().join("libs")).unwrap();
        std::fs::write(staged.path().join("app"), "v2").unwrap();
        std::fs::write(staged.path().join("libs/new.so"), "lib").unwrap();
        apply(root.path(), staged.path()).unwrap();
        assert_eq!(std::fs::read_to_string(root.path().join("app")).unwrap(), "v2");
        assert_eq!(std::fs::read_to_string(root.path().join("libs/new.so")).unwrap(), "lib");
        assert_eq!(std::fs::read_to_string(root.path().join("keep.txt")).unwrap(), "old-only");
        assert!(root.path().join(format!("app{OLD_SUFFIX}")).exists());
        cleanup(root.path());
        assert!(!root.path().join(format!("app{OLD_SUFFIX}")).exists());

        // Un dossier à la place d'un fichier attendu fait échouer : tout revient.
        let again = tempfile::tempdir().unwrap();
        std::fs::write(again.path().join("app"), "v3").unwrap();
        std::fs::create_dir_all(again.path().join("zz/blocked")).unwrap();
        std::fs::write(again.path().join("zz/blocked/file"), "x").unwrap();
        std::fs::write(root.path().join("zz"), "a file where a folder is expected").unwrap();
        assert!(apply(root.path(), again.path()).is_err());
        assert_eq!(std::fs::read_to_string(root.path().join("app")).unwrap(), "v2");
        assert!(!root.path().join(format!("app{OLD_SUFFIX}")).exists());
    }

    #[test]
    fn a_tar_package_is_extracted_and_validated() {
        let directory = tempfile::tempdir().unwrap();
        let package = directory.path().join("Sion-GPUI-9.9.9-linux-x86_64.tar.gz");
        {
            let file = std::fs::File::create(&package).unwrap();
            let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(file, flate2::Compression::fast()));
            for (path, body) in [
                (format!("sion-gpui/{EXE_NAME}"), "exe"),
                (format!("sion-gpui/{LAUNCHER}"), "run"),
                ("sion-gpui/sion-gpui-libs/FFMPEG-STATIC.txt".into(), "static"),
            ] {
                let mut header = tar::Header::new_gnu();
                header.set_size(body.len() as u64);
                header.set_mode(0o644);
                header.set_cksum();
                builder.append_data(&mut header, path, body.as_bytes()).unwrap();
            }
            builder.into_inner().unwrap().finish().unwrap();
        }
        let staged = directory.path().join("new");
        extract(&package, &staged).unwrap();
        assert_eq!(std::fs::read_to_string(staged.join(EXE_NAME)).unwrap(), "exe");
        assert!(staged.join("sion-gpui-libs/FFMPEG-STATIC.txt").is_file());
    }
}
