//! Updates of the GPUI client from the GitHub releases.
//!
//! Selection: the highest version strictly above the current one, the pre-releases (alpha, beta,
//! rc) only when the user asks for them. The package of the platform
//! (`Sion_Client-<version>-x86_64.AppImage` or `Sion.Client_<version>_x64-setup.exe`, the names of
//! the 2.0 client) is only installed with a valid minisign signature from the key of the updates: a
//! modified package or one without a `.sig` is refused before anything is replaced.
//!
//! - Linux: the running AppImage (`$APPIMAGE`) is replaced with a single rename, then started
//!   again; the new one waits for the end of the old one.
//! - Windows: the new installer is started silently (`/S /PID=…`). It waits for the end of this
//!   process, installs itself again in the same folder (registry of the installer) then starts Sion
//!   again.
//!
//! Outside a package (development build, unzipped archive), only the search is offered, with the
//! download link.

use anyhow::{Context, Result, anyhow, ensure};
use base64::Engine;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const REPO: &str = "flamme-demon/Sion-Client";
/// Public key of the packages signed by the release: the same as that of the
/// Tauri 2.0 desktop clients, which check with it the GPUI packages offered to
/// them. Never change it without a new key on the release side.
const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEM4NDcxOUE2QzVBOUI0M0IKUldRN3RLbkZwaGxIeUh3emF2bVJIYmN0UTZHVUUrdGFPNi9VNzdVMVI4a3ZrQitTcEZvcWhlSWwK";
const MAX_PACKAGE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_SIGNATURE_BYTES: usize = 4096;
/// Download in progress, next to the AppImage: same file system, so an atomic
/// replacement through a rename.
#[cfg(target_os = "linux")]
const PART_SUFFIX: &str = ".sion-update";
/// Subfolder of the temporary folder where the Windows installer waits.
#[cfg(windows)]
const UPDATE_DIR: &str = "sion-gpui-update";
/// Uninstaller put by `build-scripts/gpui-installer.nsi`: its presence tells an
/// installed copy from an unzipped archive.
#[cfg(windows)]
const UNINSTALLER: &str = "uninstall.exe";
/// Set on the process started again: PID of the old one, for which it waits.
const RELAUNCH_ENV: &str = "SION_GPUI_UPDATED_FROM";
const AUTOINSTALL_ENV: &str = "SION_GPUI_UPDATE_AUTOINSTALL";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    /// "stable", "alpha", "beta", "rc" or "experimental" (`update.channel.*` keys).
    pub channel: &'static str,
    pub package_name: String,
    pub package_url: String,
    pub package_size: u64,
    pub signature_url: String,
    pub release_url: String,
    /// Notes of the release (GitHub Markdown), read in "See what is new".
    pub notes: String,
}

/// What the update replaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installation {
    /// Running AppImage file.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    AppImage(PathBuf),
    /// Folder of an installation made by the Windows installer.
    #[cfg_attr(not(windows), allow(dead_code))]
    Installer(PathBuf),
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Start and end of the name of the package of this platform in a release.
fn package_pattern() -> Option<Pattern> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some(("Sion_Client-", "-x86_64.AppImage")),
        ("windows", "x86_64") => Some(("Sion.Client_", "_x64-setup.exe")),
        _ => None,
    }
}

type Pattern = (&'static str, &'static str);

fn channel(version: &semver::Version) -> &'static str {
    match version.pre.as_str().split('.').next().unwrap_or_default() {
        "" => "stable",
        "alpha" => "alpha",
        "beta" => "beta",
        "rc" => "rc",
        _ => "experimental",
    }
}

/// End-to-end tests (`build-scripts/check-gpui-update.py`): local release feed
/// and test signing key. Without these variables, only the GitHub releases
/// signed by the Sion key are accepted; whoever sets the environment of the
/// process can run something else there anyway.
fn test_feed() -> Option<String> {
    std::env::var("SION_GPUI_UPDATE_FEED").ok().filter(|feed| !feed.is_empty())
}

/// Install as soon as a version is found, without a click: tests only, never
/// without a test feed.
pub fn test_autoinstall() -> bool {
    test_feed().is_some() && std::env::var(AUTOINSTALL_ENV).as_deref() == Ok("1")
}

pub fn testing() -> bool {
    test_feed().is_some()
}

/// Release to offer among the answer of the GitHub API, or none.
pub fn select(releases: &[Value], current: &str, beta: bool, pattern: Pattern) -> Option<UpdateInfo> {
    select_from(
        releases,
        current,
        beta,
        pattern,
        &format!("https://github.com/{REPO}/releases/download/"),
    )
}

fn select_from(
    releases: &[Value],
    current: &str,
    beta: bool,
    (prefix, suffix): Pattern,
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
                asset["name"].as_str().is_some_and(|name| {
                    name.starts_with(prefix) && name.ends_with(suffix) && plain_file_name(name)
                })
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
                notes: release["body"].as_str().unwrap_or_default().trim().to_owned(),
            };
            Some((version, info))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, info)| info)
}

/// The name of an asset serves as a local file name: a single component.
fn plain_file_name(name: &str) -> bool {
    !name.contains(['/', '\\', ':']) && !name.starts_with('.')
}

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(60))
        .user_agent("Sion-Client")
        .build()?)
}

/// Looks for a more recent version for this platform.
pub async fn check(beta: bool) -> Result<Option<UpdateInfo>> {
    let Some(pattern) = package_pattern() else {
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
        let update = select_from(&releases, current_version(), beta, pattern, &downloads);
        log::info!(
            "[Sion][mise-a-jour] flux de test, proposée={}",
            update.as_ref().map_or("aucune", |u| u.version.as_str())
        );
        return Ok(update);
    }
    let mut releases = Vec::new();
    // GitHub sorts by publication date, not by SemVer: several pages.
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
    let update = select(&releases, current_version(), beta, pattern);
    log::info!(
        "[Sion][mise-a-jour] {} release(s), version={}, bêtas={beta}, proposée={}",
        releases.len(),
        current_version(),
        update.as_ref().map_or("aucune", |u| u.version.as_str())
    );
    Ok(update)
}

/// Running copy, when it can update itself.
pub fn installation() -> Option<Installation> {
    #[cfg(target_os = "linux")]
    {
        // The AppImage runtime sets APPIMAGE (the file) and APPDIR (its mount
        // point): the executable must come from this mount, otherwise the
        // variable is inherited from another program.
        let exe = std::env::current_exe().ok()?;
        let appimage = PathBuf::from(std::env::var_os("APPIMAGE")?);
        let appdir = PathBuf::from(std::env::var_os("APPDIR")?);
        (exe.starts_with(&appdir) && appimage.is_file()).then_some(Installation::AppImage(appimage))
    }
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().ok()?;
        let root = exe.parent()?;
        (exe.file_name()?.eq_ignore_ascii_case("sion-gpui.exe")
            && root.join(UNINSTALLER).is_file()
            && root.join("sion-gpui-libs").join("FFMPEG-STATIC.txt").is_file())
        .then(|| Installation::Installer(root.to_path_buf()))
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}

/// Public key in the format of tauri.conf.json: the `.pub` file in base64.
fn decode_public_key(encoded: &str) -> Result<minisign_verify::PublicKey> {
    let text = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(encoded)?)?;
    minisign_verify::PublicKey::decode(&text).map_err(|error| anyhow!("public key: {error}"))
}

/// A Tauri `.sig` is the minisign signature encoded in base64.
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
        // Signature without a prehash (old minisign format): whole reading.
        Err(minisign_verify::Error::UnsupportedLegacyMode) => {
            key.verify(&std::fs::read(path)?, signature, true)
        }
        Err(error) => Err(error),
    }
    .map_err(|error| anyhow!("{}: {error}", crate::i18n::t("gpui.update.badSignature")))
}

/// Where to put the downloaded package before installing it.
fn package_path(installation: &Installation, info: &UpdateInfo) -> Result<PathBuf> {
    ensure!(plain_file_name(&info.package_name), "unexpected package name");
    match installation {
        #[cfg(target_os = "linux")]
        Installation::AppImage(appimage) => Ok(part_path(appimage)),
        #[cfg(windows)]
        Installation::Installer(_) => {
            Ok(std::env::temp_dir().join(UPDATE_DIR).join(&info.package_name))
        }
        #[allow(unreachable_patterns)]
        _ => Err(anyhow!(crate::i18n::t("gpui.update.notPackaged"))),
    }
}

#[cfg(target_os = "linux")]
fn part_path(appimage: &Path) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(appimage.file_name().unwrap_or_default());
    name.push(PART_SUFFIX);
    appimage.with_file_name(name)
}

/// Downloads and checks the package. Nothing is replaced yet: see [`install`].
/// A refused package is erased.
pub async fn download(
    info: &UpdateInfo,
    installation: &Installation,
    progress: impl Fn(u64, Option<u64>),
) -> Result<PathBuf> {
    use tokio::io::AsyncWriteExt;
    let package = package_path(installation, info)?;
    if let Some(parent) = package.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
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

    let mut response = client.get(&info.package_url).send().await?.error_for_status()?;
    let total = response
        .content_length()
        .or(Some(info.package_size).filter(|size| *size > 0));
    ensure!(total.unwrap_or(0) <= MAX_PACKAGE_BYTES, "package too large");
    let mut file = tokio::fs::File::create(&package).await.with_context(|| {
        let folder = package.parent().unwrap_or(&package);
        format!("{} {}", crate::i18n::t("gpui.update.readOnly"), folder.display())
    })?;
    let result = async {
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
        ensure!(
            info.package_size == 0 || written == info.package_size,
            "incomplete download ({written} / {} bytes)",
            info.package_size
        );
        progress(written, total);
        Ok(())
    }
    .await;
    drop(file);
    let verified = match result {
        Ok(()) => {
            let package = package.clone();
            tokio::task::spawn_blocking(move || verify_file(&package, &signature)).await?
        }
        Err(error) => Err(error),
    };
    if let Err(error) = verified {
        let _ = tokio::fs::remove_file(&package).await;
        return Err(error);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tokio::fs::set_permissions(&package, std::fs::Permissions::from_mode(0o755)).await?;
    }
    Ok(package)
}

/// Installs the package checked by [`download`] and starts the new version,
/// which waits for the end of this process: all that is left is to quit.
pub fn install(installation: &Installation, package: &Path) -> Result<()> {
    match installation {
        Installation::AppImage(appimage) => {
            replace_file(package, appimage)?;
            log::info!("[Sion][mise-a-jour] {} remplacée, relance", appimage.display());
            relaunch(appimage)
        }
        Installation::Installer(root) => {
            log::info!(
                "[Sion][mise-a-jour] installeur lancé pour {} : {}",
                root.display(),
                package.display()
            );
            let mut command = std::process::Command::new(package);
            command
                .arg("/S")
                .arg(format!("/PID={}", std::process::id()))
                // Test: one automatic installation per launch, never in a loop.
                .env_remove(AUTOINSTALL_ENV);
            command.spawn().context("installer")?;
            Ok(())
        }
    }
}

/// Replacement with a single rename: the running AppImage keeps the old file
/// open, the path designates the new one at once.
fn replace_file(package: &Path, target: &Path) -> Result<()> {
    std::fs::rename(package, target).with_context(|| {
        let _ = std::fs::remove_file(package);
        format!("{} {}", crate::i18n::t("gpui.update.readOnly"), target.display())
    })
}

/// Starts the installed version with the same arguments; it will wait for the
/// end of this process before starting.
fn relaunch(program: &Path) -> Result<()> {
    let mut command = std::process::Command::new(program);
    command
        .args(std::env::args_os().skip(1))
        .env(RELAUNCH_ENV, std::process::id().to_string())
        // Test: one automatic installation per launch, never in a loop.
        .env_remove(AUTOINSTALL_ENV);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn().context("relaunch")?;
    Ok(())
}

/// At startup: wait for the old version that has just started this one, then
/// erase what an interrupted update left. To be called before any other thread.
pub fn finish_previous_update() {
    if let Some(pid) = std::env::var(RELAUNCH_ENV).ok().and_then(|v| v.parse::<u32>().ok()) {
        // SAFETY: very start of `main`, no other thread reads the environment.
        unsafe { std::env::remove_var(RELAUNCH_ENV) };
        wait_for_exit(pid, Duration::from_secs(30));
    }
    #[cfg(target_os = "linux")]
    if let Some(Installation::AppImage(appimage)) = installation() {
        let _ = std::fs::remove_file(part_path(&appimage));
    }
    // The installer that has just started this version may still be running:
    // the deletion then fails, and will succeed at the next startup.
    #[cfg(windows)]
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(UPDATE_DIR));
}

#[cfg(target_os = "linux")]
fn wait_for_exit(pid: u32, limit: Duration) {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Err(_) => return,
            // Zombie: it has ended, its parent has not reaped it yet.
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
    // SAFETY: handle opened here, closed here; no shared pointer.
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

    const LINUX: Pattern = ("Sion_Client-", "-x86_64.AppImage");
    const WINDOWS: Pattern = ("Sion.Client_", "_x64-setup.exe");

    fn release(tag: &str, prerelease: bool, signed: bool) -> Value {
        let version = tag.trim_start_matches('v');
        let name = format!("{}{version}{}", LINUX.0, LINUX.1);
        let base = format!("https://github.com/{REPO}/releases/download/{tag}");
        let mut assets = vec![json!({"name": name, "size": 10, "browser_download_url": format!("{base}/{name}")})];
        if signed {
            assets.push(json!({"name": format!("{name}.sig"), "browser_download_url": format!("{base}/{name}.sig")}));
        }
        json!({"tag_name": tag, "prerelease": prerelease, "draft": false, "assets": assets,
               "html_url": format!("https://github.com/{REPO}/releases/tag/{tag}"),
               "body": format!("## Sion {version}\r\n\r\n- Nouveauté\r\n")})
    }

    #[test]
    fn betas_are_offered_only_when_requested_and_ordered_by_semver() {
        let releases = [
            release("v2.1.0-beta.9", true, true),
            release("v2.1.0-beta.10", true, true),
            release("v2.0.4", false, true),
        ];
        let stable = select(&releases, "2.0.3", false, LINUX).unwrap();
        assert_eq!((stable.version.as_str(), stable.channel), ("2.0.4", "stable"));
        let beta = select(&releases, "2.1.0-beta.1", true, LINUX).unwrap();
        assert_eq!((beta.version.as_str(), beta.channel), ("2.1.0-beta.10", "beta"));
        // The displayed notes are those of the offered version.
        assert_eq!(beta.notes, "## Sion 2.1.0-beta.10\r\n\r\n- Nouveauté");
        assert!(select(&releases, "2.1.0-beta.10", true, LINUX).is_none());
        // An installed beta is not offered an older stable version.
        assert!(select(&releases, "2.1.0-beta.10", false, LINUX).is_none());
    }

    #[test]
    fn unsigned_foreign_or_other_platform_packages_are_ignored() {
        assert!(select(&[release("v2.2.0", false, false)], "2.1.0", false, LINUX).is_none());
        assert!(select(&[release("v2.2.0", false, true)], "2.1.0", false, WINDOWS).is_none());
        let mut foreign = release("v2.2.0", false, true);
        foreign["assets"][0]["browser_download_url"] = "https://example.com/Sion.AppImage".into();
        assert!(select(&[foreign], "2.1.0", false, LINUX).is_none());
        let mut draft = release("v2.2.0", false, true);
        draft["draft"] = true.into();
        assert!(select(&[draft], "2.1.0", false, LINUX).is_none());
        // The name of the asset becomes a local file name.
        let mut escaping = release("v2.2.0", false, true);
        escaping["assets"][0]["name"] = "Sion_Client-../../x-x86_64.AppImage".into();
        escaping["assets"][1]["name"] = "Sion_Client-../../x-x86_64.AppImage.sig".into();
        assert!(select(&[escaping], "2.1.0", false, LINUX).is_none());
    }

    #[test]
    fn the_embedded_key_is_the_release_update_key() {
        // Minisign identifier of the key of the release (C84719A6C5A9B43B), the
        // one that the Tauri 2.0 desktop clients also embed.
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(PUBLIC_KEY)
            .unwrap();
        assert!(String::from_utf8(decoded).unwrap().contains("C84719A6C5A9B43B"));
        decode_public_key(PUBLIC_KEY).unwrap();
    }

    // Throwaway key and signature produced by `tauri signer` (same tool as the
    // release) for the content "hello sion".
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
        // Signed by another key than that of the Sion updates: refused.
        assert!(verify_file(&path, &signature).is_err());
        std::fs::write(&path, b"hello sion!").unwrap();
        assert!(verify_with(&key, &path, &signature).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_appimage_is_replaced_by_one_rename_next_to_it() {
        let directory = tempfile::tempdir().unwrap();
        let appimage = directory.path().join("Sion_Client-2.1.0-x86_64.AppImage");
        std::fs::write(&appimage, "old").unwrap();
        let info = UpdateInfo {
            version: "9.9.9".into(),
            channel: "stable",
            package_name: "Sion_Client-9.9.9-x86_64.AppImage".into(),
            package_url: String::new(),
            package_size: 0,
            signature_url: String::new(),
            release_url: String::new(),
            notes: String::new(),
        };
        let installation = Installation::AppImage(appimage.clone());
        let part = package_path(&installation, &info).unwrap();
        assert_eq!(part.parent(), appimage.parent());
        assert_eq!(part.file_name().unwrap(), ".Sion_Client-2.1.0-x86_64.AppImage.sion-update");
        // Opened as the AppImage runtime holds it while it runs.
        let running = std::fs::File::open(&appimage).unwrap();
        std::fs::write(&part, "new").unwrap();
        replace_file(&part, &appimage).unwrap();
        assert_eq!(std::fs::read_to_string(&appimage).unwrap(), "new");
        assert!(!part.exists());
        drop(running);
        // Read-only folder: clear error, nothing left behind.
        let missing = directory.path().join("absent/Sion.AppImage");
        std::fs::write(&part, "again").unwrap();
        assert!(replace_file(&part, &missing).is_err());
        assert!(!part.exists());
    }
}
