//! Chat URL imports keep paths on disk and use the same owned, cancellable
//! process tree as board imports. Playback never uses this import job.
use crate::sync_ext::LockExt;
use crate::{
    backend::{Backend, Event},
    composer::DraftFile,
    i18n::t,
    ytdlp::{BrowserAccess, media_with},
};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sion_inference::MediaJob;
use std::{
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Duration,
};

pub(crate) mod formats;

/// Débit d'une conversion sans limite de taille, selon le petit côté de
/// l'image : de quoi rester proche de l'AV1 logiciel en qualité constante.
fn debit_selon_resolution(petit_cote: u32) -> u64 {
    match petit_cote {
        0..=480 => 900,
        481..=720 => 1_800,
        721..=1080 => 3_200,
        _ => 6_000,
    }
}

#[derive(Clone)]
pub enum Step {
    Detect,
    Install,
    Probe {
        url: String,
    },
    Download {
        url: String,
        height: u32,
        range: Option<(f64, f64)>,
        title: String,
        duration: f64,
    },
    /// Seconde sonde, uniquement après un clic explicite sur « Réessayer avec
    /// ce navigateur ». Le variant anonyme ci-dessus reste la seule entrée du
    /// tableau d'import et des tests existants.
    ProbeBrowser {
        url: String,
        browser: BrowserAccess,
    },
    /// Téléchargement qui doit réutiliser exactement la source consentie pour
    /// la sonde ayant abouti.
    DownloadBrowser {
        url: String,
        height: u32,
        range: Option<(f64, f64)>,
        title: String,
        duration: f64,
        browser: BrowserAccess,
    },
    /// Téléchargement complet pour le découpeur : flux assemblés, sans coupe
    /// ni conversion. La source reste dans `cache/imports` le temps de
    /// choisir l'extrait (`browser` : consentement vérifié par la sonde).
    Fetch {
        url: String,
        height: u32,
        browser: Option<BrowserAccess>,
    },
    /// Extrait choisi dans le découpeur (`None` : la vidéo entière) : coupe
    /// par copie des flux, conversion si la limite du serveur l'exige, puis
    /// brouillon de pièce jointe.
    Finish {
        source: PathBuf,
        range: Option<(f64, f64)>,
        title: String,
    },
}
pub enum Imported {
    Ready { installed: bool, limit: u64 },
    Info(Info),
    File(OwnedVideo),
    Source(FetchedSource),
}

/// Vidéo téléchargée en entier, que le découpeur du chat lit et coupe. Elle
/// vit dans `cache/imports`, possédée par le registre des imports : la lâcher
/// la supprime, et un refus (fichier encore ouvert sous Windows) la laisse au
/// registre, qui la retire à la fermeture de Sion.
pub struct FetchedSource {
    path: PathBuf,
    folder: PathBuf,
    temps: std::sync::Arc<crate::imports::ImportTemps>,
    pub duration: f64,
    pub size: u64,
}
impl FetchedSource {
    pub fn path(&self) -> &Path {
        &self.path
    }
}
impl Drop for FetchedSource {
    fn drop(&mut self) {
        self.temps.discard_owned(&self.folder, &self.path);
    }
}

/// Dropping a cancelled or unclaimed result removes its private staged file.
/// Only the composer may take ownership after checking room/account/request.
pub struct OwnedVideo {
    file: DraftFile,
    keep: bool,
}
impl OwnedVideo {
    pub fn adopt(mut self) -> DraftFile {
        self.keep = true;
        self.file.clone()
    }
}
impl Drop for OwnedVideo {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.file.path);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Format {
    pub height: u32,
    pub codec: String,
    pub ext: String,
    pub size: u64,
}
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Info {
    pub title: String,
    pub duration: f64,
    pub options: Vec<Format>,
    /// Poids estimé de la piste audio que `yt-dlp` prendra (`ba/b`), pour la
    /// garde 40 Mo de l'import de son.
    #[serde(default)]
    pub audio_size: u64,
}
impl Info {
    pub fn preferred(&self, limit: u64) -> Option<u32> {
        self.options
            .iter()
            .rev()
            .find(|f| f.size > 0 && f.size <= limit)
            .or_else(|| self.options.last())
            .map(|f| f.height)
    }
    /// Choix automatique : la meilleure définition qui tient sous le plafond,
    /// et seulement quand aucun extrait n'est nécessaire. Un format de poids
    /// inconnu (0) n'est jamais retenu : on ne télécharge pas à l'aveugle.
    pub fn auto_pick(&self, limit: u64) -> Option<u32> {
        if self.duration > 300. {
            return None;
        }
        self.options
            .iter()
            .filter(|format| format.size > 0 && format.size <= limit)
            .max_by_key(|format| format.height)
            .map(|format| format.height)
    }
}

pub(crate) fn url(value: &str) -> Result<String> {
    let url = reqwest::Url::parse(value.trim()).context(t("gpui.invalidVideoUrl"))?;
    anyhow::ensure!(
        matches!(url.scheme(), "http" | "https") && url.host_str().is_some(),
        "{}",
        t("gpui.invalidVideoUrl")
    );
    Ok(url.to_string())
}
fn checked(output: Output, browser: Option<&BrowserAccess>) -> Result<Vec<u8>> {
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        // Une tentative authentifiée ne restitue jamais le stderr brut :
        // chemins, profil ou valeurs de cookies ne doivent pas atteindre l'UI.
        if let Some(access) = browser {
            anyhow::bail!("{}", crate::video_browser::failure_message(&stderr, access));
        }
        anyhow::bail!("{}", stderr.chars().take(2000).collect::<String>());
    }
    Ok(output.stdout)
}
fn run(
    job: &MediaJob,
    command: &mut Command,
    seconds: u64,
    cap: usize,
    browser: Option<&BrowserAccess>,
) -> Result<Vec<u8>> {
    checked(
        job.run(command, Duration::from_secs(seconds), cap)
            .map_err(anyhow::Error::msg)?,
        browser,
    )
}

/// Champs projetés par la sonde compacte, partagés par les deux variantes.
const PROJECTION: &str = r#"{"title":%(title)j,"duration":%(duration)j,"formats":%(formats.:.{height,vcodec,acodec,ext,filesize,filesize_approx,abr,tbr,vbr,url})j}"#;

/// Construit la sonde compacte. `--ignore-config` reste le premier argument,
/// les options de navigateur restent avant `--`, et l'URL est toujours le
/// dernier argument, jamais interprétée comme une option.
fn probe_command(
    executable: &str,
    address: &str,
    browser: Option<&BrowserAccess>,
) -> Command {
    let mut command = crate::hidden_command(executable);
    command.args(["--ignore-config"]);
    if let Some(browser) = browser {
        command.args(browser.arguments());
    }
    command.args([
        "--simulate",
        "--print",
        PROJECTION,
        "--output-na-placeholder",
        "null",
        "--no-playlist",
        "--playlist-items",
        "1",
        "--no-warnings",
        "--socket-timeout",
        "20",
        "-S",
        formats::TRI_FORMATS,
        "--",
        address,
    ]);
    command
}

pub(crate) fn probe(job: &MediaJob, address: &str, executable: &str) -> Result<Info> {
    probe_with(job, address, executable, None)
}

/// Sonde anonyme (`browser == None`) ou explicitement consentie. Une sonde
/// navigateur n'accepte qu'une publication Instagram dont l'hôte et le chemin
/// ont été validés ici aussi, pas seulement dans l'interface.
pub(crate) fn probe_with(
    job: &MediaJob,
    address: &str,
    executable: &str,
    browser: Option<&BrowserAccess>,
) -> Result<Info> {
    // `--dump-json` dumps every format and every caption track: 11,6 Mo sur un
    // Short réel, au-delà du plafond de 8 Mio. `--simulate --print` projette
    // seulement les champs lus par `formats::resume` (titre, durée, formats),
    // 239 Ko sur le même Short. Les champs absents sortent en `null` grâce à
    // `--output-na-placeholder`, donc la ligne reste un JSON valide.
    let address = match browser {
        Some(access) => crate::video_browser::authorized_url(address, access)
            .map_err(|_| anyhow::anyhow!(t("gpui.invalidVideoUrl")))?,
        None => url(address)?,
    };
    let bytes = run(
        job,
        &mut probe_command(executable, &address, browser),
        60,
        8 * 1024 * 1024,
        browser,
    )?;
    let line = bytes
        .split(|b| *b == b'\n')
        .find(|line| line.first() == Some(&b'{'))
        .context(t("gpui.videoFormatsUnavailable"))?;
    let metadata: Value = serde_json::from_slice(line)?;
    let info: Info = serde_json::from_value(formats::resume(&metadata))?;
    anyhow::ensure!(
        !info.options.is_empty(),
        "{}",
        t("gpui.videoFormatsUnavailable")
    );
    Ok(info)
}

/// Version check shared by the chat and board URL imports: yt-dlp is the only
/// external program, and a five-second check must stay available while an
/// import owns the media slot.
pub(crate) async fn detect(executable: String) -> bool {
    tokio::task::spawn_blocking(move || {
        sion_inference::decode_media(
            crate::hidden_command(executable).arg("--version"),
            Duration::from_secs(5),
            4096,
        )
        .is_ok_and(|output| output.status.success())
    })
    .await
    .unwrap_or(false)
}

fn conversion_metrics(info: &crate::video_loader::abi::Info) -> Result<(f64, u32)> {
    let duration = info.duration_ms as f64 / 1000.;
    anyhow::ensure!(
        duration.is_finite() && duration > 0.,
        t("gpui.ui.the_duration_of_this_media_is_unavailable")
    );
    let width = info.width.min(16384);
    let height = info.height.min(16384);
    let side = if width == 0 || height == 0 {
        720
    } else {
        width.min(height)
    };
    Ok((duration, side))
}

/// Software conversion order, from the best quality per bit to the last
/// resort. The module reports which of them actually open here: OpenH264 is
/// absent from some FFmpeg builds (the distribution package on this machine),
/// so MPEG-4 is the effective fallback instead of being assumed.
const CONVERSION_ENCODERS: &[&str] = &["libsvtav1", "libaom-av1", "libopenh264", "mpeg4"];

/// Convert `source` under `limit`, cutting `range` when given. The policy
/// stays here (audio share, bitrate from the size budget and the side, two
/// bitrate attempts); the mechanics live in the native module, so no external
/// program is launched and no encoder trial command is needed.
pub(crate) fn convert(
    job: &MediaJob,
    source: &Path,
    work: &Path,
    limit: u64,
    range: Option<(u64, u64)>,
    progress: impl Fn(&'static str, u64) + Send + Sync + Clone + 'static,
) -> Result<PathBuf> {
    let module =
        crate::video_loader::available().context(t("gpui.ui.native_video_module_required"))?;
    let info = module
        .info(source)
        .context(t("gpui.ui.cannot_play_this_file"))?;
    let (duration, side) = conversion_metrics(&info)?;
    // The budget covers the encoded excerpt, not the whole source.
    let duration = match range {
        Some((start, end)) => {
            let seconds = end.saturating_sub(start) as f64 / 1000.;
            anyhow::ensure!(seconds > 0., "{}", t("extVideo.rangeRequired"));
            seconds
        }
        None => duration,
    };
    // Reserve room for audio, the container and bitrate variation. Verify the
    // actual output after each attempt; never truncate a file to meet the cap.
    let audio = if limit as f64 * 8. / duration > 256_000. {
        96
    } else {
        32
    };
    let budget = ((limit as f64 * 8. * 0.86 / duration / 1000.) as u64)
        .saturating_sub(audio)
        .max(24)
        .min(debit_selon_resolution(side));
    let listing = module
        .encoders()
        .context(t("gpui.ui.native_video_module_required"))?;
    let candidates: Vec<&str> = CONVERSION_ENCODERS
        .iter()
        .copied()
        .filter(|name| {
            listing["video"].as_array().is_some_and(|entries| {
                entries
                    .iter()
                    .any(|entry| entry["name"] == *name && entry["usable"] == true)
            })
        })
        .collect();
    anyhow::ensure!(!candidates.is_empty(), "{}", t("gpui.videoCannotFit"));
    let (start_ms, end_ms) = range.unwrap_or((0, 0));
    let duration_ms = if range.is_some() {
        end_ms.saturating_sub(start_ms)
    } else {
        0
    };
    let target = work.join("converted.mp4");
    let stopped = std::sync::atomic::AtomicBool::new(false);
    for bitrate in [budget, budget * 2 / 3] {
        for candidate in &candidates {
            job.ensure_active().map_err(anyhow::Error::msg)?;
            progress("convert", 0);
            let send = progress.clone();
            let stopped = &stopped;
            let total = (duration * 1_000_000.).max(1.) as u64;
            let observer = move |done: u64, reported: u64| {
                let total = if reported > 0 { reported } else { total };
                send("convert", (done.saturating_mul(100) / total).min(100));
                if job.ensure_active().is_err() {
                    stopped.store(true, std::sync::atomic::Ordering::Release);
                }
            };
            let result = module.encode(
                source,
                &target,
                candidate,
                bitrate.max(24) as u32,
                0,
                0,
                start_ms,
                duration_ms,
                "aac",
                audio as u32,
                stopped,
                observer,
            );
            job.ensure_active().map_err(anyhow::Error::msg)?;
            if result.is_ok()
                && std::fs::metadata(&target).is_ok_and(|m| m.len() > 0 && m.len() <= limit)
            {
                progress("convert", 100);
                return Ok(target);
            }
            if let Err(error) = result {
                log::info!("[Sion][vidéo] conversion {candidate} {bitrate} kbit/s : {error:#}");
            }
            let _ = std::fs::remove_file(&target);
        }
    }
    anyhow::bail!(t("gpui.videoCannotFit"))
}

pub(crate) fn download(
    job: &MediaJob,
    directory: &Path,
    owner: String,
    step: Step,
    limit: u64,
    executable: &str,
    progress: impl Fn(&'static str, u64) + Send + Sync + Clone + 'static,
) -> Result<OwnedVideo> {
    let (
        address,
        height,
        range,
        title,
        duration,
        browser,
    ) = match step {
        Step::Download {
            url,
            height,
            range,
            title,
            duration,
        } => (url, height, range, title, duration, None),
        Step::DownloadBrowser {
            url,
            height,
            range,
            title,
            duration,
            browser,
        } => (url, height, range, title, duration, Some(browser)),
        _ => unreachable!(),
    };
    let address = match &browser {
        Some(access) => crate::video_browser::authorized_url(&address, access)
            .map_err(|_| anyhow::anyhow!(t("gpui.invalidVideoUrl")))?,
        None => url(&address)?,
    };
    anyhow::ensure!(
        duration.is_finite() && duration >= 0.,
        "{}",
        t("extVideo.rangeRequired")
    );
    if duration > 300. {
        anyhow::ensure!(range.is_some(), "{}", t("extVideo.rangeRequired"));
    }
    if let Some((start, end)) = range {
        anyhow::ensure!(
            start.is_finite()
                && end.is_finite()
                && start >= 0.
                && end > start
                && (duration == 0. || end <= duration),
            "{}",
            t("extVideo.rangeRequired")
        );
    }
    crate::composer_backend::checked_draft_directory(directory)?;
    let drafts = directory.join("drafts");
    std::fs::create_dir_all(&drafts)?;
    let work = tempfile::Builder::new()
        .prefix("video-import-")
        .tempdir_in(&drafts)?;
    let module =
        crate::video_loader::available().context(t("gpui.ui.native_video_module_required"))?;
    let send = progress.clone();
    let callback: crate::ytdlp::PercentCallback =
        std::sync::Arc::new(move |percent| send("download", percent));
    progress("download", 0);
    // Two streams when the host has no combined format; yt-dlp only writes
    // files on disk, the native module joins and cuts them below.
    let streams = media_with(
        job,
        executable,
        &address,
        work.path(),
        "2G",
        height,
        Some(callback),
        browser.as_ref(),
    )?;
    job.ensure_active().map_err(anyhow::Error::msg)?;
    store(
        job,
        &module,
        &drafts,
        work.path(),
        (&streams.video, streams.audio.as_deref()),
        range,
        limit,
        (owner, title),
        "download",
        progress,
    )
}

/// Coupe `video` (+ `audio`, sinon la piste du même fichier) sur `range`,
/// convertit si la limite l'exige et range le résultat parmi les brouillons
/// du chat. `remux_phase` nomme la progression de la copie des flux :
/// assemblage d'un téléchargement ou préparation d'un extrait.
#[allow(clippy::too_many_arguments)]
fn store(
    job: &MediaJob,
    module: &crate::video_loader::Decoder,
    drafts: &Path,
    work: &Path,
    (video, audio): (&Path, Option<&Path>),
    range: Option<(f64, f64)>,
    limit: u64,
    (owner, title): (String, String),
    remux_phase: &'static str,
    progress: impl Fn(&'static str, u64) + Send + Sync + Clone + 'static,
) -> Result<OwnedVideo> {
    let (start_ms, end_ms) = range
        .map(|(start, end)| ((start * 1000.).round() as u64, (end * 1000.).round() as u64))
        .unwrap_or((0, 0));
    let remux = |container: &str, start: u64, end: u64, target: &Path| {
        let stopped = std::sync::atomic::AtomicBool::new(false);
        let render = |done: u64, total: u64| {
            if total > 0 {
                progress(remux_phase, (done * 100 / total).min(100));
            }
            if job.ensure_active().is_err() {
                stopped.store(true, std::sync::atomic::Ordering::Release);
            }
        };
        module.remux(video, audio, start, end, container, target, &stopped, render)
    };
    let mut source = work.join("source.mp4");
    // Matroska has no edit list, so a stream copy can only start at the
    // previous keyframe. When the codec cannot go in MP4 and a range was
    // asked for, the excerpt is re-encoded below, which is frame accurate.
    let mut exact = false;
    let mut result = remux("mp4", start_ms, end_ms, &source);
    if let Err(error) = &result {
        // VP8/other codecs have no MP4 mapping: Matroska copies them as-is.
        if error.to_string().contains("cannot be stored in MP4") {
            source = work.join("source.mkv");
            exact = range.is_some();
            result = remux("mkv", 0, 0, &source);
        }
    }
    result?;
    job.ensure_active().map_err(anyhow::Error::msg)?;
    let metadata = std::fs::metadata(&source)?;
    anyhow::ensure!(
        metadata.is_file() && metadata.len() > 0,
        "{}",
        t("gpui.videoNoFile")
    );
    let source = if exact {
        // One pass: exact cut and size budget together. A failed encode keeps
        // the old behaviour, at the cost of a keyframe-aligned start.
        match convert(
            job,
            &source,
            work,
            limit,
            Some((start_ms, end_ms)),
            progress.clone(),
        ) {
            Ok(converted) => converted,
            Err(error) => {
                log::info!("[Sion][vidéo] découpe exacte impossible, repli image clé : {error:#}");
                let cut = work.join("source-cut.mkv");
                remux("mkv", start_ms, end_ms, &cut)?;
                cut
            }
        }
    } else if metadata.len() > limit {
        convert(job, &source, work, limit, None, progress.clone())?
    } else {
        source
    };
    let metadata = std::fs::metadata(&source)?;
    anyhow::ensure!(
        metadata.len() > 0 && metadata.len() <= limit,
        "{}",
        t("gpui.videoCannotFit")
    );
    let ext = source
        .extension()
        .and_then(|s| s.to_str())
        .filter(|s| s.len() <= 8 && s.chars().all(|c| c.is_ascii_alphanumeric()))
        .context(t("gpui.videoNoFile"))?;
    let id = uuid::Uuid::new_v4().to_string();
    let destination = drafts.join(format!("{id}.{ext}"));
    let mut file = DraftFile::placeholder(owner, destination.clone());
    file.id = id;
    file.owned = true;
    let title: String = title
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\'))
        .take(160)
        .collect();
    file.name = format!(
        "{}.{}",
        if title.trim().is_empty() {
            t("extVideo.original").to_owned()
        } else {
            title
        },
        ext
    );
    file.size = metadata.len();
    file.modified_ns = crate::composer::modified(&metadata);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&source, &destination)?;
    let owned = OwnedVideo { file, keep: false };
    job.ensure_active().map_err(anyhow::Error::msg)?;
    progress(remux_phase, 100);
    Ok(owned)
}

/// Télécharge la vidéo entière dans `folder` (`cache/imports`) et assemble
/// ses flux, sans coupe ni conversion : le découpeur la lit telle quelle.
/// Tout ce qui s'écrit vit dans un dossier de travail possédé avant la
/// première écriture ; seule la source assemblée en sort, promue au registre.
pub(crate) fn fetch(
    job: &MediaJob,
    folder: &Path,
    temps: &std::sync::Arc<crate::imports::ImportTemps>,
    step: Step,
    executable: &str,
    progress: impl Fn(&'static str, u64) + Send + Sync + Clone + 'static,
) -> Result<FetchedSource> {
    let Step::Fetch {
        url: address,
        height,
        browser,
    } = step
    else {
        unreachable!()
    };
    let address = match &browser {
        Some(access) => crate::video_browser::authorized_url(&address, access)
            .map_err(|_| anyhow::anyhow!(t("gpui.invalidVideoUrl")))?,
        None => url(&address)?,
    };
    let module =
        crate::video_loader::available().context(t("gpui.ui.native_video_module_required"))?;
    crate::imports::create_private_folder(folder)?;
    let work = tempfile::Builder::new()
        .prefix("chat-video-")
        .tempdir_in(folder)?;
    // Sion se ferme : le registre a déjà retiré le dossier.
    anyhow::ensure!(temps.register(folder, work.path()), "{}", t("gpui.videoNoFile"));
    let work = work.keep();
    let result = (|| -> Result<FetchedSource> {
        let send = progress.clone();
        let callback: crate::ytdlp::PercentCallback =
            std::sync::Arc::new(move |percent| send("download", percent));
        progress("download", 0);
        let streams = media_with(
            job,
            executable,
            &address,
            &work,
            "2G",
            height,
            Some(callback),
            browser.as_ref(),
        )?;
        job.ensure_active().map_err(anyhow::Error::msg)?;
        let remux = |container: &str, target: &Path| {
            let stopped = std::sync::atomic::AtomicBool::new(false);
            let render = |done: u64, total: u64| {
                if total > 0 {
                    progress("download", (done * 100 / total).min(100));
                }
                if job.ensure_active().is_err() {
                    stopped.store(true, std::sync::atomic::Ordering::Release);
                }
            };
            module.remux(
                &streams.video,
                streams.audio.as_deref(),
                0,
                0,
                container,
                target,
                &stopped,
                render,
            )
        };
        // Nom unique : la promotion range le fichier à plat dans le dossier
        // des imports, à côté de ceux des boards.
        let id = uuid::Uuid::new_v4();
        let mut joined = work.join(format!("{id}.mp4"));
        let mut result = remux("mp4", &joined);
        if let Err(error) = &result {
            if error.to_string().contains("cannot be stored in MP4") {
                joined = work.join(format!("{id}.mkv"));
                result = remux("mkv", &joined);
            }
        }
        result?;
        job.ensure_active().map_err(anyhow::Error::msg)?;
        let size = std::fs::metadata(&joined)?.len();
        anyhow::ensure!(size > 0, "{}", t("gpui.videoNoFile"));
        let info = module
            .info(&joined)
            .context(t("gpui.ui.cannot_play_this_file"))?;
        let (duration, _) = conversion_metrics(&info)?;
        anyhow::ensure!(
            info.width > 0 && info.height > 0,
            "{}",
            t("gpui.videoNoFile")
        );
        let path = temps
            .promote(folder, &joined)
            .context(t("gpui.videoNoFile"))?;
        Ok(FetchedSource {
            path,
            folder: folder.to_path_buf(),
            temps: temps.clone(),
            duration,
            size,
        })
    })();
    // Le dossier de travail ne garde que les flux et les `.part` ; s'il
    // résiste, il reste au registre pour la fermeture.
    temps.discard_owned(folder, &work);
    if result.is_ok() {
        progress("download", 100);
    }
    result
}

/// Extrait final d'une source téléchargée par [`fetch`] : la source n'est
/// jamais modifiée (le découpeur peut encore la lire), l'extrait part dans
/// les brouillons du chat comme un téléchargement direct.
pub(crate) fn finish(
    job: &MediaJob,
    directory: &Path,
    owner: String,
    step: Step,
    limit: u64,
    progress: impl Fn(&'static str, u64) + Send + Sync + Clone + 'static,
) -> Result<OwnedVideo> {
    let Step::Finish {
        source,
        range,
        title,
    } = step
    else {
        unreachable!()
    };
    let source = crate::imports::local_import_file(
        &directory.join("cache/imports"),
        &source.to_string_lossy(),
    )?;
    let module =
        crate::video_loader::available().context(t("gpui.ui.native_video_module_required"))?;
    let info = module
        .info(&source)
        .context(t("gpui.ui.cannot_play_this_file"))?;
    let (duration, _) = conversion_metrics(&info)?;
    if let Some((start, end)) = range {
        anyhow::ensure!(
            start.is_finite()
                && end.is_finite()
                && start >= 0.
                && end > start
                && end <= duration + 0.5,
            "{}",
            t("extVideo.rangeRequired")
        );
    }
    crate::composer_backend::checked_draft_directory(directory)?;
    let drafts = directory.join("drafts");
    std::fs::create_dir_all(&drafts)?;
    let work = tempfile::Builder::new()
        .prefix("video-import-")
        .tempdir_in(&drafts)?;
    progress("prepare", 0);
    store(
        job,
        &module,
        &drafts,
        work.path(),
        (&source, None),
        range,
        limit,
        (owner, title),
        "prepare",
        progress,
    )
}

impl Backend {
    pub(crate) fn cancel_chat_videos(&self) {
        let mut pending = self.chat_video_cancellations.lock_or_recover();
        for (id, _) in pending.drain() {
            sion_inference::cancel_media(format!("gpui-chat-video-{id}"));
        }
    }
    pub(crate) async fn chat_video(&self, id: u64, owner: String, step: Step) -> Result<()> {
        let limit = self.draft_limit().await;
        let result: Result<Imported> = async {
            if matches!(step, Step::Install) {
                let tx = self.events.clone();
                crate::tools::install_ytdlp(&self.directory, move |percent| {
                    let _ = tx.try_send(Event::ChatVideoProgress {
                        id,
                        phase: "install",
                        percent,
                    });
                })
                .await?;
                return Ok(Imported::Ready {
                    installed: true,
                    limit,
                });
            }
            if matches!(step, Step::Detect) {
                // A five-second version check must remain available while a
                // board import owns the media slot (or finishes cancellation).
                let executable = crate::tools::resolve("yt-dlp");
                let installed = detect(executable).await;
                return Ok(Imported::Ready { installed, limit });
            }
            let job =
                MediaJob::reserve(format!("gpui-chat-video-{id}")).map_err(anyhow::Error::msg)?;
            let directory = self.directory.clone();
            let tx = self.events.clone();
            let executable = crate::tools::resolve("yt-dlp");
            let temps = self.import_temps.clone();
            tokio::task::spawn_blocking(move || match step {
                Step::Detect => unreachable!(),
                Step::Probe { url } => probe(&job, &url, &executable).map(Imported::Info),
                Step::ProbeBrowser { url, browser } => {
                    probe_with(&job, &url, &executable, Some(&browser)).map(Imported::Info)
                }
                step @ Step::Download { .. } | step @ Step::DownloadBrowser { .. } => download(
                    &job,
                    &directory,
                    owner,
                    step,
                    limit,
                    &executable,
                    move |phase, percent| {
                        let _ = tx.try_send(Event::ChatVideoProgress { id, phase, percent });
                    },
                )
                .map(Imported::File),
                step @ Step::Fetch { .. } => fetch(
                    &job,
                    &directory.join("cache/imports"),
                    &temps,
                    step,
                    &executable,
                    move |phase, percent| {
                        let _ = tx.try_send(Event::ChatVideoProgress { id, phase, percent });
                    },
                )
                .map(Imported::Source),
                step @ Step::Finish { .. } => finish(
                    &job,
                    &directory,
                    owner,
                    step,
                    limit,
                    move |phase, percent| {
                        let _ = tx.try_send(Event::ChatVideoProgress { id, phase, percent });
                    },
                )
                .map(Imported::File),
                Step::Install => unreachable!(),
            })
            .await?
        }
        .await;
        self.events
            .send(Event::ChatVideo {
                id,
                result: result.map_err(|e| e.to_string()),
            })
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn probe_command_keeps_browser_options_before_the_separator_and_url() {
        let browser =
            BrowserAccess::new(
                crate::video_browser::Site::Instagram,
                crate::ytdlp::Browser::Brave,
                Some("Profil 2"),
            ).unwrap();
        let command = probe_command(
            "yt-dlp",
            "https://www.instagram.com/reel/Abc/",
            Some(&browser),
        );
        let arguments: Vec<String> = command
            .get_args()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();
        assert_eq!(arguments[0], "--ignore-config");
        let source = arguments
            .iter()
            .position(|argument| argument == "--cookies-from-browser")
            .expect("option navigateur");
        assert_eq!(arguments[source + 1], "brave:Profil 2");
        assert!(arguments.iter().any(|argument| argument == "--no-cache-dir"));
        let end = arguments
            .iter()
            .position(|argument| argument == "--")
            .expect("séparateur");
        assert!(source < end);
        assert_eq!(arguments.last().unwrap(), "https://www.instagram.com/reel/Abc/");
        assert!(arguments.iter().any(|argument| argument == PROJECTION));
        assert!(!arguments.iter().any(|argument| argument == "--cookies"));
        assert!(!arguments
            .iter()
            .any(|argument| argument == "--write-info-json"));

        let anonymous = probe_command("yt-dlp", "https://sion.test/video", None);
        let arguments: Vec<String> = anonymous
            .get_args()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();
        for forbidden in ["--cookies-from-browser", "--no-cache-dir", "--cookies"] {
            assert!(!arguments.iter().any(|argument| argument == forbidden));
        }
    }
    #[test]
    fn oversized_video_is_encoded_to_a_valid_bounded_file_using_its_actual_duration() {
        // No external program: the oversized source is produced by the native
        // module itself, then converted under the limit by the same policy.
        let directory = tempfile::tempdir().unwrap();
        let fixture = Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../crates/sion-video/tests/fixtures/fixture-av.mp4"
        ));
        let source = directory.path().join("source.mkv");
        let module = crate::video_loader::available().expect("module vidéo natif");
        let stopped = std::sync::atomic::AtomicBool::new(false);
        module
            .encode(
                fixture,
                &source,
                "libsvtav1",
                3_000,
                0,
                0,
                0,
                0,
                "aac",
                128,
                &stopped,
                |_, _| {},
            )
            .unwrap();
        let original_size = std::fs::metadata(&source).unwrap().len();
        let limit = 700 * 1024;
        assert!(original_size > limit, "source {original_size} o");
        let job = MediaJob::reserve("chat-video-compress-test".into()).unwrap();
        let output = convert(&job, &source, directory.path(), limit, None, |_, _| {}).unwrap();
        assert!(std::fs::metadata(&output).unwrap().len() <= limit);
        assert_eq!(std::fs::metadata(&source).unwrap().len(), original_size);
        let decoder = crate::video_loader::available().expect("module vidéo natif");
        let info = decoder.info(&output).unwrap();
        assert!(
            (5900..6100).contains(&info.duration_ms),
            "durée {:?}",
            info.duration_ms
        );
        assert_eq!((info.width, info.height), (320, 180));
    }
    #[test]
    fn native_metadata_drives_duration_and_bounded_side() {
        let info = crate::video_loader::abi::Info {
            duration_ms: 4000,
            width: 1920,
            height: 1080,
            audio: 1,
        };
        assert_eq!(conversion_metrics(&info).unwrap(), (4.0, 1080));
        let missing = crate::video_loader::abi::Info {
            duration_ms: 4000,
            width: 1080,
            height: 0,
            audio: 1,
        };
        assert_eq!(conversion_metrics(&missing).unwrap(), (4.0, 720));
        let huge = crate::video_loader::abi::Info {
            duration_ms: 4000,
            width: 20_000,
            height: 9000,
            audio: 0,
        };
        assert_eq!(conversion_metrics(&huge).unwrap(), (4.0, 9000));
        let unknown = crate::video_loader::abi::Info::default();
        assert!(conversion_metrics(&unknown).is_err());
    }
    #[test]
    fn formats_and_urls_preserve_unknowns_and_reject_invalid_addresses() {
        let info = Info {
            title: "Longue vidéo".into(),
            duration: 900.,
            audio_size: 1_500_000,
            options: vec![
                Format {
                    height: 360,
                    size: 1000,
                    codec: "H.264".into(),
                    ext: "mp4".into(),
                },
                Format {
                    height: 720,
                    size: 2000,
                    codec: "VP9".into(),
                    ext: "webm".into(),
                },
                Format {
                    height: 1080,
                    size: 0,
                    codec: "AV1".into(),
                    ext: "mp4".into(),
                },
            ],
        };
        assert_eq!(info.preferred(1500), Some(360));
        assert_eq!(info.preferred(500), Some(1080));
        for value in ["file:///tmp/video", "--exec=touch", "ftp://sion.test/video"] {
            assert!(url(value).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn url_import_downloads_streams_and_joins_them_without_ffmpeg() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("yt-dlp.py");
        std::fs::write(
            &bin,
            include_str!("../../build-scripts/fixtures/chat-video-ytdlp.py"),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/sion-video/tests/fixtures");
        let log = directory.path().join("calls.jsonl");
        std::fs::write(
            bin.with_extension("json"),
            serde_json::json!({
                "video": fixtures.join("fixture-video-h264-short-gop.mp4"),
                "audio": fixtures.join("fixture-audio-aac.m4a"),
                "combined": fixtures.join("fixture-av.mp4"),
                "log": log,
            })
            .to_string(),
        )
        .unwrap();
        let job = MediaJob::reserve("chat-video-test-fit".into()).unwrap();
        let info = probe(&job, "https://sion.test/clip", bin.to_str().unwrap()).unwrap();
        assert_eq!(info.duration, 102.);
        assert_eq!(info.options.last().unwrap().size, 0);
        let step = |url: &str| Step::Download {
            url: url.into(),
            height: 720,
            range: Some((1.5, 4.0)),
            title: "Titre / vidéo".into(),
            duration: 6.,
        };
        let limit = 10 * 1024 * 1024;
        let result = download(
            &job,
            directory.path(),
            "@test:sion.test".into(),
            step("https://sion.test/clip"),
            limit,
            bin.to_str().unwrap(),
            |_, _| {},
        )
        .unwrap();
        let path = result.file.path.clone();
        assert_eq!(path.extension().unwrap(), "mp4");
        assert_eq!(result.file.name, "Titre  vidéo.mp4");
        let module = crate::video_loader::available().expect("module vidéo natif");
        let info = module.info(&path).unwrap();
        assert_eq!(info.audio, 1);
        assert_eq!((info.width, info.height), (320, 180));
        assert!(
            info.duration_ms.abs_diff(2_500) <= 100,
            "durée importée : {} ms",
            info.duration_ms
        );
        drop(result);
        assert!(!path.exists());
        assert!(
            std::fs::read_dir(directory.path().join("drafts"))
                .unwrap()
                .next()
                .is_none()
        );

        // A host with a combined format is downloaded once and needs no join.
        let result = download(
            &job,
            directory.path(),
            "@test:sion.test".into(),
            step("https://sion.test/combined"),
            limit,
            bin.to_str().unwrap(),
            |_, _| {},
        )
        .unwrap();
        let file = result.adopt();
        let info = module.info(&file.path).unwrap();
        assert_eq!(info.audio, 1);
        assert!(info.duration_ms.abs_diff(2_500) <= 100);
        std::fs::remove_file(&file.path).unwrap();

        let calls = std::fs::read_to_string(&log).unwrap();
        let all: Vec<serde_json::Value> = calls
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        // The probe now asks for a compact projection, never a full dump.
        let probes: Vec<&serde_json::Value> = all
            .iter()
            .filter(|call: &&serde_json::Value| {
                call["args"].to_string().contains("--simulate")
            })
            .collect();
        assert_eq!(probes.len(), 1, "sondes : {probes:#?}");
        let probe_args: Vec<&str> = probes[0]["args"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|value| value.as_str())
            .collect();
        assert!(probe_args.contains(&"--print"));
        assert!(
            !probe_args.contains(&"--dump-json"),
            "sonde encore en dump complet : {probe_args:?}"
        );
        let template = probe_args[probe_args
            .iter()
            .position(|arg| *arg == "--print")
            .unwrap()
            + 1];
        assert_eq!(
            template,
            r#"{"title":%(title)j,"duration":%(duration)j,"formats":%(formats.:.{height,vcodec,acodec,ext,filesize,filesize_approx,abr,tbr,vbr,url})j}"#
        );
        assert!(probe_args.contains(&"--output-na-placeholder"));
        assert!(probe_args.contains(&"--ignore-config"));
        for call in &all {
            if std::ptr::eq(&*call as *const _, probes[0] as *const _) {
                continue;
            }
            assert!(
                !call["args"].to_string().contains("--simulate")
                    && !call["args"].to_string().contains("--dump-json"),
                "téléchargement avec des options de sonde : {call:#?}"
            );
        }
        let calls: Vec<&serde_json::Value> = all
            .iter()
            .filter(|call: &&serde_json::Value| {
                !call["args"].to_string().contains("--simulate")
                    && !call["args"].to_string().contains("--dump-json")
            })
            .collect();
        assert_eq!(calls.len(), 3, "appels yt-dlp : {calls:#?}");
        for call in &calls {
            let args: Vec<&str> = call["args"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|value| value.as_str())
                .collect();
            assert!(args.contains(&"--hls-prefer-native"));
            for forbidden in [
                "--download-sections",
                "--force-keyframes-at-cuts",
                "--ffmpeg-location",
                "--merge-output-format",
                "--postprocessor-args",
                "--downloader-args",
                "--cookies-from-browser",
                "--no-cache-dir",
                "--cookies",
            ] {
                assert!(
                    !args.contains(&forbidden),
                    "{forbidden} encore passé : {args:?}"
                );
            }
        }
        assert!(calls[0]["args"].to_string().contains("height<=720"));
        assert!(calls[1]["args"].to_string().contains("ba/b"));
        assert!(calls[2]["args"].to_string().contains("b[height<=720]"));

        let id = "chat-video-test-cancel".to_owned();
        drop(job);
        let job = MediaJob::reserve(id.clone()).unwrap();
        let folder = directory.path().to_path_buf();
        let bin_path = bin.clone();
        let (send, receive) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            download(
                &job,
                &folder,
                "@test:sion.test".into(),
                step("https://sion.test/slow"),
                limit,
                bin_path.to_str().unwrap(),
                move |_, p| {
                    if p == 25 {
                        let _ = send.send(());
                    }
                },
            )
        });
        receive.recv_timeout(Duration::from_secs(5)).unwrap();
        sion_inference::cancel_media(id);
        assert!(worker.join().unwrap().is_err());
        assert!(
            std::fs::read_dir(directory.path().join("drafts"))
                .unwrap()
                .next()
                .is_none()
        );
    }

    #[cfg(unix)]
    #[test]
    fn fetched_source_feeds_the_trimmer_and_is_removed_when_released() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("yt-dlp.py");
        std::fs::write(
            &bin,
            include_str!("../../build-scripts/fixtures/chat-video-ytdlp.py"),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/sion-video/tests/fixtures");
        std::fs::write(
            bin.with_extension("json"),
            serde_json::json!({
                "video": fixtures.join("fixture-video-h264-short-gop.mp4"),
                "audio": fixtures.join("fixture-audio-aac.m4a"),
                "combined": fixtures.join("fixture-av.mp4"),
                "log": directory.path().join("calls.jsonl"),
            })
            .to_string(),
        )
        .unwrap();
        let folder = directory.path().join("cache/imports");
        let temps = std::sync::Arc::new(crate::imports::ImportTemps::new());
        let job = MediaJob::reserve("chat-video-test-fetch".into()).unwrap();
        let source = fetch(
            &job,
            &folder,
            &temps,
            Step::Fetch {
                url: "https://sion.test/clip".into(),
                height: 720,
                browser: None,
            },
            bin.to_str().unwrap(),
            |_, _| {},
        )
        .unwrap();
        // Seule la source assemblée reste, à plat dans le dossier des imports
        // (le dossier de travail, ses flux et ses `.part` sont partis).
        let kept: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(kept, vec![source.path().to_path_buf()]);
        assert_eq!(source.path().extension().unwrap(), "mp4");
        assert!(source.size > 0 && source.duration > 4., "{}", source.duration);
        let module = crate::video_loader::available().expect("module vidéo natif");
        let limit = 10 * 1024 * 1024;
        let finish_with = |range: Option<(f64, f64)>| {
            finish(
                &job,
                directory.path(),
                "@test:sion.test".into(),
                Step::Finish {
                    source: source.path().to_path_buf(),
                    range,
                    title: "Titre".into(),
                },
                limit,
                |_, _| {},
            )
        };
        // Extrait : coupé sur la plage, avec le son, source intacte.
        let excerpt = finish_with(Some((1.5, 4.0))).unwrap().adopt();
        let info = module.info(&excerpt.path).unwrap();
        assert_eq!(info.audio, 1);
        assert!(
            info.duration_ms.abs_diff(2_500) <= 100,
            "extrait : {} ms",
            info.duration_ms
        );
        assert_eq!(excerpt.name, "Titre.mp4");
        assert!(source.path().is_file());
        std::fs::remove_file(&excerpt.path).unwrap();
        // Toute la vidéo : rien n'est coupé.
        let whole = finish_with(None).unwrap().adopt();
        let info = module.info(&whole.path).unwrap();
        assert!(
            (info.duration_ms as f64 / 1000. - source.duration).abs() <= 0.1,
            "vidéo entière : {} ms",
            info.duration_ms
        );
        std::fs::remove_file(&whole.path).unwrap();
        // Une plage hors de la vidéo ou une source étrangère sont refusées.
        assert!(finish_with(Some((2., source.duration + 5.))).is_err());
        let stranger = directory.path().join("stranger.mp4");
        std::fs::copy(source.path(), &stranger).unwrap();
        assert!(
            finish(
                &job,
                directory.path(),
                "@test:sion.test".into(),
                Step::Finish {
                    source: stranger,
                    range: None,
                    title: String::new(),
                },
                limit,
                |_, _| {},
            )
            .is_err()
        );
        assert!(
            std::fs::read_dir(directory.path().join("drafts"))
                .unwrap()
                .next()
                .is_none()
        );
        // Lâcher la source la supprime ; la fermeture n'a plus rien à retirer.
        let path = source.path().to_path_buf();
        drop(source);
        assert!(!path.exists());
        assert_eq!(temps.close(&folder), 0);
    }

    #[cfg(unix)]
    #[test]
    fn silent_url_import_keeps_video_and_skips_the_missing_audio_track() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("yt-dlp.py");
        std::fs::write(
            &bin,
            include_str!("../../build-scripts/fixtures/chat-video-ytdlp.py"),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
        let silent = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/sion-video/tests/fixtures/fixture-video-h264.mp4");
        std::fs::write(
            bin.with_extension("json"),
            serde_json::json!({
                "video": silent,
                "audio": silent,
                "combined": silent,
                "log": directory.path().join("calls.jsonl"),
            })
            .to_string(),
        )
        .unwrap();
        let job = MediaJob::reserve("chat-video-silent-test".into()).unwrap();
        let work = directory.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        // `video.%(ext)s` and `ba/b` both write the same silent video, as on
        // the X post with no audio format anywhere.
        let streams = media_with(
            &job,
            bin.to_str().unwrap(),
            "https://sion.test/silent",
            &work,
            "2G",
            720,
            None,
            None,
        )
        .unwrap();
        assert!(streams.audio.is_none());
        assert_eq!(
            std::fs::read_dir(&work).unwrap().count(),
            1,
            "la copie audio muette doit être supprimée"
        );
        let module = crate::video_loader::available().expect("module vidéo natif");
        let info = module.info(&streams.video).unwrap();
        assert_eq!(info.audio, 0);
        assert_eq!((info.width, info.height), (320, 180));
        // The over-limit AV1 path also accepts a source without audio.
        let limit = 60 * 1024;
        let converted =
            convert(&job, &streams.video, directory.path(), limit, None, |_, _| {}).unwrap();
        let info = module.info(&converted).unwrap();
        assert_eq!(info.audio, 0);
        assert_eq!((info.width, info.height), (320, 180));
        assert!(std::fs::metadata(&converted).unwrap().len() <= limit);
        // Full chat import: remux with `audio: None`, then adopt the draft.
        let result = download(
            &job,
            directory.path(),
            "@test:sion.test".into(),
            Step::Download {
                url: "https://sion.test/silent".into(),
                height: 720,
                range: None,
                title: "Vidéo muette".into(),
                duration: 6.,
            },
            10 * 1024 * 1024,
            bin.to_str().unwrap(),
            |_, _| {},
        )
        .unwrap();
        let file = result.adopt();
        assert_eq!(file.path.extension().unwrap(), "mp4");
        let info = module.info(&file.path).unwrap();
        assert_eq!(info.audio, 0);
        assert_eq!((info.width, info.height), (320, 180));
        assert!(info.duration_ms.abs_diff(6_000) <= 100);
        std::fs::remove_file(&file.path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn compact_probe_tolerates_warnings_null_fields_and_url_fallback() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("yt-dlp.py");
        std::fs::write(
            &bin,
            include_str!("../../build-scripts/fixtures/chat-video-ytdlp.py"),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
        let log = directory.path().join("calls.jsonl");
        std::fs::write(
            bin.with_extension("json"),
            serde_json::json!({
                "video": "/dev/null",
                "audio": "/dev/null",
                "combined": "/dev/null",
                "log": log,
            })
            .to_string(),
        )
        .unwrap();
        let job = MediaJob::reserve("chat-video-projection-test".into()).unwrap();
        // A warning line before the JSON line must not hide the payload.
        let info = probe(&job, "https://sion.test/warn", bin.to_str().unwrap()).unwrap();
        assert_eq!(info.title, "Voyage et lumière — vidéo de contrôle");
        assert_eq!(info.duration, 102.);
        assert_eq!(info.options.last().unwrap().size, 0, "taille inconnue");
        assert_eq!(info.audio_size, 1_500_000);
        // Null duration and null size fields parse as unknown, not as an error.
        let nulled = probe(&job, "https://sion.test/noduration", bin.to_str().unwrap()).unwrap();
        assert_eq!(nulled.duration, 0.);
        assert!(!nulled.options.is_empty());
        // No height at all: one original-quality fallback from a format URL.
        let fallback = probe(&job, "https://sion.test/noheight", bin.to_str().unwrap()).unwrap();
        assert_eq!(fallback.options.len(), 1);
        assert_eq!(fallback.options[0].height, 0);
        assert_eq!(fallback.options[0].codec, "?");
        assert!(fallback.options[0].size > 0);
    }

    #[cfg(unix)]
    #[test]
    fn browser_retry_is_explicit_scoped_and_authenticated_failures_are_redacted() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let bin = directory.path().join("yt-dlp.py");
        std::fs::write(
            &bin,
            include_str!("../../build-scripts/fixtures/chat-video-ytdlp.py"),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
        let fixtures =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/sion-video/tests/fixtures");
        let log = directory.path().join("calls.jsonl");
        std::fs::write(
            bin.with_extension("json"),
            serde_json::json!({
                "video": fixtures.join("fixture-video-h264-short-gop.mp4"),
                "audio": fixtures.join("fixture-audio-aac.m4a"),
                "combined": fixtures.join("fixture-av.mp4"),
                "log": log,
            })
            .to_string(),
        )
        .unwrap();
        let executable = bin.to_str().unwrap();
        let job = MediaJob::reserve("chat-video-browser-retry".into()).unwrap();
        let address = "https://www.instagram.com/reels/SyntheticReel1/";

        // Première sonde toujours anonyme : l'échec est la seule porte vers
        // la relance, et aucune option de cookies n'est alors transmise.
        let error = probe(&job, address, executable).unwrap_err().to_string();
        assert_eq!(
            error.trim_end(),
            "ERROR: [Instagram] SyntheticReel1: This content isn't available to everyone: It can't be seen by certain audiences."
        );
        assert!(
            crate::video_browser::login_required(crate::video_browser::Site::Instagram, &error),
            "erreur Instagram inattendue : {error}"
        );

        let browser =
            BrowserAccess::new(
                crate::video_browser::Site::Instagram,
                crate::ytdlp::Browser::Vivaldi,
                Some("Profil 1"),
            ).unwrap();
        let info = probe_with(&job, address, executable, Some(&browser)).unwrap();
        assert_eq!(info.duration, 102.);

        // Même source refusée hors Instagram, y compris au niveau backend :
        // la validation précède tout sous-processus et ne fuit pas le profil.
        let error = probe_with(
            &job,
            "https://sion.test/clip",
            executable,
            Some(&browser),
        )
        .unwrap_err()
        .to_string();
        assert_eq!(error, t("gpui.invalidVideoUrl"));
        assert!(!error.contains("Profil 1"), "profil fuité : {error}");
        let error = match download(
            &job,
            directory.path(),
            "@test:sion.test".into(),
            Step::DownloadBrowser {
                url: "https://sion.test/clip".into(),
                height: 720,
                range: None,
                title: "Titre / vidéo".into(),
                duration: 6.,
                browser: browser.clone(),
            },
            10 * 1024 * 1024,
            executable,
            |_, _| {},
        ) {
            Ok(_) => panic!("téléchargement hors Instagram accepté"),
            Err(error) => error.to_string(),
        };
        assert_eq!(error, t("gpui.invalidVideoUrl"));

        let result = download(
            &job,
            directory.path(),
            "@test:sion.test".into(),
            Step::DownloadBrowser {
                url: address.into(),
                height: 720,
                range: Some((1.5, 4.0)),
                title: "Titre / vidéo".into(),
                duration: 6.,
                browser: browser.clone(),
            },
            10 * 1024 * 1024,
            executable,
            |_, _| {},
        )
        .unwrap();
        assert_eq!(result.file.path.extension().unwrap(), "mp4");
        drop(result);

        // Un refus d'audience même avec navigateur ne restitue jamais le
        // stderr simulé ; il reste classé comme accès refusé.
        let error = probe_with(
            &job,
            "https://www.instagram.com/reels/denied/",
            executable,
            Some(&browser),
        )
        .unwrap_err()
        .to_string();
        assert_eq!(
            error,
            crate::video_browser::failure_message("ERROR: login required", &browser)
        );
        assert!(!error.contains("SION_COOKIE_SECRET"), "{error}");

        let all: Vec<serde_json::Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        let instagram: Vec<&serde_json::Value> = all
            .iter()
            .filter(|call| {
                call["args"].as_array().is_some_and(|args| {
                    args.iter().any(|arg| {
                        arg.as_str()
                            .is_some_and(|arg| arg.starts_with("https://www.instagram.com/"))
                    })
                })
            })
            .collect();
        assert!(!instagram.is_empty(), "appels Instagram absents : {all:#?}");
        assert!(
            !all.iter().any(|call| {
                call["args"].as_array().is_some_and(|args| {
                    args.iter()
                        .any(|arg| arg.as_str().is_some_and(|arg| arg.contains("sion.test")))
                })
            }),
            "URL hors Instagram transmise malgré le refus backend : {all:#?}"
        );
        for call in &instagram {
            for argument in call["args"].as_array().unwrap() {
                let argument = argument.as_str().unwrap();
                if argument.starts_with("https://") {
                    assert!(
                        !argument.contains('?') && !argument.contains('#'),
                        "URL non canonique : {argument}"
                    );
                    assert!(
                        argument == address
                            || argument == "https://www.instagram.com/reels/denied/",
                        "cible Instagram inattendue : {argument}"
                    );
                }
            }
        }
        let anonymous: Vec<&&serde_json::Value> = instagram
            .iter()
            .filter(|call| {
                !call["args"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|arg| arg == "--cookies-from-browser")
            })
            .collect();
        assert_eq!(anonymous.len(), 1, "sonde anonyme attendue : {instagram:#?}");
        let anonymous_args: Vec<&str> = anonymous[0]["args"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|value| value.as_str())
            .collect();
        assert!(!anonymous_args.contains(&"--no-cache-dir"));
        assert!(!anonymous_args.contains(&"--cookies"));

        let authenticated: Vec<&&serde_json::Value> = instagram
            .iter()
            .filter(|call| {
                call["args"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|arg| arg == "--cookies-from-browser")
            })
            .collect();
        assert_eq!(
            authenticated.len(),
            4,
            "sonde + deux flux + refus : {instagram:#?}"
        );
        for call in authenticated {
            let args: Vec<&str> = call["args"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|value| value.as_str())
                .collect();
            let source = args
                .iter()
                .position(|arg| *arg == "--cookies-from-browser")
                .unwrap();
            assert_eq!(args[source + 1], "vivaldi:Profil 1");
            assert!(args.contains(&"--no-cache-dir"));
            assert!(args.iter().any(|arg| *arg == "--"));
            assert!(
                args.iter().position(|arg| *arg == "--").unwrap() > source,
                "option après -- : {args:?}"
            );
            assert!(!args.contains(&"--cookies"));
            assert!(!args.contains(&"--write-info-json"));
        }
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "réseau réel : URL fournie par SION_GPUI_TEST_YTDLP_URL, aucun identifiant dans le dépôt"]
    fn real_probe_stays_bounded_with_the_compact_projection() {
        let Ok(address) = std::env::var("SION_GPUI_TEST_YTDLP_URL") else {
            return;
        };
        let job = MediaJob::reserve("chat-video-real-projection".into()).unwrap();
        let info = probe(&job, &address, "yt-dlp").unwrap();
        assert!(!info.title.trim().is_empty(), "titre absent");
        assert!(info.duration > 0., "durée absente");
        assert!(info.options.len() >= 2, "formats : {:?}", info.options);
        assert!(
            info.options.iter().any(|format| format.height >= 1080),
            "formats : {:?}",
            info.options
        );
    }

    #[cfg(unix)]
    #[test]
    #[ignore = "réseau réel : YouTube + yt-dlp, à lancer sans ffmpeg"]
    fn real_short_youtube_download_is_joined_and_cut_without_ffmpeg() {
        // Since lot 8 the client has no ffmpeg tool at all: `tools` only knows
        // yt-dlp, and the whole URL path goes through `sion-video`.
        let directory = tempfile::tempdir().unwrap();
        let job = MediaJob::reserve("chat-video-real-network".into()).unwrap();
        let streams = crate::ytdlp::media(
            &job,
            "yt-dlp",
            "https://www.youtube.com/watch?v=jNQXAC9IVRw",
            directory.path(),
            "64M",
            144,
            None,
        )
        .unwrap();
        assert!(
            streams.audio.is_some(),
            "la vidéo CC du lot 0 n'a pas de format combiné"
        );
        let module = crate::video_loader::available().expect("module vidéo natif");
        let target = directory.path().join("clip.mp4");
        let stopped = std::sync::atomic::AtomicBool::new(false);
        module
            .remux(
                &streams.video,
                streams.audio.as_deref(),
                2_000,
                8_000,
                "mp4",
                &target,
                &stopped,
                |_, _| {},
            )
            .unwrap();
        let info = module.info(&target).unwrap();
        assert_eq!(info.audio, 1);
        assert!(info.width > 0);
        assert!(
            info.duration_ms.abs_diff(6_000) <= 100,
            "durée du clip réel : {} ms",
            info.duration_ms
        );
    }

    /// The exact reel reported by the user: Instagram exposes a 1080x1920
    /// VP9 DASH video-only stream and an m4a audio stream, with no duration
    /// metadata. `ytdlp::media` downloads both, and the native module must
    /// copy VP9 into MP4 without an encoder (the lite build has none).
    #[cfg(unix)]
    #[test]
    #[ignore = "réseau réel : Instagram VP9 + yt-dlp, à lancer sans ffmpeg"]
    fn real_instagram_vp9_reel_is_remuxed_without_ffmpeg() {
        use std::ffi::OsString;
        let directory = tempfile::tempdir().unwrap();
        // Narrow PATH to a directory that only exposes yt-dlp: neither ffmpeg
        // nor ffprobe may be reachable while the import runs.
        let ytdlp = std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .map(|entry| entry.join("yt-dlp"))
            .find(|candidate| candidate.is_file())
            .expect("yt-dlp installé pour le test réseau");
        let bin = directory.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        std::os::unix::fs::symlink(&ytdlp, bin.join("yt-dlp")).unwrap();
        let previous = std::env::var_os("PATH");
        // SAFETY: the test binary runs with --test-threads=1 (the project's
        // required mode) and no other thread reads PATH during the import.
        unsafe { std::env::set_var("PATH", &bin) };
        struct Restore(Option<OsString>);
        impl Drop for Restore {
            fn drop(&mut self) {
                // SAFETY: same single-threaded test process.
                unsafe {
                    match &self.0 {
                        Some(path) => std::env::set_var("PATH", path),
                        None => std::env::remove_var("PATH"),
                    }
                }
            }
        }
        let _restore = Restore(previous);
        assert!(!bin.join("ffmpeg").exists() && !bin.join("ffprobe").exists());

        let job = MediaJob::reserve("chat-video-instagram-vp9".into()).unwrap();
        let streams = crate::ytdlp::media(
            &job,
            "yt-dlp",
            "https://www.instagram.com/reel/Df0CSfGAJev/",
            directory.path(),
            "64M",
            1920,
            None,
        )
        .unwrap();
        assert!(
            streams.audio.is_some(),
            "Instagram sert une vidéo VP9 sans audio, puis une piste m4a séparée"
        );
        let module = crate::video_loader::available().expect("module vidéo natif");
        let target = directory.path().join("reel.mp4");
        let stopped = std::sync::atomic::AtomicBool::new(false);
        module
            .remux(
                &streams.video,
                streams.audio.as_deref(),
                0,
                0,
                "mp4",
                &target,
                &stopped,
                |_, _| {},
            )
            .unwrap();
        let info = module.info(&target).unwrap();
        assert_eq!((info.width, info.height), (1080, 1920));
        assert_eq!(info.audio, 1);
        assert!(
            info.duration_ms.abs_diff(63_066) <= 500,
            "durée du reel : {} ms",
            info.duration_ms
        );
        // 20 MiB send limit: convert through lot 5 only when the copy is over.
        let limit = 20 * 1024 * 1024;
        let output = if std::fs::metadata(&target).unwrap().len() > limit {
            convert(&job, &target, directory.path(), limit, None, |_, _| {}).unwrap()
        } else {
            target
        };
        let info = module.info(&output).unwrap();
        assert!(info.width > 0 && info.height > 0);
        assert_eq!(info.audio, 1);
        assert!(std::fs::metadata(&output).unwrap().len() <= limit);
    }

    fn sample(duration: f64, options: &[(u32, u64)]) -> Info {
        Info {
            title: "reel".into(),
            duration,
            options: options
                .iter()
                .map(|&(height, size)| Format {
                    height,
                    codec: "h264".into(),
                    ext: "mp4".into(),
                    size,
                })
                .collect(),
            audio_size: 0,
        }
    }

    #[test]
    fn auto_pick_takes_the_highest_option_that_fits() {
        let info = sample(63., &[(480, 900), (720, 8_000), (1080, 40_000)]);
        assert_eq!(info.auto_pick(20_000), Some(720));
        assert_eq!(info.auto_pick(50_000), Some(1080));
    }

    #[test]
    fn auto_pick_refuses_when_nothing_fits_or_sizes_are_unknown() {
        let info = sample(63., &[(720, 30_000), (1080, 40_000)]);
        assert_eq!(info.auto_pick(10_000), None);
        let unknown = sample(63., &[(720, 0), (1080, 0)]);
        assert_eq!(unknown.auto_pick(10_000_000), None);
    }

    #[test]
    fn auto_pick_skips_longs_videos_even_when_a_format_fits() {
        let info = sample(301., &[(720, 8_000)]);
        assert_eq!(info.auto_pick(20_000), None);
    }

    #[test]
    fn auto_pick_ignores_an_unknown_format_above_a_known_fitting_one() {
        let info = sample(63., &[(720, 8_000), (1080, 0)]);
        assert_eq!(info.auto_pick(20_000), Some(720));
    }
}
