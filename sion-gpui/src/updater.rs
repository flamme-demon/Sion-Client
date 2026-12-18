//! Mises à jour du client GPUI depuis les releases GitHub.
//!
//! Même sélection que le client Tauri (`src/services/updateService.ts`) : la
//! plus haute version strictement supérieure à la version courante, les
//! préversions (alpha, bêta, rc) seulement si l'utilisateur les demande. Le
//! paquet de la plateforme (`Sion_Client-<version>-x86_64.AppImage` ou
//! `Sion.Client_<version>_x64-setup.exe`, les noms du client 2.0) n'est installé qu'avec une signature minisign valide de
//! la clé des mises à jour, la même que Tauri : un paquet modifié ou sans
//! `.sig` est refusé avant de remplacer quoi que ce soit.
//!
//! - Linux : l'AppImage lancée (`$APPIMAGE`) est remplacée d'un seul
//!   renommage, puis relancée ; la nouvelle attend la fin de l'ancienne.
//! - Windows : le nouvel installeur est lancé en silencieux (`/S /PID=…`). Il
//!   attend la fin de ce processus, se réinstalle dans le même dossier
//!   (registre de l'installeur) puis relance Sion.
//!
//! Hors paquet (build de développement, archive dézippée), seule la recherche
//! est proposée, avec le lien de téléchargement.

use anyhow::{Context, Result, anyhow, ensure};
use base64::Engine;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const REPO: &str = "flamme-demon/Sion-Client";
/// Clé publique des paquets signés par la release : la même que celle des
/// clients Tauri 2.0 bureau, qui vérifient avec elle les paquets GPUI qu'on
/// leur propose. Ne jamais la changer sans nouvelle clé côté release.
const PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEM4NDcxOUE2QzVBOUI0M0IKUldRN3RLbkZwaGxIeUh3emF2bVJIYmN0UTZHVUUrdGFPNi9VNzdVMVI4a3ZrQitTcEZvcWhlSWwK";
const MAX_PACKAGE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_SIGNATURE_BYTES: usize = 4096;
/// Téléchargement en cours, à côté de l'AppImage : même système de fichiers,
/// donc remplacement atomique par renommage.
#[cfg(target_os = "linux")]
const PART_SUFFIX: &str = ".sion-update";
/// Sous-dossier du dossier temporaire où attend l'installeur Windows.
#[cfg(windows)]
const UPDATE_DIR: &str = "sion-gpui-update";
/// Désinstalleur posé par `build-scripts/gpui-installer.nsi` : sa présence
/// distingue une copie installée d'une archive dézippée.
#[cfg(windows)]
const UNINSTALLER: &str = "uninstall.exe";
/// Posée sur le processus relancé : PID de l'ancien, qu'il attend.
const RELAUNCH_ENV: &str = "SION_GPUI_UPDATED_FROM";
const AUTOINSTALL_ENV: &str = "SION_GPUI_UPDATE_AUTOINSTALL";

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
    /// Notes de la release (Markdown GitHub), lues dans « Voir les nouveautés ».
    pub notes: String,
}

/// Ce que la mise à jour remplace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installation {
    /// Fichier AppImage en cours d'exécution.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    AppImage(PathBuf),
    /// Dossier d'une installation faite par l'installeur Windows.
    #[cfg_attr(not(windows), allow(dead_code))]
    Installer(PathBuf),
}

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Début et fin du nom du paquet de cette plateforme dans une release.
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

/// Essais de bout en bout (`build-scripts/check-gpui-update.py`) : flux de
/// releases local et clé de signature de test. Sans ces variables, seules les
/// releases GitHub signées de la clé Sion sont acceptées ; qui pose
/// l'environnement du processus peut de toute façon y lancer autre chose.
fn test_feed() -> Option<String> {
    std::env::var("SION_GPUI_UPDATE_FEED").ok().filter(|feed| !feed.is_empty())
}

/// Installer dès qu'une version est trouvée, sans clic : essais seulement,
/// jamais sans flux de test.
pub fn test_autoinstall() -> bool {
    test_feed().is_some() && std::env::var(AUTOINSTALL_ENV).as_deref() == Ok("1")
}

pub fn testing() -> bool {
    test_feed().is_some()
}

/// Release à proposer parmi la réponse de l'API GitHub, ou aucune.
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

/// Le nom d'un asset sert de nom de fichier local : un seul composant.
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

/// Cherche une version plus récente pour cette plateforme.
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
    let update = select(&releases, current_version(), beta, pattern);
    log::info!(
        "[Sion][mise-a-jour] {} release(s), version={}, bêtas={beta}, proposée={}",
        releases.len(),
        current_version(),
        update.as_ref().map_or("aucune", |u| u.version.as_str())
    );
    Ok(update)
}

/// Copie en cours d'exécution, si elle peut se mettre à jour elle-même.
pub fn installation() -> Option<Installation> {
    #[cfg(target_os = "linux")]
    {
        // Le runtime AppImage pose APPIMAGE (le fichier) et APPDIR (son point
        // de montage) : l'exécutable doit venir de ce montage, sinon la
        // variable est un héritage d'un autre programme.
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

/// Où poser le paquet téléchargé avant de l'installer.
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

/// Télécharge et vérifie le paquet. Rien n'est encore remplacé : voir
/// [`install`]. Un paquet refusé est effacé.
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

/// Installe le paquet vérifié par [`download`] et lance la nouvelle version,
/// qui attend la fin de ce processus : il ne reste qu'à quitter.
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
                // Essai : une installation automatique par lancement, jamais en boucle.
                .env_remove(AUTOINSTALL_ENV);
            command.spawn().context("installer")?;
            Ok(())
        }
    }
}

/// Remplacement d'un seul renommage : l'AppImage en cours d'exécution garde
/// l'ancien fichier ouvert, le chemin désigne aussitôt la nouvelle.
fn replace_file(package: &Path, target: &Path) -> Result<()> {
    std::fs::rename(package, target).with_context(|| {
        let _ = std::fs::remove_file(package);
        format!("{} {}", crate::i18n::t("gpui.update.readOnly"), target.display())
    })
}

/// Lance la version installée avec les mêmes arguments ; elle attendra la
/// fin de ce processus avant de démarrer.
fn relaunch(program: &Path) -> Result<()> {
    let mut command = std::process::Command::new(program);
    command
        .args(std::env::args_os().skip(1))
        .env(RELAUNCH_ENV, std::process::id().to_string())
        // Essai : une installation automatique par lancement, jamais en boucle.
        .env_remove(AUTOINSTALL_ENV);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn().context("relaunch")?;
    Ok(())
}

/// Au démarrage : attendre l'ancienne version qui vient de nous lancer, puis
/// effacer ce qu'une mise à jour interrompue a laissé. À appeler avant tout
/// autre thread.
pub fn finish_previous_update() {
    if let Some(pid) = std::env::var(RELAUNCH_ENV).ok().and_then(|v| v.parse::<u32>().ok()) {
        // SAFETY: tout début de `main`, aucun autre thread ne lit l'environnement.
        unsafe { std::env::remove_var(RELAUNCH_ENV) };
        wait_for_exit(pid, Duration::from_secs(30));
    }
    #[cfg(target_os = "linux")]
    if let Some(Installation::AppImage(appimage)) = installation() {
        let _ = std::fs::remove_file(part_path(&appimage));
    }
    // L'installeur qui vient de nous lancer peut tourner encore : l'effacement
    // échoue alors, et réussira au démarrage suivant.
    #[cfg(windows)]
    let _ = std::fs::remove_dir_all(std::env::temp_dir().join(UPDATE_DIR));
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
        // Les notes affichées sont celles de la version proposée.
        assert_eq!(beta.notes, "## Sion 2.1.0-beta.10\r\n\r\n- Nouveauté");
        assert!(select(&releases, "2.1.0-beta.10", true, LINUX).is_none());
        // Une bêta installée ne se voit pas proposer une stable plus ancienne.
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
        // Le nom de l'asset devient un nom de fichier local.
        let mut escaping = release("v2.2.0", false, true);
        escaping["assets"][0]["name"] = "Sion_Client-../../x-x86_64.AppImage".into();
        escaping["assets"][1]["name"] = "Sion_Client-../../x-x86_64.AppImage.sig".into();
        assert!(select(&[escaping], "2.1.0", false, LINUX).is_none());
    }

    #[test]
    fn the_embedded_key_is_the_release_update_key() {
        // Identifiant minisign de la clé de la release (C84719A6C5A9B43B),
        // celle qu'embarquent aussi les clients Tauri 2.0 bureau.
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(PUBLIC_KEY)
            .unwrap();
        assert!(String::from_utf8(decoded).unwrap().contains("C84719A6C5A9B43B"));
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
        // Ouvert comme le tient le runtime AppImage pendant l'exécution.
        let running = std::fs::File::open(&appimage).unwrap();
        std::fs::write(&part, "new").unwrap();
        replace_file(&part, &appimage).unwrap();
        assert_eq!(std::fs::read_to_string(&appimage).unwrap(), "new");
        assert!(!part.exists());
        drop(running);
        // Dossier en lecture seule : erreur claire, rien de laissé derrière.
        let missing = directory.path().join("absent/Sion.AppImage");
        std::fs::write(&part, "again").unwrap();
        assert!(replace_file(&part, &missing).is_err());
        assert!(!part.exists());
    }
}
