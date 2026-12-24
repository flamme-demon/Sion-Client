//! Private, bounded local logs. Export contains selected logs/reports only,
//! never the Matrix store, credentials, preferences or downloaded models.
use crate::sync_ext::LockExt;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

const LOG_LIMIT: u64 = 2 * 1024 * 1024;
const LOG_COUNT: usize = 3;
const HOUR: u64 = 3600;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn sion_target(target: &str) -> bool {
    [
        "sion_gpui",
        "sion_matrix",
        "sion_inference",
        "sion_asr",
        "sion_native_audio",
    ]
    .iter()
    .any(|prefix| {
        target == *prefix
            || target
                .strip_prefix(prefix)
                .is_some_and(|s| s.starts_with("::"))
    })
}
fn file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}
fn regular_files(folder: &Path, extension: &str) -> Result<Vec<(PathBuf, u64, SystemTime)>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let mut files = vec![];
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_file()
            || !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case(extension))
        {
            continue;
        }
        let meta = entry.metadata()?;
        files.push((path, meta.len(), meta.modified().unwrap_or(UNIX_EPOCH)));
    }
    files.sort_by_key(|(_, _, time)| std::cmp::Reverse(*time));
    Ok(files)
}

#[derive(Default, Deserialize, Serialize)]
struct Configuration {
    expire_a: u64,
}

pub struct Diagnostic {
    directory: PathBuf,
    expires: AtomicU64,
    modification: Mutex<()>,
    logs: Mutex<()>,
}
impl Diagnostic {
    pub fn new(directory: &Path) -> Result<Self> {
        let expires = fs::read(directory.join("diagnostic.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Configuration>(&b).ok())
            .map(|c| c.expire_a)
            .filter(|expiry| *expiry > now() && *expiry <= now() + HOUR)
            .unwrap_or(0);
        fs::create_dir_all(directory.join("logs"))?;
        Ok(Self {
            directory: directory.into(),
            expires: AtomicU64::new(expires),
            modification: Mutex::new(()),
            logs: Mutex::new(()),
        })
    }
    fn expiry(&self, time: u64) -> u64 {
        let expiry = self.expires.load(Ordering::Acquire);
        if expiry <= time { 0 } else { expiry }
    }
    pub fn configure(&self, enabled: bool) -> Result<()> {
        let _guard = self.modification.lock_or_recover();
        let expires = if enabled { now() + HOUR } else { 0 };
        crate::config::private_write(
            &self.directory.join("diagnostic.json"),
            &serde_json::to_vec(&Configuration { expire_a: expires })?,
        )?;
        self.expires.store(expires, Ordering::Release);
        log::info!(
            "Diagnostic détaillé {}",
            if enabled {
                "activé pour une heure"
            } else {
                "désactivé"
            }
        );
        Ok(())
    }
    pub fn logs_directory(&self) -> PathBuf {
        self.directory.join("logs")
    }
    fn write(&self, text: &[u8]) -> Result<()> {
        let _guard = self.logs.lock_or_recover();
        let folder = self.logs_directory();
        let current = folder.join("sion-gpui.log");
        if fs::metadata(&current).is_ok_and(|m| m.len() + text.len() as u64 > LOG_LIMIT) {
            let _ = fs::remove_file(folder.join(format!("sion-gpui-{}.log", LOG_COUNT - 1)));
            for i in (1..LOG_COUNT - 1).rev() {
                let _ = fs::rename(
                    folder.join(format!("sion-gpui-{i}.log")),
                    folder.join(format!("sion-gpui-{}.log", i + 1)),
                );
            }
            fs::rename(&current, folder.join("sion-gpui-1.log"))?;
        }
        file_options().open(current)?.write_all(text)?;
        Ok(())
    }
    pub fn state(&self) -> Result<serde_json::Value> {
        let local = regular_files(&self.directory.join("CrashDumps"), "dmp")?;
        #[cfg(target_os = "linux")]
        let system = crate::diagnostic_linux::lister();
        // Complété plus bas par l'état de la capture système (Linux).
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let mut state = serde_json::json!({
            "actif": self.expiry(now()) != 0, "expire_a": self.expiry(now()),
            "plateforme": std::env::consts::OS,
            "capture_disponible": false, "capture_active": false,
            "rapports": local.len(), "taille_rapports": local.iter().map(|(_, n, _)| n).sum::<u64>()
        });
        #[cfg(target_os = "linux")]
        {
            state["capture_disponible"] = system.disponible.into();
            state["capture_active"] = system.disponible.into();
            state["capture_erreur"] = serde_json::json!(system.erreur);
            state["rapports"] = (local.len() + system.rapports.len()).into();
            state["taille_rapports"] = (local.iter().map(|(_, n, _)| n).sum::<u64>()
                + system.rapports.iter().map(|r| r.taille).sum::<u64>())
            .into();
        }
        Ok(state)
    }
    pub fn export(
        &self,
        destination: &Path,
        reports: bool,
        mut metadata: serde_json::Value,
    ) -> Result<PathBuf> {
        let parent = destination
            .parent()
            .context("Diagnostic destination has no parent")?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        #[cfg(target_os = "linux")]
        let cores = if reports {
            Some(crate::diagnostic_linux::extraire().map_err(anyhow::Error::msg)?)
        } else {
            None
        };
        #[cfg(target_os = "linux")]
        let core_files = if let Some(cores) = &cores {
            regular_files(&cores.0, "core")?
        } else {
            vec![]
        };
        #[cfg(not(target_os = "linux"))]
        let core_files = vec![];
        let logs = regular_files(&self.logs_directory(), "log")?;
        let dumps = if reports {
            regular_files(&self.directory.join("CrashDumps"), "dmp")?
        } else {
            vec![]
        };
        let mut zip = zip::ZipWriter::new(temporary.as_file_mut());
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(0o600)
            .large_file(true);
        let mut included = vec![];
        for (prefix, files, count) in [
            ("journaux", logs, LOG_COUNT),
            ("crashs", dumps, 2),
            ("crashs", core_files, 2),
        ] {
            for (path, length, _) in files.into_iter().take(count) {
                if length == 0 {
                    continue;
                }
                let name = format!(
                    "{prefix}/{}",
                    path.file_name()
                        .context("Invalid diagnostic filename")?
                        .to_string_lossy()
                );
                let file = File::open(&path)?;
                zip.start_file(&name, options)?;
                anyhow::ensure!(
                    std::io::copy(&mut file.take(length), &mut zip)? == length,
                    "Log changed during export; retry"
                );
                included.push(name);
            }
        }
        metadata["format"] = "sion-diagnostic".into();
        metadata["schema"] = 1.into();
        metadata["client"] = "Sion GPUI".into();
        metadata["version"] = env!("CARGO_PKG_VERSION").into();
        metadata["date_unix"] = now().into();
        metadata["systeme"] = std::env::consts::OS.into();
        metadata["architecture"] = std::env::consts::ARCH.into();
        metadata["diagnostic"] = self.state()?;
        metadata["fichiers"] = serde_json::json!(included);
        zip.start_file("diagnostic.json", options)?;
        zip.write_all(&serde_json::to_vec_pretty(&metadata)?)?;
        zip.finish()?;
        temporary.as_file().sync_all()?;
        temporary.persist(destination).map_err(|e| e.error)?;
        Ok(destination.into())
    }
    pub fn install(self: &Arc<Self>) -> Result<()> {
        let stderr = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,sion_gpui=debug,sion_matrix=debug,sion_inference=debug,sion_asr=debug,sion_native_audio=debug")).build();
        log::set_boxed_logger(Box::new(Logger {
            diagnostic: self.clone(),
            stderr,
        }))?;
        log::set_max_level(log::LevelFilter::Debug);
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            #[cfg(target_os = "linux")]
            log::error!(
                "[resources at panic] {}",
                serde_json::to_string(&crate::gpu_memory::sample()).unwrap_or_default()
            );
            log::error!(
                "[panic] {info}\n{}",
                std::backtrace::Backtrace::force_capture()
            );
            log::logger().flush();
            previous(info);
        }));
        log::info!(
            "Sion GPUI {} — {} {} — pid {}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            std::process::id()
        );
        #[cfg(debug_assertions)]
        log::info!("[build] mode développement");
        #[cfg(target_os = "linux")]
        {
            let diagnostic = Arc::downgrade(self);
            // Chasse mémoire : profils du tas Rust (voir `jemalloc_heap`).
            let heap_profiles = std::env::var_os("SION_HEAP_PROFILE")
                .map(std::path::PathBuf::from)
                .filter(|dir| std::fs::create_dir_all(dir).is_ok());
            std::thread::Builder::new()
                .name("sion-resource-watch".into())
                .spawn(move || {
                    for minute in 0u64.. {
                        let Some(diagnostic) = diagnostic.upgrade() else {
                            break;
                        };
                        if let Some(dir) = heap_profiles
                            .as_ref()
                            .filter(|_| crate::jemalloc_heap::profile_due(minute))
                        {
                            let file = dir.join(format!(
                                "sion-{}-{minute:04}min.heap",
                                std::process::id()
                            ));
                            if crate::jemalloc_heap::dump_profile(&file) {
                                log::info!("[resources] profil du tas écrit ({minute} min)");
                            } else {
                                log::warn!(
                                    "[resources] profil du tas impossible : lancer avec _RJEM_MALLOC_CONF=prof:true"
                                );
                            }
                        }
                        // Keep one bounded numeric sample per minute in the private
                        // rotating file, without adding a stream of console messages.
                        let record = format!(
                            "{} INFO [resources] {}\n",
                            chrono::Local::now().to_rfc3339(),
                            serde_json::to_string(&crate::gpu_memory::sample()).unwrap_or_default()
                        );
                        let _ = diagnostic.write(record.as_bytes());
                        drop(diagnostic);
                        // The sample above shows what glibc kept since the last
                        // minute; give those free pages back to the OS.
                        #[cfg(target_env = "gnu")]
                        crate::glibc_heap::trim();
                        let Some(dir) = heap_profiles.as_ref() else {
                            std::thread::sleep(std::time::Duration::from_secs(60));
                            continue;
                        };
                        // Chasse mémoire : créer `<dossier>/demande` avec un nom
                        // dedans donne tout de suite un relevé et un profil,
                        // pour comparer avant et après un geste.
                        let request = dir.join("demande");
                        for _ in 0..60 {
                            std::thread::sleep(std::time::Duration::from_secs(1));
                            let Ok(name) = std::fs::read_to_string(&request) else {
                                continue;
                            };
                            let name: String = name
                                .chars()
                                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                                .take(60)
                                .collect();
                            #[cfg(target_env = "gnu")]
                            crate::glibc_heap::trim();
                            crate::jemalloc_heap::dump_profile(&dir.join(format!("{name}.heap")));
                            let _ = std::fs::write(
                                dir.join(format!("{name}.json")),
                                serde_json::to_string(&crate::gpu_memory::sample())
                                    .unwrap_or_default(),
                            );
                            let _ = std::fs::remove_file(&request);
                        }
                    }
                })?;
        }
        Ok(())
    }
}
struct Logger {
    diagnostic: Arc<Diagnostic>,
    stderr: env_logger::Logger,
}

/// Une ligne du pont `log` de libwebrtc (cible exacte `libwebrtc`, posée par
/// `ensure_log_sink` du vendor) double le relais `sion_gpui::webrtc_log` : on
/// la laisse à ce dernier. Les cibles `libwebrtc::native::*` sont les
/// diagnostics Rust du vendor, pas des copies, et restent filtrées normalement.
fn duplicate_webrtc_record(target: &str, relay_active: bool) -> bool {
    relay_active && target == "libwebrtc"
}

/// Vrai quand `webrtc_log::install()` relaie déjà les messages libwebrtc.
fn webrtc_relay_active() -> bool {
    #[cfg(feature = "native-voice")]
    {
        crate::webrtc_log::installed()
    }
    #[cfg(not(feature = "native-voice"))]
    {
        false
    }
}

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        if duplicate_webrtc_record(metadata.target(), webrtc_relay_active()) {
            return false;
        }
        metadata.level() <= log::Level::Warn
            || (sion_target(metadata.target())
                && (metadata.level() <= log::Level::Info
                    || (metadata.level() <= log::Level::Debug
                        && self.diagnostic.expiry(now()) != 0)))
    }
    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        if self.stderr.enabled(record.metadata()) {
            self.stderr.log(record);
        }
        // Bound individual records as well as the rotating files.
        let text = format!(
            "{} {} [{}] {}\n",
            chrono::Local::now().to_rfc3339(),
            record.level(),
            record.target(),
            record.args()
        );
        let mut end = text.len().min(64 * 1024);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if let Err(e) = self.diagnostic.write(text[..end].as_bytes()) {
            eprintln!("Sion log: {e}");
        }
    }
    fn flush(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gpu_texture_traces_stay_quiet_while_sion_diagnostics_can_be_enabled() {
        use log::Log;
        let directory = tempfile::tempdir().unwrap();
        let diagnostic = Arc::new(Diagnostic::new(directory.path()).unwrap());
        let logger = Logger {
            diagnostic: diagnostic.clone(),
            stderr: env_logger::Builder::new().build(),
        };
        let metadata = |target, level| log::Metadata::builder().target(target).level(level).build();
        for enabled in [false, true] {
            diagnostic.configure(enabled).unwrap();
            assert!(!logger.enabled(&metadata("blade_graphics::hal::resource", log::Level::Info)));
            assert!(!logger.enabled(&metadata(
                "blade_graphics::hal::resource",
                log::Level::Debug
            )));
            assert!(logger.enabled(&metadata("blade_graphics::hal::resource", log::Level::Warn)));
            assert!(logger.enabled(&metadata("sion_gpui::voice", log::Level::Info)));
            assert_eq!(
                logger.enabled(&metadata("sion_gpui::voice", log::Level::Debug)),
                enabled
            );
            assert!(!logger.enabled(&metadata("sion_gpui::voice", log::Level::Trace)));
        }
    }
    #[test]
    fn verbose_mode_persists_for_one_hour_and_expires_without_a_timer() {
        let folder = tempfile::tempdir().unwrap();
        let diagnostic = Diagnostic::new(folder.path()).unwrap();
        diagnostic.configure(true).unwrap();
        let expiry = diagnostic.expiry(now());
        assert!((now() + 3598..=now() + 3600).contains(&expiry));
        assert_eq!(
            Diagnostic::new(folder.path()).unwrap().expiry(now()),
            expiry
        );
        assert_eq!(diagnostic.expiry(expiry), 0);
        diagnostic.configure(false).unwrap();
        assert_eq!(Diagnostic::new(folder.path()).unwrap().expiry(now()), 0);
        assert!(sion_target("sion_gpui::voice"));
        assert!(!sion_target("sion_gpui_other"));
    }
    #[test]
    fn logs_rotate_and_export_excludes_sessions_and_unselected_reports() {
        let folder = tempfile::tempdir().unwrap();
        let diagnostic = Diagnostic::new(folder.path()).unwrap();
        fs::write(folder.path().join("session.json"), b"SECRET").unwrap();
        fs::create_dir(folder.path().join("CrashDumps")).unwrap();
        fs::write(folder.path().join("CrashDumps/private.dmp"), b"MEMORY").unwrap();
        for _ in 0..5 {
            diagnostic.write(&vec![b'x'; LOG_LIMIT as usize]).unwrap();
        }
        assert_eq!(
            regular_files(&diagnostic.logs_directory(), "log")
                .unwrap()
                .len(),
            LOG_COUNT
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            symlink(
                folder.path().join("session.json"),
                diagnostic.logs_directory().join("session.log"),
            )
            .unwrap();
            assert_eq!(
                fs::metadata(diagnostic.logs_directory().join("sion-gpui.log"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        let destination = folder.path().join("export.zip");
        diagnostic
            .export(&destination, false, serde_json::json!({}))
            .unwrap();
        let archive = zip::ZipArchive::new(File::open(destination).unwrap()).unwrap();
        assert_eq!(archive.len(), LOG_COUNT + 1);
        assert!(
            archive.file_names().all(|n| {
                n.is_ok_and(|n| n == "diagnostic.json" || n.starts_with("journaux/sion-gpui"))
            })
        );
        assert!(
            !folder.path().read_dir().unwrap().any(|e| e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".tmp"))
        );
    }
}

#[cfg(test)]
mod webrtc_filter_tests {
    use super::duplicate_webrtc_record;

    #[test]
    fn le_doublon_du_pont_libwebrtc_est_ecarte_quand_le_relais_est_actif() {
        assert!(duplicate_webrtc_record("libwebrtc", true));
        // Sans relais actif, rien ne justifie de perdre la ligne.
        assert!(!duplicate_webrtc_record("libwebrtc", false));
        // Le relais Sion et les diagnostics Rust du vendor ne sont pas des copies.
        assert!(!duplicate_webrtc_record("sion_gpui::webrtc_log", true));
        assert!(!duplicate_webrtc_record(
            "libwebrtc::native::desktop_capturer",
            true
        ));
    }
}
