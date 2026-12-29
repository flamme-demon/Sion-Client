use crate::backend::{Backend, Event};
use crate::i18n::t;
use crate::sync_ext::LockExt;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sion_inference::MediaJob;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    time::Duration,
};

/// Duration given to the core for a sound: the **audible** duration of the
/// prepared clip, bounded by the limit of the core (20,000 ms). The Ogg/Opus
/// container exceeds the requested cut by a few milliseconds (pre-skip) and
/// would have an excerpt of exactly 20 s refused; an excerpt that is really
/// longer is still refused.
fn sound_publish_duration(path: &Path) -> Result<i64> {
    let measured = audible_duration_ms(
        path,
        SOUND_MAX_SECONDS as u32 * 1000 + SOUND_DURATION_MARGIN_MS,
    )?;
    anyhow::ensure!(
        measured > 0 && measured <= 20_000,
        t("gpui.ui.the_clip_duration_exceeds_the_limit")
    );
    Ok(measured)
}

/// Decoding margin beyond the limit: the count stops there, a longer clip need
/// not be decoded in full to be refused.
const SOUND_DURATION_MARGIN_MS: u32 = 1_000;

/// **Audible** duration of a sound clip, counted in samples really decoded (48
/// kHz mono, PCM given to the callback: nothing is kept in memory).
///
/// An Ogg/Opus container exceeds by a few milliseconds the duration asked of
/// the encoder (pre-skip and last frame: 20,000 ms requested give ≈ 20,007 ms
/// of container). The 20 s limit is about what the user hears, not about this
/// container: the number of decoded samples decides, and it is also the
/// published duration.
pub fn audible_duration_ms(path: &Path, limit_ms: u32) -> Result<i64> {
    let module =
        crate::video_loader::available().context(t("gpui.ui.native_video_module_required"))?;
    let stopped = AtomicBool::new(false);
    let mut samples: u64 = 0;
    module.decode_audio(path, 0, limit_ms, 1, 48_000, &stopped, |pcm, _| {
        // Mono: one sample per frame.
        samples = samples.saturating_add(pcm.len() as u64);
        true
    })?;
    // 48 samples per millisecond, rounded to the nearest.
    Ok(((samples + 24) / 48) as i64)
}

fn checked_output(
    job: &MediaJob,
    command: &mut std::process::Command,
    timeout: u64,
    limit: usize,
) -> Result<Vec<u8>> {
    let output = job
        .run(command, Duration::from_secs(timeout), limit)
        .map_err(anyhow::Error::msg)?;
    anyhow::ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
            .chars()
            .take(2000)
            .collect::<String>()
    );
    Ok(output.stdout)
}

fn probe(job: &MediaJob, source: &Path) -> Result<Value> {
    job.ensure_active().map_err(anyhow::Error::msg)?;
    let decoder =
        crate::video_loader::available().context(t("gpui.ui.native_video_module_required"))?;
    let info = decoder
        .info(source)
        .context(t("gpui.ui.cannot_play_this_file"))?;
    job.ensure_active().map_err(anyhow::Error::msg)?;
    probe_metadata(source, info)
}

/// Converts the native metadata to the JSON shape the import UI and the
/// publish step already consume: seconds, nullable dimensions.
fn probe_metadata(source: &Path, info: crate::video_loader::abi::Info) -> Result<Value> {
    let seconds = info.duration_ms as f64 / 1000.;
    anyhow::ensure!(
        seconds.is_finite() && seconds > 0.,
        t("gpui.ui.the_duration_of_this_media_is_unavailable")
    );
    Ok(json!({
        "source": source,
        "duration": seconds,
        "width": (info.width > 0).then(|| info.width.min(16384)),
        "height": (info.height > 0).then(|| info.height.min(16384)),
    }))
}

/// Where the user took the media: explicitly one **or** the other, never
/// guessed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceMode {
    #[default]
    File,
    Url,
}

impl SourceMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Url => "url",
        }
    }
}

/// **Displayed** origin of a source, distinct from the technical mode.
///
/// After a download, the technical mode becomes `File` again (a single staged
/// source goes to the backend, never two), but the interface still knows that
/// this file comes from a link and shows its title and its address.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportOrigin {
    #[default]
    None,
    File,
    Link,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportPhase {
    #[default]
    Idle,
    Choosing,
    Analyzing,
    Downloading,
    Cutting,
    Installing,
    Preparing,
    Ready,
    Publishing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportIntent {
    #[default]
    None,
    /// The "Send" click: one preparation at most, then a publication.
    Send,
    /// "Try it here": local preparation then playback, never Matrix.
    Test,
}

/// Intent waiting for a preparation, matched to the job that serves it and to
/// the exact fingerprint of the requested selection. Consumed only once: a
/// result of another job, or for another range/source, never takes it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportPending {
    pub intent: ImportIntent,
    pub job: u64,
    pub fingerprint: String,
}

/// "Download" click without a prior analysis: it only holds for the probe it
/// started (`job`) and for the requested address. Distinct from `ImportPending`
/// (Send/Try): this intent prepares and publishes nothing, it chains a download
/// when the analysis comes back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UrlDownloadIntent {
    pub job: u64,
    pub url: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TimeRange {
    pub start: f64,
    pub end: f64,
}

/// State of an addition to a board, stored in `overlay.data["draft"]`.
///
/// It carries the staged source, the download range (coarse, for the long
/// sources) and the local cut range, the prepared clip and the job in progress.
/// The form only keeps the metadata (name, category, emoji, gain) and the text
/// bounds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportDraft {
    pub mode: SourceMode,
    /// Visible origin: empty, local file or downloaded link. After a download,
    /// `mode` is `File` (technical) but `origin` stays `Link` with
    /// `origin_url`/`origin_title` for the display and the tooltip.
    pub origin: ImportOrigin,
    pub origin_url: Option<String>,
    pub origin_title: Option<String>,
    pub account: String,
    pub board: String,
    pub job: Option<u64>,
    /// Private copy of the chosen source (`cache/imports/source-<uuid>.<ext>`).
    pub source_staged: Option<String>,
    pub source_name: Option<String>,
    pub source_size: u64,
    pub source_mime: String,
    pub url: Option<String>,
    pub title: Option<String>,
    pub duration: Option<f64>,
    /// Is yt-dlp there? `None` until the detection has answered.
    pub installed: Option<bool>,
    /// yt-dlp analysis of the URL: title, duration, video formats and audio
    /// size.
    pub info: Option<crate::chat_video::Info>,
    /// Quality chosen for a meme (height in pixels, 0 = original).
    pub height: Option<u32>,
    /// Download window for a long source; never the cut.
    pub download_range: Option<TimeRange>,
    /// Published window (<= 20 s for a sound, <= 10 s for a meme).
    pub clip_range: Option<TimeRange>,
    pub prepared_key: Option<String>,
    /// Intent of the last click (Send/Try) waiting for the preparation it
    /// started. Never carried over to another selection.
    pub pending: Option<ImportPending>,
    /// "Download" click waiting for its own probe: the download starts when the
    /// analysis comes back, if the address has not changed.
    pub download_intent: Option<UrlDownloadIntent>,
    pub phase: ImportPhase,
    pub progress: Option<u8>,
    /// Cancellable request of the job in progress (`CancelOperation`).
    pub cancel: Option<u64>,
    /// Instagram refused the anonymous probe: the choice of the browser is
    /// shown.
    pub login_required: bool,
    /// Silent refusal of X (post reserved to connected accounts, or without a
    /// video): the panel says so instead of claiming that a sign-in is
    /// required.
    pub login_hidden: bool,
    /// Chosen browser (yt-dlp identifier) and canonical URL for which it was
    /// allowed; `browser_verified` when its probe succeeded. A download only
    /// reuses the browser for this same URL.
    pub browser: Option<String>,
    pub browser_url: Option<String>,
    pub browser_verified: bool,
    pub browser_probe: Option<u64>,
    /// "Other profile" unfolded in the browser panel (folder or path).
    pub browser_advanced: bool,
    /// Allowed profile (validated name or folder): the probe and the downloads
    /// of this URL use exactly this source.
    pub browser_profile: Option<crate::config::Private>,
    /// "Always use this profile for this site" box.
    pub browser_always: bool,
    /// Probe started at once with the "Always" profile of this site.
    pub browser_auto: bool,
    /// yt-dlp out of date (installed, latest) after an ordinary failure.
    pub ytdlp_update: Option<(String, String)>,
    pub freshness_job: Option<u64>,
    /// Probe to run again once the update of yt-dlp has succeeded.
    pub retry_after_install: Option<String>,
}

impl ImportDraft {
    pub fn new(account: impl Into<String>, board: impl Into<String>) -> Self {
        Self {
            account: account.into(),
            board: board.into(),
            ..Default::default()
        }
    }

    pub fn from_value(value: &Value) -> Self {
        serde_json::from_value(value.clone()).unwrap_or_default()
    }

    /// Forgets the Instagram refusal, the allowed browser and the offered
    /// update: they only held for the previous address.
    pub fn clear_link_recovery(&mut self) {
        self.login_required = false;
        self.login_hidden = false;
        self.browser = None;
        self.browser_url = None;
        self.browser_verified = false;
        self.browser_probe = None;
        self.browser_profile = None;
        self.browser_auto = false;
        self.ytdlp_update = None;
        self.freshness_job = None;
        self.retry_after_install = None;
    }

    pub fn value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// Changes the mode and forgets the other source: an import never starts
    /// from two sources, and the interface only shows the chosen field.
    pub fn set_mode(&mut self, mode: SourceMode) {
        self.mode = mode;
        self.clear_source();
        self.clear_origin();
        self.url = None;
        self.title = None;
        self.duration = None;
        self.info = None;
        self.height = None;
        self.download_range = None;
    }

    pub fn clear_origin(&mut self) {
        self.origin = ImportOrigin::None;
        self.origin_url = None;
        self.origin_title = None;
    }

    pub fn clear_source(&mut self) {
        self.source_staged = None;
        self.source_name = None;
        self.source_size = 0;
        self.source_mime.clear();
        self.clear_prepared();
    }

    pub fn clear_prepared(&mut self) {
        self.prepared_key = None;
        self.clip_range = None;
        // An intent without a clip has nothing left to resume: the selection
        // has changed or the preparation was given up. A direct download
        // waiting for its probe falls with it.
        self.pending = None;
        self.download_intent = None;
        self.phase = ImportPhase::Idle;
        self.progress = None;
        self.job = None;
        self.cancel = None;
    }

    /// Consumes the intent if, and only if, it belongs to this probe. The
    /// caller also checks the fingerprint returned by the preparation.
    pub fn take_pending(&mut self, job: u64) -> Option<ImportPending> {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.job == job)
        {
            self.pending.take()
        } else {
            None
        }
    }

    /// Consumes the direct download intent for this probe. A result, even
    /// refused by the 40 MB/range guards, consumes it: a click never gives two
    /// downloads. `url` is the current address of the draft; a changed address
    /// returns nothing.
    pub fn take_download_intent(&mut self, job: u64, url: Option<&str>) -> Option<UrlDownloadIntent> {
        if self
            .download_intent
            .as_ref()
            .is_none_or(|intent| intent.job != job)
        {
            return None;
        }
        let intent = self.download_intent.take()?;
        (Some(intent.url.as_str()) == url).then_some(intent)
    }
}

/// Seconds rounded to the thousandth, like the visible range (`trim_seconds`).
fn fingerprint_seconds(seconds: f64) -> String {
    format!("{:.3}", (seconds * 1000.).round() / 1000.)
}

/// Fingerprint of what makes a clip: type, staged source or URL and range to
/// the thousandth. Two selections with the same fingerprint reuse the same
/// clip; any other difference requires a preparation.
pub fn import_fingerprint(
    meme: bool,
    source_staged: Option<&str>,
    url: Option<&str>,
    range: TimeRange,
) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        if meme { "meme" } else { "sound" },
        source_staged.unwrap_or(""),
        url.unwrap_or(""),
        fingerprint_seconds(range.start),
        fingerprint_seconds(range.end)
    )
}

/// Fingerprint of the `import_fields` echo of the backend, read with the same
/// rule. An echo whose source or range differs is not the requested clip.
pub fn import_fields_fingerprint(meme: bool, fields: &Value) -> Option<String> {
    if fields["meme"].as_bool().unwrap_or(meme) != meme {
        return None;
    }
    let start = parse_seconds(fields["start"].as_str()?)?;
    let end = parse_seconds(fields["end"].as_str()?)?;
    let source = fields["source_staged"].as_str().filter(|path| !path.is_empty());
    let url = fields["url"].as_str().filter(|url| !url.is_empty());
    Some(import_fingerprint(
        meme,
        source,
        url,
        TimeRange { start, end },
    ))
}

pub const SOUND_MIN_SECONDS: f64 = 0.3;
pub const MEME_MIN_SECONDS: f64 = 0.5;
pub const SOUND_MAX_SECONDS: f64 = 20.;
pub const MEME_MAX_SECONDS: f64 = 10.;
pub const SOUND_NAME_LIMIT: usize = 60;
pub const MEME_NAME_LIMIT: usize = 40;
pub const SOUND_KEEP_ORIGINAL_BYTES: u64 = 1024 * 1024;
pub const SOUND_INPUT_MAX_BYTES: u64 = 30 * 1024 * 1024;
/// A downloaded audio track of more than 40 MB is never analysed/decoded (the
/// waveform would take too much RAM). The limit applies to the file really
/// downloaded and to the yt-dlp estimate.
pub const SOUND_URL_MAX_BYTES: u64 = 40 * 1024 * 1024;
/// Beyond five minutes, a download range is required.
pub const URL_RANGE_THRESHOLD_SECONDS: f64 = 5. * 60.;
/// Download guard of the video of a meme, before the local cut.
pub const MEME_URL_MAX_BYTES: u64 = 256 * 1024 * 1024;

pub fn clip_limits(meme: bool) -> (f64, f64) {
    if meme {
        (MEME_MIN_SECONDS, MEME_MAX_SECONDS)
    } else {
        (SOUND_MIN_SECONDS, SOUND_MAX_SECONDS)
    }
}

pub fn name_limit(meme: bool) -> usize {
    if meme {
        MEME_NAME_LIMIT
    } else {
        SOUND_NAME_LIMIT
    }
}

pub(crate) fn parse_seconds(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut total = 0.;
    for (index, part) in parts.iter().enumerate() {
        let value: f64 = part.replace(',', ".").parse().ok()?;
        if !value.is_finite() || value < 0. || (index > 0 && value >= 60.) {
            return None;
        }
        total = total * 60. + value;
    }
    Some(total)
}

/// Validates the **published** window: minimum and maximum of the board, `end >
/// start`, finite values. Does not know the duration of the source (see
/// [`validate_clip_against_source`]).
pub fn clip_range(start: &str, end: &str, meme: bool) -> Result<(f64, f64)> {
    let start = parse_seconds(start).context(t("gpui.ui.invalid_start_enter_seconds_or_mm_ss"))?;
    let end = parse_seconds(end).context(t("gpui.ui.invalid_end_enter_seconds_or_mm_ss"))?;
    let (minimum, maximum) = clip_limits(meme);
    anyhow::ensure!(end > start, t("gpui.importInvalidRange"));
    anyhow::ensure!(
        end - start >= minimum - 1e-9,
        crate::i18n::args(
            "gpui.importClipTooShort",
            &[("seconds", minimum.to_string())]
        )
    );
    anyhow::ensure!(
        end - start <= maximum + 1e-9,
        crate::i18n::args(
            "gpui.clipDurationLimit",
            &[("seconds", maximum.to_string())]
        )
    );
    Ok((start, end))
}

/// The published window must fit in the analysed source.
pub fn validate_clip_against_source(start: f64, end: f64, source_duration: f64) -> Result<()> {
    anyhow::ensure!(
        source_duration.is_finite() && source_duration > 0.,
        t("gpui.ui.the_duration_of_this_media_is_unavailable")
    );
    anyhow::ensure!(
        start < source_duration && end <= source_duration + 0.1,
        t("gpui.importOutsideSource")
    );
    Ok(())
}

/// **Download** window (long source): no clip minimum, no 20 s/10 s limit, only
/// the order and the known duration of the source.
pub fn source_range(start: &str, end: &str, source_duration: f64) -> Result<(f64, f64)> {
    let start = parse_seconds(start).context(t("gpui.ui.invalid_start_enter_seconds_or_mm_ss"))?;
    let end = parse_seconds(end).context(t("gpui.ui.invalid_end_enter_seconds_or_mm_ss"))?;
    anyhow::ensure!(end > start, t("gpui.importInvalidRange"));
    anyhow::ensure!(
        end <= source_duration + 0.1,
        t("gpui.importOutsideSource")
    );
    Ok((start, end))
}

/// The local cut must stay in the announced download range.
pub fn clip_inside_download(start: f64, end: f64, download: TimeRange) -> bool {
    start >= download.start - 1e-6 && end <= download.end + 1e-6
}

/// A source of more than five minutes requires an explicit range, even though
/// the whole media is then downloaded (no `--download-sections`).
pub fn url_needs_range(duration: f64) -> bool {
    duration.is_finite() && duration > URL_RANGE_THRESHOLD_SECONDS
}

/// Download range typed in the link card. `None` when the source is short and
/// both fields are empty; a single bound or an invalid range is refused.
pub fn url_download_range(
    duration: f64,
    start: &str,
    end: &str,
    required: bool,
) -> Result<Option<TimeRange>> {
    if start.trim().is_empty() && end.trim().is_empty() && !required {
        return Ok(None);
    }
    anyhow::ensure!(
        !start.trim().is_empty() && !end.trim().is_empty(),
        t("gpui.importInvalidRange")
    );
    let (start, end) = source_range(start, end, duration)?;
    Ok(Some(TimeRange { start, end }))
}

/// The 40 MB guard applies to the downloaded audio track, not to the chosen
/// local file (separate 30 MB limit, `SOUND_INPUT_MAX_BYTES`).
pub fn url_sound_size_allowed(bytes: u64) -> bool {
    bytes <= SOUND_URL_MAX_BYTES
}

/// Estimated size of a format for the requested window (the whole source is
/// still downloaded; the estimate serves to announce the real cost).
pub fn url_format_size(size: u64, duration: f64, range: Option<TimeRange>) -> u64 {
    match range {
        Some(range) if duration.is_finite() && duration > 0. => {
            let share = ((range.end - range.start) / duration).clamp(0., 1.);
            (size as f64 * share).round() as u64
        }
        _ => size,
    }
}

/// File name of the staged source: cleaned title, kept extension.
pub fn source_file_name(title: &str, extension: &str, meme: bool) -> String {
    let stem: String = title
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\'))
        .take(80)
        .collect();
    let stem = stem.trim();
    let stem = if stem.is_empty() {
        if meme { "video" } else { "audio" }
    } else {
        stem
    };
    format!("{stem}.{extension}")
}

pub fn is_full_window(start: f64, end: f64, source_duration: f64) -> bool {
    start <= 0.05 && (end - source_duration).abs() < 0.05
}

/// A clip that is already complete, short and light keeps its bytes and its
/// original format; only the rest is re-encoded to Opus.
pub fn keep_original(
    full_window: bool,
    clip_seconds: f64,
    source_bytes: u64,
    max_seconds: f64,
    max_bytes: u64,
) -> bool {
    full_window
        && clip_seconds.is_finite()
        && clip_seconds <= max_seconds + 0.05
        && source_bytes <= max_bytes
}

/// Published name: mandatory for a sound as for a meme, never deduced from the
/// file; beyond the limit it is refused rather than silently truncated.
pub fn published_name(meme: bool, raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    anyhow::ensure!(!trimmed.is_empty(), t("gpui.importNameRequired"));
    let limit = name_limit(meme);
    anyhow::ensure!(
        trimmed.chars().count() <= limit,
        crate::i18n::args("gpui.importNameTooLong", &[("limit", limit.to_string())])
    );
    Ok(trimmed.to_owned())
}

pub fn mime_for_extension(extension: &str, meme: bool) -> &'static str {
    match extension.to_ascii_lowercase().as_str() {
        "mp3" => "audio/mpeg",
        "ogg" | "opus" => "audio/ogg",
        "wav" => "audio/wav",
        "m4a" | "aac" => "audio/mp4",
        "flac" => "audio/flac",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" if meme => "video/webm",
        "webm" => "audio/webm",
        _ => "application/octet-stream",
    }
}

pub(crate) fn create_private_folder(folder: &Path) -> Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Step of a board import from a URL. `Detect`/`Install`/`Probe` are the same
/// as in the chat; `Download*` reuses `ytdlp` and the native video module,
/// never a second downloader.
#[derive(Clone, Debug)]
pub enum BoardUrlStep {
    Detect,
    Install,
    /// Is yt-dlp behind the latest version? Does not block the dialog.
    Freshness,
    Probe {
        url: String,
    },
    /// Instagram probe allowed by a click on a browser, like the chat.
    ProbeBrowser {
        url: String,
        browser: crate::video_browser::BrowserAccess,
    },
    DownloadAudio {
        url: String,
        title: String,
        range: Option<TimeRange>,
        browser: Option<crate::video_browser::BrowserAccess>,
    },
    DownloadVideo {
        url: String,
        height: u32,
        range: Option<TimeRange>,
        title: String,
        duration: f64,
        browser: Option<crate::video_browser::BrowserAccess>,
    },
}

/// Downloaded source, still owned by the backend. When the interface does not
/// adopt it (closed window, other URL, other job), the staged file is deleted:
/// no late answer replaces the current draft.
pub struct BoardSource {
    pub staged: PathBuf,
    pub name: String,
    pub title: String,
    /// Original address, kept for the display and the tooltip after the
    /// adoption; the preparation/publication payload carries none.
    pub url: String,
    pub size: u64,
    pub mime: String,
    pub duration: f64,
    keep: bool,
}

impl BoardSource {
    pub fn adopt(mut self) -> Self {
        self.keep = true;
        self
    }
}

impl Drop for BoardSource {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.staged);
        }
    }
}

/// Origin guard of a work file: it owns the path before the write/copy/rename
/// and only gives it to the final owner (`BoardSource` or draft). Any `?` or
/// panic between the two leaves no file, not even a partial copy.
struct OwnedTemp {
    path: PathBuf,
    keep: bool,
}

impl OwnedTemp {
    fn new(path: PathBuf) -> Self {
        Self { path, keep: false }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// Transfers the ownership to the returned file; the guard no longer
    /// deletes.
    fn keep(mut self) -> PathBuf {
        self.keep = true;
        std::mem::take(&mut self.path)
    }
}

impl Drop for OwnedTemp {
    fn drop(&mut self) {
        if !self.keep {
            remove_import_file(&self.path);
        }
    }
}

/// `remove_file` limited to the transient locks of Windows (antivirus,
/// indexer). On Linux, unlinking an open file succeeds and the loop stops at
/// the first attempt. Returns `true` when the path no longer exists.
fn remove_import_file(path: &Path) -> bool {
    for attempt in 0..3 {
        match std::fs::remove_file(path) {
            Ok(()) => return true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            Err(error)
                if error.kind() == std::io::ErrorKind::PermissionDenied && attempt < 2 =>
            {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                log::debug!("import temporaire non supprimé ({path:?}) : {error}");
                return false;
            }
        }
    }
    false
}

/// True only when the absence is **established**: `NotFound`. A permission
/// refusal (or any other error) proves nothing and must never suggest that the
/// path is gone.
fn certainly_absent(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

/// Same rule for a private work folder, with the same confinement: only a
/// folder directly under `cache/imports` can be removed, never the cache itself
/// nor a folder of another instance.
fn remove_import_directory(folder: &Path, path: &Path) -> bool {
    let Ok(folder) = folder.canonicalize() else {
        return false;
    };
    let Ok(path) = path.canonicalize() else {
        return certainly_absent(path);
    };
    if path.parent() != Some(folder.as_path()) {
        log::debug!("dossier de travail hors import refusé : {path:?}");
        return false;
    }
    for attempt in 0..3 {
        match std::fs::remove_dir_all(&path) {
            Ok(()) => return true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            Err(error)
                if error.kind() == std::io::ErrorKind::PermissionDenied && attempt < 2 =>
            {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                log::debug!("dossier de travail non supprimé ({path:?}) : {error}");
                return false;
            }
        }
    }
    false
}

/// Deletes an import temporary **without going through the action queue**:
/// usable during `Drop`, when the backend has already closed its events. Same
/// confinement as `discard_import`: the path must be a file of `cache/imports`
/// (derived thumbnail of the same name included) or a private work folder
/// directly under `cache/imports`. Returns `true` when everything is gone; a
/// failure leaves the ownership to the caller.
pub(crate) fn discard_import_file_sync(folder: &Path, path: &str) -> bool {
    let candidate = Path::new(path);
    if candidate.is_dir() {
        return remove_import_directory(folder, candidate);
    }
    let Ok(path) = local_import_file(folder, path) else {
        // A path already missing is released; a permission refusal or a path
        // outside the folder keeps the responsibility.
        return certainly_absent(candidate);
    };
    let mut removed = true;
    if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
        for extension in ["webp", "jpg"] {
            let thumbnail = path.with_file_name(format!("{stem}_apercu.{extension}"));
            if let Ok(checked) = local_import_file(folder, thumbnail.to_string_lossy().as_ref()) {
                removed &= remove_import_file(&checked);
            }
        }
    }
    removed & remove_import_file(&path)
}

/// Observation point of the preparation tests: allows closing the registry
/// between the real writing of the files and their recording, without depending
/// on time. Compiled only for the tests.
#[cfg(test)]
pub(crate) mod prepare_probe {
    use crate::sync_ext::LockExt;
    use std::path::{Path, PathBuf};
    use std::sync::{mpsc, Mutex, OnceLock};
    use std::time::Duration;

    pub(crate) struct Probe {
        written: mpsc::Sender<PathBuf>,
        release: mpsc::Receiver<()>,
    }

    fn slot() -> &'static Mutex<Option<Probe>> {
        static SLOT: OnceLock<Mutex<Option<Probe>>> = OnceLock::new();
        SLOT.get_or_init(|| Mutex::new(None))
    }

    pub(crate) fn install(written: mpsc::Sender<PathBuf>, release: mpsc::Receiver<()>) {
        *slot().lock_or_recover() = Some(Probe { written, release });
    }

    /// Signals the work folder to the test and waits to be released.
    pub(crate) fn reach(work: &Path) {
        let probe = slot().lock_or_recover().take();
        let Some(probe) = probe else { return };
        let _ = probe.written.send(work.to_path_buf());
        let _ = probe.release.recv_timeout(Duration::from_secs(30));
    }
}

/// Exact paths created by the imports of this instance. `close` deletes them
/// synchronously at exit; a late result recorded after the closing is deleted
/// when it is recorded. No folder scan: only the recorded paths are concerned.
pub(crate) struct ImportTemps {
    closed: AtomicBool,
    paths: std::sync::Mutex<HashSet<PathBuf>>,
}

impl ImportTemps {
    pub(crate) fn new() -> Self {
        Self {
            closed: AtomicBool::new(false),
            paths: std::sync::Mutex::new(HashSet::new()),
        }
    }

    /// Records a file **after** it was written. Returns `false` when the
    /// closing has already begun: the file was deleted, or stays recorded (for
    /// a later closing) when the deletion failed, and the caller must send
    /// nothing to the interface.
    pub(crate) fn register(&self, folder: &Path, path: &Path) -> bool {
        if self.closed.load(Ordering::Acquire) {
            // Delete first: a failure keeps the path recorded for the next
            // closing instead of leaving an orphan file.
            self.discard_owned(folder, path);
            return false;
        }
        self.paths.lock_or_recover().insert(path.to_path_buf());
        if self.closed.load(Ordering::Acquire) {
            // Crossing with `close`: same rule, the deletion decides the
            // responsibility, never the insertion order.
            self.discard_owned(folder, path);
            return false;
        }
        true
    }

    /// The draft deleted the file itself: no longer own it.
    pub(crate) fn forget(&self, path: &Path) {
        self.paths.lock_or_recover().remove(path);
    }

    /// Deletes an owned path and only releases the responsibility when the file
    /// is gone (successful deletion or certain `NotFound`). A failure leaves it
    /// (or puts it back) recorded for the next closing.
    pub(crate) fn discard_owned(&self, folder: &Path, path: &Path) {
        let gone = path
            .to_str()
            .map(|text| discard_import_file_sync(folder, text))
            .unwrap_or(false);
        if gone {
            self.forget(path);
        } else {
            self.paths.lock_or_recover().insert(path.to_path_buf());
        }
    }

    /// Rollback of the targets already promoted: each one follows the ownership
    /// rule of `discard_owned` (a refused deletion stays owned).
    fn rollback_promoted(&self, folder: &Path, promoted: &[PathBuf]) {
        for target in promoted {
            self.discard_owned(folder, target);
        }
    }

    /// True as soon as the closing has begun: a promotion or a late result must
    /// then be given up without an error for the interface.
    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// Closes the registry then deletes all the paths still owned. A path whose
    /// deletion fails stays owned (new attempt at a later `close`) and is not
    /// counted as deleted.
    pub(crate) fn close(&self, folder: &Path) -> usize {
        self.closed.store(true, Ordering::Release);
        let paths: Vec<PathBuf> = {
            let mut owned = self.paths.lock_or_recover();
            owned.drain().collect()
        };
        let mut removed = 0;
        for path in &paths {
            let gone = path
                .to_str()
                .map(|text| discard_import_file_sync(folder, text))
                .unwrap_or(false);
            if gone {
                removed += 1;
            } else {
                self.paths.lock_or_recover().insert(path.clone());
            }
        }
        removed
    }

    /// Moves a file from the private work folder to `cache/imports` **under the
    /// registry lock**: `close` cannot empty the paths between the check of
    /// `closed` and the rename. Returns the final path, now owned, or `None`
    /// when the closing has already begun (the source then stays in the work
    /// folder, owned too).
    pub(crate) fn promote(&self, folder: &Path, path: &Path) -> Option<PathBuf> {
        let name = path.file_name()?;
        let target = folder.join(name);
        let mut owned = self.paths.lock_or_recover();
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        if std::fs::rename(path, &target).is_err() {
            return None;
        }
        owned.insert(target.clone());
        Some(target)
    }
}

pub enum BoardUrlOutcome {
    Ready { installed: bool },
    Freshness(Option<crate::tools::YtdlpUpdate>),
    Info(crate::chat_video::Info),
    Source(BoardSource),
}

/// Copies the chosen source to `cache/imports/source-<uuid>.<ext>` in 0600. The
/// original of the user is never moved nor deleted.
pub fn stage_source(folder: &Path, original: &Path) -> Result<PathBuf> {
    create_private_folder(folder)?;
    let extension = original
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 12
                && extension
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric())
        })
        .unwrap_or_else(|| "bin".into());
    let staged = OwnedTemp::new(folder.join(format!(
        "source-{}.{}",
        uuid::Uuid::new_v4(),
        extension
    )));
    std::fs::copy(original, staged.path())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(error) =
            std::fs::set_permissions(staged.path(), std::fs::Permissions::from_mode(0o600))
        {
            return Err(error.into());
        }
    }
    Ok(staged.keep())
}

/// A work path of the profile: either a prepared clip or a staged source.
/// Refuses any file outside `cache/imports`.
pub fn local_import_file(folder: &Path, path: &str) -> Result<PathBuf> {
    let path = PathBuf::from(path).canonicalize()?;
    anyhow::ensure!(
        path.is_file() && path.parent() == Some(folder.canonicalize()?.as_path()),
        t("gpui.ui.the_clip_does_not_belong_to_this_profile")
    );
    Ok(path)
}

/// Phase and percentage of a linked download.
type UrlProgress = Arc<dyn Fn(&'static str, u64) + Send + Sync>;

/// Downloads the whole audio track (yt-dlp without an ffmpeg option), applies
/// the 40 MB guard to the real file, then cuts the requested range with the
/// native module. No `--download-sections`: the cost is the complete download,
/// never a network section.
#[allow(clippy::too_many_arguments)]
fn download_audio_source(
    job: &MediaJob,
    folder: &Path,
    executable: &str,
    url: &str,
    title: &str,
    range: Option<TimeRange>,
    browser: Option<&crate::video_browser::BrowserAccess>,
    progress: impl Fn(&'static str, u64) + Send + Sync + Clone + 'static,
) -> Result<BoardSource> {
    create_private_folder(folder)?;
    let work = tempfile::Builder::new()
        .prefix("board-url-")
        .tempdir_in(folder)?;
    let send = progress.clone();
    let callback: crate::ytdlp::PercentCallback =
        std::sync::Arc::new(move |percent| send("download", percent));
    progress("download", 0);
    let audio = crate::ytdlp::audio_with(
        job,
        executable,
        url,
        work.path(),
        "40M",
        Some(callback),
        browser,
    )
    .map_err(|error| {
        let text = error.to_string();
        if text.contains("max-filesize") || text.contains("larger than") {
            anyhow::anyhow!(t("gpui.urlSoundTooLarge"))
        } else {
            error
        }
    })?;
    let size = std::fs::metadata(&audio)?.len();
    anyhow::ensure!(url_sound_size_allowed(size), t("gpui.urlSoundTooLarge"));
    let full = probe(job, &audio)?;
    let source_duration = full["duration"].as_f64().unwrap_or_default();
    let cut = range.filter(|range| !is_full_window(range.start, range.end, source_duration));
    let (staged, duration) = match cut {
        Some(range) => {
            let module = crate::video_loader::available()
                .context(t("gpui.ui.native_video_module_required"))?;
            let output = OwnedTemp::new(folder.join(format!(
                "source-{}.ogg",
                uuid::Uuid::new_v4()
            )));
            progress("cut", 0);
            module
                .encode_audio(
                    &audio,
                    output.path(),
                    "opus",
                    64,
                    (range.start * 1000.).round() as u64,
                    ((range.end - range.start) * 1000.).round() as u64,
                    job.cancellation(),
                )
                .context(t("gpui.ui.cannot_decode_this_sound"))?;
            progress("cut", 100);
            let info = probe(job, output.path())?;
            (output.keep(), info["duration"].as_f64().unwrap_or_default())
        }
        None => {
            let staged = stage_source(folder, &audio)?;
            (staged, source_duration)
        }
    };
    let extension = staged
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("ogg")
        .to_ascii_lowercase();
    let metadata = std::fs::metadata(&staged)?;
    Ok(BoardSource {
        name: source_file_name(title, &extension, false),
        title: if title.trim().is_empty() {
            t("extAudio.download").to_owned()
        } else {
            title.trim().to_owned()
        },
        url: url.to_owned(),
        staged,
        size: metadata.len(),
        mime: mime_for_extension(&extension, false).to_owned(),
        duration,
        keep: false,
    })
}

/// Downloads the video of a meme by reusing the orchestration of the chat
/// (`chat_video::download`: yt-dlp formats, assembly and cut by the native
/// module), then moves the source to `cache/imports` for the board.
fn download_video_source(
    job: &MediaJob,
    directory: &Path,
    folder: &Path,
    executable: &str,
    owner: String,
    url: &str,
    height: u32,
    range: Option<TimeRange>,
    title: &str,
    duration: f64,
    browser: Option<crate::video_browser::BrowserAccess>,
    progress: impl Fn(&'static str, u64) + Send + Sync + Clone + 'static,
) -> Result<BoardSource> {
    let step = match browser {
        Some(browser) => crate::chat_video::Step::DownloadBrowser {
            url: url.to_owned(),
            height,
            range: range.map(|range| (range.start, range.end)),
            title: title.to_owned(),
            duration,
            browser,
        },
        None => crate::chat_video::Step::Download {
            url: url.to_owned(),
            height,
            range: range.map(|range| (range.start, range.end)),
            title: title.to_owned(),
            duration,
        },
    };
    let owned = crate::chat_video::download(
        job,
        directory,
        owner,
        step,
        MEME_URL_MAX_BYTES,
        executable,
        progress,
    )?;
    let file = owned.adopt();
    create_private_folder(folder)?;
    adopt_video_source(job, folder, &file, title, url)
}

/// Moves (or copies) the source already downloaded to `cache/imports`, probes
/// it then hands it to `BoardSource`. Both origin guards are armed before the
/// rename/copy: a failed probe, a partial copy or a cancellation leaves neither
/// a `source-*` file nor the source adopted from the chat.
fn adopt_video_source(
    job: &MediaJob,
    folder: &Path,
    file: &crate::composer::DraftFile,
    title: &str,
    url: &str,
) -> Result<BoardSource> {
    let extension = file
        .path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .context(t("gpui.videoNoFile"))?;
    let _source = OwnedTemp::new(file.path.clone());
    let staged = OwnedTemp::new(folder.join(format!(
        "source-{}.{}",
        uuid::Uuid::new_v4(),
        extension
    )));
    if std::fs::rename(&file.path, staged.path()).is_err() {
        std::fs::copy(&file.path, staged.path())?;
    }
    let metadata = std::fs::metadata(staged.path())?;
    let info = probe(job, staged.path())?;
    Ok(BoardSource {
        name: source_file_name(title, &extension, true),
        title: if title.trim().is_empty() {
            t("extVideo.original").to_owned()
        } else {
            title.trim().to_owned()
        },
        url: url.to_owned(),
        staged: staged.keep(),
        size: metadata.len(),
        mime: mime_for_extension(&extension, true).to_owned(),
        duration: info["duration"].as_f64().unwrap_or_default(),
        keep: false,
    })
}

impl Backend {
    /// Closes the registry of the import temporaries: exact paths deleted
    /// synchronously, without an action dispatch. Called by `shutdown`.
    pub(crate) fn close_import_temps(&self) -> usize {
        self.import_temps
            .close(&self.directory.join("cache/imports"))
    }

    /// Probes a copy already recorded. On a failure (probe error or interrupted
    /// probe task), the cleanup follows the ownership rule of the registry,
    /// never the order "forget then delete": the copy is deleted first, outside
    /// the async thread, and the responsibility is only released when it is
    /// really gone. The returned error stays that of the probe.
    async fn probe_registered_staged(
        &self,
        job: MediaJob,
        folder: &Path,
        staged: &Path,
    ) -> Result<Value> {
        let source = staged.to_path_buf();
        let failure = match tokio::task::spawn_blocking(move || probe(&job, &source)).await {
            Ok(Ok(metadata)) => return Ok(metadata),
            Ok(Err(error)) => error,
            Err(error) => error.into(),
        };
        // Delete first: the registry only releases the copy when it is really
        // gone (a refusal leaves it owned for the closing).
        let temps = self.import_temps.clone();
        let folder = folder.to_path_buf();
        let staged = staged.to_path_buf();
        let _ = tokio::task::spawn_blocking(move || temps.discard_owned(&folder, &staged)).await;
        Err(failure)
    }

    pub async fn media_import(
        &self,
        id: u64,
        stage: &str,
        fields: Value,
        board: Option<String>,
    ) -> Result<()> {
        let text = |key: &str| fields[key].as_str().unwrap_or_default().to_owned();
        let job = MediaJob::reserve(format!("gpui-native-{id}")).map_err(anyhow::Error::msg)?;
        let folder = self.directory.join("cache/imports");
        let meme = fields["meme"].as_bool().unwrap_or(false);
        if stage == "choose" {
            let extensions: &[&str] = if meme {
                &["mp4", "webm", "mov", "mkv", "gif", "webp"]
            } else {
                &["mp3", "wav", "ogg", "opus", "m4a", "aac", "flac", "webm"]
            };
            let Some(file) = rfd::AsyncFileDialog::new()
                .set_title(t("gpui.ui.choose_media_to_trim"))
                .add_filter(
                    if meme { "Vidéo" } else { "Audio" },
                    extensions,
                )
                .pick_file()
                .await
            else {
                self.events
                    .send(Event::Completed {
                        id,
                        data: json!({ "import_cancelled": true }),
                    })
                    .await?;
                return Ok(());
            };
            let path = file.path().to_path_buf();
            let name = file.file_name();
            let extension = path
                .extension()
                .and_then(|extension| extension.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            anyhow::ensure!(
                extensions.contains(&extension.as_str()),
                if meme {
                    t("gpui.importNotVideo")
                } else {
                    t("soundboard.errorNotAudio")
                }
            );
            let size = std::fs::metadata(&path)?.len();
            if !meme {
                anyhow::ensure!(size <= SOUND_INPUT_MAX_BYTES, t("gpui.importSourceTooLarge"));
            }
            let staged = stage_source(&folder, &path)?;
            // Closing registry: when the application stops between the copy and
            // the sending, the file is already owned and will be deleted.
            if !self.import_temps.register(&folder, &staged) {
                return Ok(());
            }
            let metadata = self.probe_registered_staged(job, &folder, &staged).await?;
            let mime = mime_for_extension(&extension, meme);
            let mut metadata = metadata;
            metadata["source_staged"] = json!(staged);
            metadata["source_name"] = json!(name);
            metadata["source_size"] = json!(size);
            metadata["source_mime"] = json!(mime);
            self.events
                .send(Event::Completed {
                    id,
                    data: json!({ "import": metadata }),
                })
                .await?;
            return Ok(());
        }
        if stage == "inspect-url" {
            let url = reqwest::Url::parse(&text("url"))?;
            anyhow::ensure!(
                matches!(url.scheme(), "https" | "http"),
                t("gpui.ui.choose_an_http_or_https_address")
            );
            let metadata = tokio::task::spawn_blocking(move || -> Result<Value> {
                let bytes = checked_output(&job, crate::hidden_command("yt-dlp").args(["--no-playlist", "--skip-download", "--dump-single-json", "--no-warnings", "--socket-timeout", "15", "--"]).arg(url.as_str()), 60, 2 * 1024 * 1024).context(t("gpui.ui.yt_dlp_must_be_installed_to_import_from_a_url"))?;
                let data: Value = serde_json::from_slice(&bytes)?;
                Ok(json!({
                    "url": url.as_str(),
                    "title": data["title"],
                    "duration": data["duration"],
                }))
            }).await??;
            self.events
                .send(Event::Completed {
                    id,
                    data: json!({ "import": metadata }),
                })
                .await?;
            return Ok(());
        }
        // Preparation: a single source, chosen by the mode. A file in link mode
        // (or the reverse) is an explicit error, never a silent priority.
        let mode = text("mode");
        let staged = text("source_staged");
        let url = text("url");
        let (mode_file, mode_url) = match mode.as_str() {
            "file" => (!staged.is_empty() && url.is_empty(), false),
            "url" => (false, !url.is_empty() && staged.is_empty()),
            _ => (false, false),
        };
        anyhow::ensure!(mode_file || mode_url, t("gpui.importAmbiguousSource"));
        let (start, end) = clip_range(&text("start"), &text("end"), meme)?;
        let clip_seconds = end - start;
        create_private_folder(&folder)?;
        // Everything `prepare` writes (preparatory download, native `.part`
        // files, clip and thumbnail) lives in a private work folder owned
        // **before the first write**. A closing during the conversion removes
        // it without knowing the names of the outputs.
        let work = tempfile::Builder::new()
            .prefix("prepare-")
            .tempdir_in(&folder)?;
        if !self.import_temps.register(&folder, work.path()) {
            return Ok(());
        }
        let work_path = work.keep();
        let work_worker = work_path.clone();
        let download_start = text("download_start");
        let download_end = text("download_end");
        let folder_worker = folder.clone();
        let fields_worker = fields.clone();
        let outcome = tokio::task::spawn_blocking(move || -> Result<Value> {
            let source = if mode_url {
                let url = reqwest::Url::parse(&url)?;
                anyhow::ensure!(
                    matches!(url.scheme(), "https" | "http"),
                    t("gpui.ui.an_http_or_https_address_is_required")
                );
                let directory = work_worker.join("download");
                std::fs::create_dir_all(&directory)?;
                let module = crate::video_loader::available()
                    .context(t("gpui.ui.native_video_module_required"))?;

                if meme {
                    // yt-dlp only writes the streams; the native module joins
                    // them (no download-side cut, no external program).
                    let streams = crate::ytdlp::media(
                        &job,
                        "yt-dlp",
                        url.as_str(),
                        &directory,
                        "256M",
                        720,
                        None,
                    )?;
                    let source = directory.join("source.mkv");
                    let stopped = std::sync::atomic::AtomicBool::new(false);
                    module
                        .remux(
                            &streams.video,
                            streams.audio.as_deref(),
                            0,
                            0,
                            "mkv",
                            &source,
                            &stopped,
                            |_, _| {},
                        )
                        .context(t("gpui.ui.cannot_play_this_file"))?;
                    source
                } else {
                    // The whole audio track is downloaded; the native encoder
                    // cuts it with the user's clip range below. The coarse
                    // download range is a bound, not a `--download-sections`.
                    crate::ytdlp::audio(
                        &job,
                        "yt-dlp",
                        url.as_str(),
                        &directory,
                        "256M",
                        None,
                    )?
                }
            } else {
                local_import_file(&folder_worker, &staged)?
            };
            let source_info = probe(&job, &source)?;
            let source_duration = source_info["duration"].as_f64().unwrap_or_default();
            validate_clip_against_source(start, end, source_duration)?;
            if !download_start.trim().is_empty() || !download_end.trim().is_empty() {
                anyhow::ensure!(
                    !download_start.trim().is_empty() && !download_end.trim().is_empty(),
                    t("gpui.importInvalidRange")
                );
                let (download_start, download_end) =
                    source_range(&download_start, &download_end, source_duration)?;
                anyhow::ensure!(
                    clip_inside_download(
                        start,
                        end,
                        TimeRange {
                            start: download_start,
                            end: download_end,
                        }
                    ),
                    t("gpui.importClipOutsideDownloadRange")
                );
            }
            let source_bytes = std::fs::metadata(&source)?.len();
            let full_window = is_full_window(start, end, source_duration);
            let kept_original = keep_original(
                full_window,
                clip_seconds,
                source_bytes,
                SOUND_MAX_SECONDS,
                SOUND_KEEP_ORIGINAL_BYTES,
            );
            let sound_extension = source
                .extension()
                .and_then(|extension| extension.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_else(|| "bin".into());
            let sound_output = work_worker.join(format!(
                "{}.{}",
                uuid::Uuid::new_v4(),
                if kept_original {
                    sound_extension.as_str()
                } else {
                    "ogg"
                }
            ));
            let convert = (|| -> Result<Value> {
                if meme {
                    // The module owns the whole meme policy: GIF with binary
                    // alpha, the H.264/MPEG-4 passes, the thumbnail and the
                    // 3 MiB / 480 px / 10 s bounds. No external program and no
                    // process-level preparation is involved any more.
                    let module = crate::video_loader::available()
                        .context(t("gpui.ui.native_video_module_required"))?;
                    let options = json!({
                        "start_ms": (start * 1000.).round() as u64,
                        "duration_ms": (clip_seconds * 1000.).round() as u64,
                        "max_side": crate::video_loader::abi::MEME_MAX_SIDE,
                        "max_bytes": crate::video_loader::abi::MEME_MAX_BYTES,
                        "max_duration_ms": crate::video_loader::abi::MEME_MAX_DURATION_MS,
                    });
                    let prepared = module.meme(
                        &source,
                        &work_worker,
                        &options,
                        job.cancellation(),
                        |_, _| {},
                    )?;
                    let field = |name: &str| prepared[name].clone();
                    let duration = field("duree_ms").as_f64().unwrap_or_default() / 1000.;
                    return Ok(json!({
                        "file": field("video"),
                        "mime": field("mime"),
                        "thumbnail": field("apercu"),
                        "thumbnail_mime": field("apercu_mime"),
                        "width": field("largeur"),
                        "height": field("hauteur"),
                        "duration": duration,
                        "size": field("taille"),
                        "kept_original": false,
                    }));
                }
                let kept_original = keep_original(
                    full_window,
                    clip_seconds,
                    source_bytes,
                    SOUND_MAX_SECONDS,
                    SOUND_KEEP_ORIGINAL_BYTES,
                );
                if kept_original {
                    // The original file is kept when the window covers it
                    // entirely, it lasts <= 20 s and weighs <= 1 MiB.
                    let bytes = std::fs::read(&source)?;
                    crate::config::private_write(&sound_output, &bytes)?;
                    let mut info = probe(&job, &sound_output)?;
                    info["file"] = json!(sound_output);
                    info["mime"] = json!(fields_worker["source_mime"]
                        .as_str()
                        .filter(|mime| !mime.is_empty())
                        .map(str::to_owned)
                        .unwrap_or_else(|| {
                            mime_for_extension(&sound_extension, false).to_owned()
                        }));
                    info["size"] = json!(bytes.len());
                    info["kept_original"] = json!(true);
                    return Ok(info);
                }
                let module = crate::video_loader::available()
                    .context(t("gpui.ui.native_video_module_required"))?;
                module
                    .encode_audio(
                        &source,
                        &sound_output,
                        "opus",
                        64,
                        (start * 1000.).round() as u64,
                        (clip_seconds * 1000.).round() as u64,
                        job.cancellation(),
                    )
                    .context(t("gpui.ui.cannot_decode_this_sound"))?;
                let size = std::fs::metadata(&sound_output)?.len();
                anyhow::ensure!(size <= SOUND_KEEP_ORIGINAL_BYTES, t("gpui.ui.the_clip_is_too_large"));
                let mut info = probe(&job, &sound_output)?;
                info["file"] = json!(sound_output);
                info["mime"] = json!("audio/ogg");
                info["size"] = json!(size);
                info["kept_original"] = json!(false);
                Ok(info)
            })();
            if let Err(error) = &convert {
                // A cancellation or a failure leaves no partial output.
                if !meme {
                    let _ = std::fs::remove_file(&sound_output);
                }
                return Err(anyhow::anyhow!("{error}"));
            }
            #[cfg(test)]
            crate::imports::prepare_probe::reach(&work_worker);
            convert
        })
        .await;
        // The work folder has been owned since before the write: a failure
        // removes it, and when it resists it stays in the registry until the
        // closing (never counted as deleted).
        let discard_work = |this: &Self| {
            if let Some(text) = work_path.to_str()
                && discard_import_file_sync(&folder, text) {
                    this.import_temps.forget(&work_path);
                }
        };
        let mut prepared = match outcome {
            Ok(Ok(value)) => value,
            Ok(Err(error)) => {
                discard_work(self);
                return Err(error);
            }
            Err(error) => {
                discard_work(self);
                return Err(error.into());
            }
        };
        // Promotion under the registry lock: the closing cannot slip between
        // the check of `closed` and the rename. A refusal leaves the outputs in
        // the work folder, already owned.
        let mut promoted: Vec<PathBuf> = Vec::new();
        for key in ["file", "thumbnail"] {
            let Some(source) = prepared[key].as_str().map(PathBuf::from) else {
                continue;
            };
            if !source.exists() {
                continue;
            }
            match self.import_temps.promote(&folder, &source) {
                Some(target) => {
                    prepared[key] = json!(target);
                    promoted.push(target);
                }
                None => {
                    self.import_temps.rollback_promoted(&folder, &promoted);
                    discard_work(self);
                    if self.import_temps.is_closed() {
                        return Ok(());
                    }
                    anyhow::bail!("import output could not be promoted to cache/imports");
                }
            }
        }
        // The work folder only holds the preparatory download and the `.part`
        // files now: it goes at once, otherwise the closing still owns it.
        discard_work(self);
        // The prepared clip and the thumbnail are owned as soon as they are
        // written: a closing during the sending removes them instead of leaving
        // them.
        let mut owned = true;
        for key in ["file", "thumbnail"] {
            if let Some(path) = prepared[key].as_str() {
                owned &= self.import_temps.register(&folder, Path::new(path));
            }
        }
        if !owned {
            return Ok(());
        }
        self.events.send(Event::Completed { id, data: json!({ "import_preview": prepared, "import_fields": fields, "board": board }) }).await?;
        Ok(())
    }

    /// URL orchestration of a board: same steps as the chat to
    /// detect/install/analyse, then a bounded download and a staged source
    /// owned by the backend until the interface adopts it.
    pub(crate) async fn board_url(
        &self,
        id: u64,
        owner: String,
        step: BoardUrlStep,
    ) -> Result<()> {
        let tx = self.events.clone();
        let result: Result<BoardUrlOutcome> = async {
            match step {
                BoardUrlStep::Detect => {
                    let executable = crate::tools::resolve("yt-dlp");
                    let installed = crate::chat_video::detect(executable).await;
                    Ok(BoardUrlOutcome::Ready { installed })
                }
                BoardUrlStep::Install => {
                    let progress_events = tx.clone();
                    crate::tools::install_ytdlp(&self.directory, move |percent| {
                        let _ = progress_events.try_send(Event::BoardUrlProgress {
                            id,
                            phase: "install",
                            percent,
                        });
                    })
                    .await?;
                    Ok(BoardUrlOutcome::Ready { installed: true })
                }
                BoardUrlStep::Freshness => {
                    Ok(BoardUrlOutcome::Freshness(crate::tools::ytdlp_update().await))
                }
                BoardUrlStep::Probe { url } => {
                    let job = MediaJob::reserve(format!("gpui-native-{id}"))
                        .map_err(anyhow::Error::msg)?;
                    let executable = crate::tools::resolve("yt-dlp");
                    let info = tokio::task::spawn_blocking(move || {
                        crate::chat_video::probe(&job, &url, &executable)
                    })
                    .await??;
                    Ok(BoardUrlOutcome::Info(info))
                }
                BoardUrlStep::ProbeBrowser { url, browser } => {
                    let job = MediaJob::reserve(format!("gpui-native-{id}"))
                        .map_err(anyhow::Error::msg)?;
                    let executable = crate::tools::resolve("yt-dlp");
                    let info = tokio::task::spawn_blocking(move || {
                        crate::chat_video::probe_with(&job, &url, &executable, Some(&browser))
                    })
                    .await??;
                    Ok(BoardUrlOutcome::Info(info))
                }
                BoardUrlStep::DownloadAudio {
                    url,
                    title,
                    range,
                    browser,
                } => {
                    let executable = crate::tools::resolve("yt-dlp");
                    self.download_board_source(id, url, move |job, folder, url, progress| {
                        download_audio_source(
                            job,
                            folder,
                            &executable,
                            url,
                            &title,
                            range,
                            browser.as_ref(),
                            move |phase, percent| progress(phase, percent),
                        )
                    })
                    .await
                }
                BoardUrlStep::DownloadVideo {
                    url,
                    height,
                    range,
                    title,
                    duration,
                    browser,
                } => {
                    let directory = self.directory.clone();
                    let executable = crate::tools::resolve("yt-dlp");
                    self.download_board_source(id, url, move |job, folder, url, progress| {
                        download_video_source(
                            job,
                            &directory,
                            folder,
                            &executable,
                            owner,
                            url,
                            height,
                            range,
                            &title,
                            duration,
                            browser,
                            move |phase, percent| progress(phase, percent),
                        )
                    })
                    .await
                }
            }
        }
        .await;
        self.events
            .send(Event::BoardUrl {
                id,
                result: result.map_err(|error| error.to_string()),
            })
            .await?;
        Ok(())
    }

    /// Fetches a linked sound or video into the import folder, away from the
    /// asynchronous threads, and records it so that closing Sion removes it.
    async fn download_board_source(
        &self,
        id: u64,
        url: String,
        download: impl FnOnce(&MediaJob, &Path, &str, UrlProgress) -> Result<BoardSource> + Send + 'static,
    ) -> Result<BoardUrlOutcome> {
        anyhow::ensure!(
            reqwest::Url::parse(&url).is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https")),
            t("gpui.ui.an_http_or_https_address_is_required")
        );
        let job = MediaJob::reserve(format!("gpui-native-{id}")).map_err(anyhow::Error::msg)?;
        let folder = self.directory.join("cache/imports");
        let events = self.events.clone();
        let temps = self.import_temps.clone();
        let source = tokio::task::spawn_blocking(move || {
            let progress = move |phase, percent| {
                let _ = events.try_send(Event::BoardUrlProgress { id, phase, percent });
            };
            let source = download(&job, &folder, &url, Arc::new(progress))?;
            if !temps.register(&folder, &source.staged) {
                anyhow::bail!("import interrupted by application shutdown");
            }
            Ok(source)
        })
        .await??;
        Ok(BoardUrlOutcome::Source(source))
    }

    pub(super) fn import_path(&self, path: &str) -> Result<PathBuf> {
        local_import_file(&self.directory.join("cache/imports"), path)
    }
    pub async fn discard_import(&self, path: &Path) {
        let Some(text) = path.to_str().map(str::to_owned) else {
            return;
        };
        let Ok(path) = self.import_path(&text) else {
            return;
        };
        // Delete first, only forget when the path no longer exists: a failure
        // (Windows lock, antivirus) keeps the ownership for the closing instead
        // of losing it on an unfinished deletion.
        let folder = self.directory.join("cache/imports");
        let removed = {
            let folder = folder.clone();
            let text = text.clone();
            tokio::task::spawn_blocking(move || discard_import_file_sync(&folder, &text))
                .await
                .unwrap_or(false)
        };
        if removed {
            // Both forms of the path: the registry stores the built path and
            // `import_path` the canonical one.
            self.import_temps.forget(Path::new(&text));
            self.import_temps.forget(&path);
        }
    }

    pub async fn publish_import(&self, fields: Value) -> Result<Value> {
        let path = self.import_path(
            fields["file"]
                .as_str()
                .context(t("gpui.ui.no_clip_prepared"))?,
        )?;
        let meme = fields["meme"].as_bool().unwrap_or(false);
        let name = published_name(meme, fields["name"].as_str().unwrap_or_default())?;
        let category = fields["category"].as_str().unwrap_or("Autre");
        let board = fields["board"].as_str().filter(|value| !value.is_empty());
        anyhow::ensure!(
            tokio::fs::metadata(&path).await?.len()
                <= if meme {
                    crate::video_loader::abi::MEME_MAX_BYTES
                } else {
                    SOUND_KEEP_ORIGINAL_BYTES
                },
            t("gpui.ui.the_clip_is_too_large")
        );
        let bytes = tokio::fs::read(&path).await?;
        let job =
            MediaJob::reserve(uuid::Uuid::new_v4().to_string()).map_err(anyhow::Error::msg)?;
        let check = path.clone();
        let info = tokio::task::spawn_blocking(move || probe(&job, &check)).await??;
        let duration = if meme {
            let duration = (info["duration"].as_f64().unwrap_or_default() * 1000.) as i64;
            anyhow::ensure!(
                duration > 0 && duration <= 10_100,
                t("gpui.ui.the_clip_duration_exceeds_the_limit")
            );
            duration
        } else {
            // The sound is judged on its audible duration: the container
            // exceeds the requested cut by a few milliseconds and would have
            // the core refuse an excerpt of exactly 20 s (`> 20,000`).
            let check = path.clone();
            tokio::task::spawn_blocking(move || sound_publish_duration(&check)).await??
        };
        let gain = fields["gain"].as_str().unwrap_or("1").parse::<f32>()?;
        anyhow::ensure!(
            gain.is_finite() && (0. ..=3.).contains(&gain),
            t("gpui.importInvalidVolume")
        );
        let emoji = fields["emoji"].as_str().filter(|s| !s.trim().is_empty());
        let mime = fields["mime"]
            .as_str()
            .filter(|mime| !mime.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                mime_for_extension(
                    path.extension()
                        .and_then(|extension| extension.to_str())
                        .unwrap_or_default(),
                    meme,
                )
                .to_owned()
            });
        if meme {
            let thumbnail = match (
                fields["thumbnail"].as_str(),
                fields["thumbnail_mime"].as_str(),
            ) {
                (Some(path), Some(mime)) => {
                    let thumbnail = self.import_path(path)?;
                    anyhow::ensure!(
                        tokio::fs::metadata(&thumbnail).await?.len() <= 3 * 1024 * 1024,
                        t("gpui.ui.the_clip_is_too_large")
                    );
                    Some((tokio::fs::read(thumbnail).await?, mime.to_owned()))
                }
                _ => None,
            };
            self.core
                .envoyer_meme_dans(
                    board,
                    bytes,
                    &mime,
                    info["width"].as_i64().unwrap_or_default(),
                    info["height"].as_i64().unwrap_or_default(),
                    duration,
                    thumbnail,
                    &name,
                    emoji,
                    Some(category),
                )
                .await?;
        } else {
            let extension = path
                .extension()
                .and_then(|extension| extension.to_str())
                .unwrap_or("ogg");
            let file_name = fields["source_name"]
                .as_str()
                .and_then(|name| Path::new(name).file_stem())
                .map(|stem| format!("{}.{extension}", stem.to_string_lossy()))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| format!("extrait.{extension}"));
            self.core
                .ajouter_son_dans(
                    board,
                    bytes,
                    &file_name,
                    &mime,
                    Some(duration),
                    &name,
                    category,
                    emoji,
                    gain as f64,
                    None,
                    None,
                )
                .await?;
        }
        self.discard_import(&path).await;
        if let Some(staged) = fields["source_staged"].as_str() {
            self.discard_import(Path::new(staged)).await;
        }
        // The Matrix publication succeeded: a failed refresh must not bring the
        // error back on a file already deleted.
        if let Err(error) = self.load_boards(board.map(str::to_owned)).await {
            log::warn!("[Sion][boards] rafraîchissement après publication : {error}");
        }
        Ok(json!({
            "import_published": true,
            "board": board,
            "meme": meme,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One second of silence.
    fn sample_wav() -> Vec<u8> {
        crate::test_support::wav(48_000, 1, 1., |_, _| 0.)
    }

    #[test]
    fn clip_ranges_respect_each_board_minimum_and_maximum() {
        assert_eq!(clip_range("0", "0.3", false).unwrap(), (0., 0.3));
        assert_eq!(clip_range("1", "21", false).unwrap(), (1., 21.));
        assert_eq!(clip_range("0", "0.5", true).unwrap(), (0., 0.5));
        assert_eq!(clip_range("0", "10", true).unwrap(), (0., 10.));
        for (start, end, meme) in [
            ("0", "0.29", false),
            ("0", "0.49", true),
            ("0", "20.01", false),
            ("0", "10.01", true),
            ("5", "5", false),
            ("5", "4.9", false),
            ("NaN", "1", false),
            ("0", "inf", true),
        ] {
            assert!(
                clip_range(start, end, meme).is_err(),
                "{start}..{end} (mème: {meme}) aurait dû être refusé"
            );
        }
        assert!(validate_clip_against_source(0., 2., 2.05).is_ok());
        assert!(validate_clip_against_source(2.1, 4., 2.).is_err());
        assert!(validate_clip_against_source(0., 2., 0.).is_err());
    }

    #[test]
    fn the_download_range_is_not_the_clip_range() {
        // A download range may cover an hour, the cut may not.
        assert_eq!(source_range("0", "1:00:00", 3600.).unwrap(), (0., 3600.));
        assert!(source_range("30:00", "20:00", 3600.).is_err());
        assert!(source_range("0", "1:00:01", 3600.).is_err());
        assert!(clip_range("0", "3600", false).is_err());
        let coarse = TimeRange {
            start: 600.,
            end: 900.,
        };
        assert!(clip_inside_download(610., 630., coarse));
        assert!(!clip_inside_download(590., 620., coarse));
    }

    #[test]
    fn the_url_range_is_required_past_five_minutes_and_bounded_by_the_source() {
        assert!(!url_needs_range(300.));
        assert!(url_needs_range(300.1));
        assert!(!url_needs_range(f64::NAN));
        assert_eq!(url_download_range(300., "", "", false).unwrap(), None);
        assert!(url_download_range(900., "", "", true).is_err());
        assert!(url_download_range(900., "0", "", true).is_err());
        assert_eq!(
            url_download_range(900., "10:00", "10:20", true)
                .unwrap()
                .unwrap(),
            TimeRange {
                start: 600.,
                end: 620.
            }
        );
        assert!(url_download_range(900., "0", "16:00", true).is_err());
        // A short source has no mandatory range, but a typed one is still
        // validated against its duration.
        assert_eq!(url_download_range(100., "", "", false).unwrap(), None);
        assert!(url_download_range(100., "0", "101", false).is_err());
    }

    #[test]
    fn the_sound_guard_is_forty_megabytes_on_the_downloaded_track() {
        assert!(url_sound_size_allowed(SOUND_URL_MAX_BYTES));
        assert!(!url_sound_size_allowed(SOUND_URL_MAX_BYTES + 1));
        // The local limit stays that of the chosen file, 30 MB.
        assert_ne!(SOUND_URL_MAX_BYTES, SOUND_INPUT_MAX_BYTES);
        assert_eq!(SOUND_INPUT_MAX_BYTES, 30 * 1024 * 1024);
    }

    #[test]
    fn the_format_estimate_follows_the_download_range_and_names_stay_safe() {
        assert_eq!(
            url_format_size(1000, 100., Some(TimeRange { start: 10., end: 20. })),
            100
        );
        assert_eq!(url_format_size(1000, 0., Some(TimeRange { start: 0., end: 1. })), 1000);
        assert_eq!(url_format_size(1000, 100., None), 1000);
        assert_eq!(source_file_name("Titre / vidéo", "mp4", true), "Titre  vidéo.mp4");
        assert_eq!(source_file_name("   ", "ogg", false), "audio.ogg");
    }

    /// A sound the native conversion can really work on.
    fn tone_wav(seconds: f64) -> Vec<u8> {
        use crate::test_support::{tone, wav};
        wav(48_000, 1, seconds.max(0.1), |time, _| tone(330., 0.45, time))
    }

    /// Real conversion, then the exact value that `publish_import` gives to the
    /// core (`ajouter_son_dans`) for a sound.
    #[test]
    fn a_twenty_second_sound_is_published_with_its_audible_duration() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source.wav");
        std::fs::write(&source, tone_wav(30.)).unwrap();
        let module = crate::video_loader::available().expect("module natif");
        let stopped = AtomicBool::new(false);
        let cut = |name: &str, start_ms: u64, duration_ms: u64| {
            let clip = directory.path().join(name);
            module
                .encode_audio(&source, &clip, "opus", 64, start_ms, duration_ms, &stopped)
                .unwrap();
            clip
        };
        let exact = cut("exact.ogg", 0, 20_000);
        let container = module.info(&exact).unwrap().duration_ms as i64;
        // The container exceeds the requested cut (Opus pre-skip): giving this
        // value to the core would be refused, since it rejects anything >
        // 20,000 ms.
        assert!(
            (20_000..20_100).contains(&container),
            "enveloppe du conteneur : {container} ms"
        );
        let published =
            sound_publish_duration(&exact).expect("un extrait de 20,000 s pile est publiable");
        assert!(published <= 20_000, "durée transmise : {published} ms");
        assert!(published >= 19_990, "durée audible perdue : {published} ms");
        // Moved source: same 20 s cut, same limit.
        let moved = cut("moved.ogg", 2_500, 20_000);
        let published = sound_publish_duration(&moved).expect("extrait déplacé de 20 s");
        assert!(
            (19_990..=20_000).contains(&published),
            "déplacé : {published} ms"
        );
        // A sound that is really longer is still refused.
        let longer = cut("longer.ogg", 0, 21_000);
        assert!(
            sound_publish_duration(&longer).is_err(),
            "21 s acceptées par la limite"
        );
        // Short: the measure follows the cut, not a constant.
        let short = cut("short.ogg", 5_000, 3_000);
        let published = sound_publish_duration(&short).unwrap();
        assert!((2_990..=3_010).contains(&published), "court : {published} ms");
    }

    #[test]
    fn keep_original_only_for_a_complete_small_short_clip() {
        assert!(keep_original(
            true,
            20.,
            SOUND_KEEP_ORIGINAL_BYTES,
            SOUND_MAX_SECONDS,
            SOUND_KEEP_ORIGINAL_BYTES
        ));
        assert!(!keep_original(
            false,
            20.,
            SOUND_KEEP_ORIGINAL_BYTES,
            SOUND_MAX_SECONDS,
            SOUND_KEEP_ORIGINAL_BYTES
        ));
        assert!(!keep_original(
            true,
            20.06,
            SOUND_KEEP_ORIGINAL_BYTES,
            SOUND_MAX_SECONDS,
            SOUND_KEEP_ORIGINAL_BYTES
        ));
        assert!(!keep_original(
            true,
            20.,
            SOUND_KEEP_ORIGINAL_BYTES + 1,
            SOUND_MAX_SECONDS,
            SOUND_KEEP_ORIGINAL_BYTES
        ));
        assert!(is_full_window(0., 20., 20.));
        assert!(!is_full_window(0.1, 20., 20.));
        assert!(!is_full_window(0., 19.8, 20.));
    }

    #[test]
    fn names_are_required_and_bounded_per_board() {
        assert!(published_name(true, "").is_err());
        assert!(published_name(true, "  ").is_err());
        assert!(published_name(false, "   ").is_err());
        assert_eq!(published_name(false, "  Air horn  ").unwrap(), "Air horn");
        assert!(published_name(false, &"a".repeat(60)).is_ok());
        assert!(published_name(false, &"a".repeat(61)).is_err());
        assert!(published_name(true, &"a".repeat(40)).is_ok());
        assert!(published_name(true, &"a".repeat(41)).is_err());
    }

    #[test]
    fn native_metadata_is_reported_in_seconds_with_unknown_dimensions_left_null() {
        let info = crate::video_loader::abi::Info {
            duration_ms: 2500,
            width: 640,
            height: 0,
            audio: 1,
        };
        let value = probe_metadata(Path::new("clip.ogg"), info).unwrap();
        assert_eq!(value["duration"], 2.5);
        assert_eq!(value["width"], 640);
        assert!(value["height"].is_null());
        let still = crate::video_loader::abi::Info {
            duration_ms: 20_000,
            width: 20_000,
            height: 5000,
            audio: 0,
        };
        let value = probe_metadata(Path::new("clip.mp4"), still).unwrap();
        assert_eq!(
            (value["width"].as_u64(), value["height"].as_u64()),
            (Some(16384), Some(5000))
        );
        let unknown = crate::video_loader::abi::Info::default();
        assert!(probe_metadata(Path::new("clip.bin"), unknown).is_err());
    }

    #[test]
    fn staged_source_is_a_private_copy_and_the_original_is_kept() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("prise.wav");
        let bytes = b"RIFF-faux-audio".to_vec();
        std::fs::write(&original, &bytes).unwrap();
        let folder = directory.path().join("cache/imports");
        let staged = stage_source(&folder, &original).unwrap();
        assert_ne!(staged, original);
        assert_eq!(std::fs::read(&staged).unwrap(), bytes);
        assert_eq!(std::fs::read(&original).unwrap(), bytes);
        assert!(staged.file_name().unwrap().to_string_lossy().starts_with("source-"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&staged).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert!(local_import_file(&folder, staged.to_str().unwrap()).is_ok());
        assert!(local_import_file(&folder, original.to_str().unwrap()).is_err());
        std::fs::remove_file(&staged).unwrap();
        assert!(original.exists(), "supprimer la copie ne touche jamais l'original");
    }

    #[cfg(unix)]
    #[test]
    fn url_sound_import_downloads_then_cuts_with_the_native_encoder() {
        let directory = tempfile::tempdir().unwrap();
        use crate::test_support::{fake_downloader, video_fixture};
        let (bin, log) = fake_downloader(
            directory.path(),
            json!({
                "video": video_fixture("fixture-video-h264-short-gop.mp4"),
                "audio": video_fixture("fixture-audio-aac.m4a"),
            }),
        );
        crate::tools::set("yt-dlp", bin.to_string_lossy().into_owned());
        let (backend, events) = crate::test_support::backend(directory.path());
        // `with_vault` configures the tool paths from the preferences.
        crate::tools::set("yt-dlp", bin.to_string_lossy().into_owned());
        backend.runtime.block_on(async {
            backend
                .media_import(
                    52,
                    "prepare",
                    json!({
                        "mode": "url",
                        "url": "https://sion.test/clip",
                        "source_staged": "",
                        "start": "0.5",
                        "end": "2.5",
                        "name": "Son URL",
                        "meme": false,
                    }),
                    None,
                )
                .await
                .unwrap();
            let data = loop {
                if let Event::Completed { id: 52, data } = events.recv().await.unwrap() {
                    break data;
                }
            };
            let path = PathBuf::from(data["import_preview"]["file"].as_str().unwrap());
            assert_eq!(path.extension().unwrap(), "ogg");
            assert_eq!(data["import_preview"]["mime"], "audio/ogg");
            let duration = data["import_preview"]["duration"].as_f64().unwrap();
            assert!(
                (2.0..2.2).contains(&duration),
                "durée importée : {duration}"
            );
        });
        let calls = std::fs::read_to_string(&log).unwrap();
        assert_eq!(calls.lines().count(), 1, "appels yt-dlp : {calls}");
        for forbidden in [
            "--download-sections",
            "--force-keyframes-at-cuts",
            "--ffmpeg-location",
            "--merge-output-format",
            "--postprocessor-args",
            "--downloader-args",
        ] {
            assert!(
                !calls.contains(forbidden),
                "{forbidden} encore passé : {calls}"
            );
        }
        assert!(calls.contains("ba/b") && calls.contains("--hls-prefer-native"));
    }

    #[cfg(unix)]
    #[test]
    fn board_url_audio_reuses_the_chat_probe_and_downloads_then_cuts() {
        let directory = tempfile::tempdir().unwrap();
        use crate::test_support::{fake_downloader, video_fixture};
        let media = Path::new(env!("CARGO_MANIFEST_DIR")).join("../build-scripts/fixtures/media");
        let (bin, log) = fake_downloader(
            directory.path(),
            json!({
                "video": video_fixture("fixture-video-h264-short-gop.mp4"),
                "combined": video_fixture("fixture-av.mp4"),
                "audio": media.join("tone-4s.m4a"),
                "long_audio": media.join("tone-40s.m4a"),
            }),
        );
        let (backend, events) = crate::test_support::backend(directory.path());
        crate::tools::set("yt-dlp", bin.to_string_lossy().into_owned());
        async fn next_url(
            events: &async_channel::Receiver<Event>,
        ) -> Result<BoardUrlOutcome, String> {
            loop {
                if let Event::BoardUrl { result, .. } = events.recv().await.unwrap() {
                    break result;
                }
            }
        }
        backend.runtime.block_on(async {
            backend
                .board_url(60, "@test:sion.test".into(), BoardUrlStep::Detect)
                .await
                .unwrap();
            let result = next_url(&events).await;
            assert!(matches!(result, Ok(BoardUrlOutcome::Ready { installed: true })));

            backend
                .board_url(
                    61,
                    "@test:sion.test".into(),
                    BoardUrlStep::Probe {
                        url: "https://sion.test/long".into(),
                    },
                )
                .await
                .unwrap();
            let info = match next_url(&events).await.unwrap() {
                BoardUrlOutcome::Info(info) => info,
                _ => panic!("analyse attendue"),
            };
            assert_eq!(info.duration, 400.);
            assert_eq!(info.audio_size, 1_500_000);
            assert!(url_needs_range(info.duration));

            backend
                .board_url(
                    62,
                    "@test:sion.test".into(),
                    BoardUrlStep::DownloadAudio {
                        url: "https://sion.test/long".into(),
                        title: info.title.clone(),
                        range: Some(TimeRange {
                            start: 10.,
                            end: 12.,
                        }),
                        browser: None,
                    },
                )
                .await
                .unwrap();
            let source = match next_url(&events).await.unwrap() {
                BoardUrlOutcome::Source(source) => source,
                _ => panic!("source attendue"),
            };
            let staged = source.staged.clone();
            assert_eq!(staged.extension().unwrap(), "ogg");
            assert!(staged.exists());
            assert!(source.size > 0);
            assert!((1.8..2.3).contains(&source.duration), "{}", source.duration);
            assert_eq!(source.mime, "audio/ogg");
            assert!(source.name.ends_with(".ogg"));
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    std::fs::metadata(&staged).unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
            // Answer not adopted (closed window, other job): the staged file
            // disappears, no stale source is left.
            drop(source);
            assert!(!staged.exists(), "une source non adoptée doit être supprimée");

            backend
                .board_url(
                    63,
                    "@test:sion.test".into(),
                    BoardUrlStep::DownloadAudio {
                        url: "https://sion.test/clip".into(),
                        title: "Extrait court".into(),
                        range: None,
                        browser: None,
                    },
                )
                .await
                .unwrap();
            let source = match next_url(&events).await.unwrap() {
                BoardUrlOutcome::Source(source) => source,
                _ => panic!("source attendue"),
            };
            let source = source.adopt();
            assert!(source.staged.exists());
            assert_eq!(source.staged.extension().unwrap(), "m4a");
            assert!((3.8..4.3).contains(&source.duration), "{}", source.duration);
            assert_eq!(source.name, "Extrait court.m4a");
            let kept = source.staged.clone();
            drop(source);
            assert!(kept.exists(), "une source adoptée survit au résultat");
        });
        let calls = std::fs::read_to_string(&log).unwrap();
        assert!(calls.contains("ba/b"));
        assert!(calls.contains("40M"), "garde 40 Mo absente : {calls}");
        for forbidden in [
            "--download-sections",
            "--force-keyframes-at-cuts",
            "--ffmpeg-location",
            "--postprocessor-args",
            "--downloader-args",
        ] {
            assert!(
                !calls.contains(forbidden),
                "{forbidden} encore passé : {calls}"
            );
        }
    }

    #[test]
    fn converts_an_excerpt_without_changing_the_original() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original.wav");
        let bytes = sample_wav();
        std::fs::write(&original, &bytes).unwrap();
        let (backend, events) = crate::test_support::backend(directory.path());
        backend.runtime.block_on(async {
            let staged = stage_source(&backend.directory.join("cache/imports"), &original).unwrap();
            backend.media_import(51, "prepare", json!({ "mode": "file", "source_staged": staged, "url": "", "start": "0.1", "end": "0.6", "name": "Extrait test", "meme": false }), None).await.unwrap();
            let data = loop { if let Event::Completed { id: 51, data } = events.recv().await.unwrap() { break data } };
            let path = PathBuf::from(data["import_preview"]["file"].as_str().unwrap());
            assert_eq!(path.extension().unwrap(), "ogg");
            assert_eq!(data["import_preview"]["kept_original"], false);
            let duration = data["import_preview"]["duration"].as_f64().unwrap();
            assert!((0.45..0.7).contains(&duration), "durée convertie : {duration}");
            assert_eq!(std::fs::read(&original).unwrap(), bytes);
            assert!(staged.exists(), "la source stagée reste disponible pour réessayer");
            #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; assert_eq!(std::fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600); }
            backend.discard_import(&staged).await;
            assert!(!staged.exists(), "l'annulation supprime la copie stagée");
            assert_eq!(std::fs::read(&original).unwrap(), bytes, "l'original reste intact après nettoyage");
        });
    }

    /// An origin guard "owns" the file until the final owner adopts it: any
    /// failure between the creation and the transfer must leave no file, an
    /// adoption must keep it.
    #[test]
    fn a_provenance_guard_removes_until_the_owner_adopts() {
        let directory = tempfile::tempdir().unwrap();
        let rejected = directory.path().join("source-rejetee.bin");
        std::fs::write(&rejected, b"x").unwrap();
        {
            let _guard = OwnedTemp::new(rejected.clone());
            assert!(rejected.exists());
        }
        assert!(!rejected.exists(), "un échec laisse le fichier au garde");

        let adopted = directory.path().join("source-adoptee.bin");
        std::fs::write(&adopted, b"y").unwrap();
        let guard = OwnedTemp::new(adopted.clone());
        let path = guard.keep();
        assert_eq!(path, adopted);
        assert!(path.exists(), "le propriétaire final garde le fichier");
    }

    /// The source adopted from the chat is renamed/copied then probed. A failed
    /// probe must leave neither a staged `source-*` nor a partial file.
    #[test]
    fn a_failed_video_probe_leaves_no_staged_source() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let adopted = directory.path().join("adopte.mp4");
        std::fs::write(&adopted, b"pas une video").unwrap();
        let file =
            crate::composer::DraftFile::placeholder("@test:sion.test".into(), adopted.clone());
        let job = MediaJob::reserve("test-p2-probe".into()).unwrap();
        let result = adopt_video_source(&job, &folder, &file, "Essai", "https://sion.test/essai");
        assert!(result.is_err(), "la sonde doit refuser un faux MP4");
        let leftovers: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert!(leftovers.is_empty(), "fichiers laissés après échec : {leftovers:?}");
        assert!(!adopted.exists(), "la source adoptée est rendue au garde");
    }

    /// The closing registry only deletes the exact paths it recorded: the
    /// sentinel of another instance and an original outside the folder survive.
    /// A late result recorded after the closing is refused and deleted at once.
    #[test]
    fn closing_the_import_registry_removes_only_its_own_paths() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let owned = folder.join("source-00000000-0000-0000-0000-000000000001.wav");
        let prepared = folder.join("preview-clip.ogg");
        let other = folder.join("source-autre-instance.wav");
        let original = directory.path().join("original.wav");
        for path in [&owned, &prepared, &other, &original] {
            std::fs::write(path, b"x").unwrap();
        }
        let temps = ImportTemps::new();
        assert!(temps.register(&folder, &owned));
        assert!(temps.register(&folder, &prepared));
        assert_eq!(temps.close(&folder), 2);
        assert!(!owned.exists() && !prepared.exists());
        assert!(other.exists(), "un fichier non enregistré n'est jamais balayé");
        assert!(original.exists(), "un original hors du dossier reste intact");
        let late = folder.join("source-00000000-0000-0000-0000-000000000002.wav");
        std::fs::write(&late, b"x").unwrap();
        assert!(!temps.register(&folder, &late), "un résultat tardif est refusé");
        assert!(!late.exists(), "un résultat tardif ne laisse rien");
    }

    /// Synchronous cleanup of the closing: same confinement as
    /// `local_import_file`, thumbnail of the same name included, and nothing
    /// else.
    #[test]
    fn a_synchronous_discard_stays_inside_the_import_folder() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let owned = folder.join("source-abc.wav");
        let thumbnail = folder.join("source-abc_apercu.webp");
        let other = folder.join("source-autre.wav");
        let original = directory.path().join("prise.wav");
        for path in [&owned, &thumbnail, &other, &original] {
            std::fs::write(path, b"x").unwrap();
        }
        discard_import_file_sync(&folder, owned.to_str().unwrap());
        discard_import_file_sync(&folder, original.to_str().unwrap());
        assert!(!owned.exists());
        assert!(!thumbnail.exists(), "la vignette du même nom part avec la source");
        assert!(other.exists(), "un autre job n'est pas touché");
        assert!(original.exists(), "un original hors dossier est refusé");
    }

    /// Ctrl+Q during `prepare`: the conversion has written its files but the
    /// registry does not know them yet. The closing must remove them (native
    /// `.part` files included) and the released worker must neither promote nor
    /// send a result to the stopped receiver.
    #[test]
    fn quitting_during_prepare_leaves_neither_output_nor_working_folder() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original.wav");
        let bytes = sample_wav();
        std::fs::write(&original, &bytes).unwrap();
        let (backend, events) = crate::test_support::backend(directory.path());
        let folder = backend.directory.join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let staged = stage_source(&folder, &original).unwrap();
        assert!(backend.import_temps.register(&folder, &staged));

        let (written_tx, written_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        prepare_probe::install(written_tx, release_rx);
        let task = backend.runtime.spawn({
            let backend = backend.clone();
            let staged = staged.clone();
            async move {
                backend
                    .media_import(
                        91,
                        "prepare",
                        json!({
                            "mode": "file",
                            "source_staged": staged,
                            "url": "",
                            "start": "0.1",
                            "end": "0.6",
                            "name": "Fermeture",
                            "meme": false
                        }),
                        None,
                    )
                    .await
            }
        });

        let work = written_rx
            .recv_timeout(Duration::from_secs(30))
            .expect("la préparation doit atteindre la barrière après écriture");
        assert_eq!(
            work.parent(),
            Some(folder.as_path()),
            "le dossier de travail doit être privé et directement sous cache/imports"
        );
        assert_ne!(work, folder, "aucune sortie ne doit être écrite à la racine du cache");
        let entries: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(
            entries.len(),
            2,
            "seule la source stagée et le dossier de travail vivent dans le cache : {entries:?}"
        );
        assert!(entries.contains(&staged) && entries.contains(&work));
        // Partial file of the native encoder: it lives in the work folder,
        // never at the root of the cache.
        let part = work.join(".encode-91.part");
        std::fs::write(&part, b"partiel").unwrap();

        // Ctrl+Q: synchronous closing of the registry, then stop of the
        // receiver. The worker is still blocked at the barrier during this
        // step.
        let removed = backend.close_import_temps();
        assert!(removed >= 2, "la fermeture doit posséder la source et le dossier de travail : {removed}");
        events.close();
        release_tx.send(()).unwrap();
        backend
            .runtime
            .block_on(async { task.await.unwrap().unwrap() });

        assert!(!work.exists(), "le worker ne recrée rien après la fermeture");
        assert!(!staged.exists(), "la source stagée enregistrée part à la fermeture");
        let leftovers: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert!(leftovers.is_empty(), "fichiers restés après fermeture : {leftovers:?}");
        while let Ok(event) = events.try_recv() {
            assert!(
                !matches!(event, Event::Completed { id: 91, .. }),
                "aucun résultat tardif ne doit atteindre le receveur arrêté"
            );
        }
        assert_eq!(std::fs::read(&original).unwrap(), bytes, "l'original reste intact");
    }

    /// Promotion under the lock: an output of the work folder becomes an owned
    /// file of `cache/imports`, and a closing already begun refuses it instead
    /// of letting it appear after the drain.
    #[test]
    fn promotion_under_the_registry_is_owned_and_refused_after_close() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let work = folder.join("prepare-00000000-0000-0000-0000-000000000001");
        std::fs::create_dir(&work).unwrap();
        let source = work.join("sound.ogg");
        std::fs::write(&source, b"clip").unwrap();
        let temps = ImportTemps::new();
        assert!(temps.register(&folder, &work));
        let target = temps.promote(&folder, &source).expect("promotion ouverte");
        assert_eq!(target, folder.join("sound.ogg"));
        assert!(target.exists() && !source.exists());
        assert_eq!(temps.close(&folder), 2, "le dossier de travail et le clip promu");

        let refused_work = folder.join("prepare-00000000-0000-0000-0000-000000000002");
        std::fs::create_dir(&refused_work).unwrap();
        let refused = refused_work.join("sound.ogg");
        std::fs::write(&refused, b"tardif").unwrap();
        assert!(temps.promote(&folder, &refused).is_none(), "fermeture déjà commencée");
        assert!(refused.exists(), "la source reste possédée par son dossier de travail");
        assert!(!target.exists(), "le drain de fermeture a bien retiré le clip promu");
        assert_eq!(temps.close(&folder), 0, "aucun nouveau chemin n'est né après la fermeture");
        std::fs::remove_dir_all(&refused_work).unwrap();
    }

    /// A rollback whose deletion is refused releases no target: the next
    /// closing still owns them and removes them.
    #[cfg(unix)]
    #[test]
    fn a_failed_rollback_keeps_promoted_files_owned() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let work = folder.join("prepare-00000000-0000-0000-0000-000000000003");
        std::fs::create_dir(&work).unwrap();
        let clip_source = work.join("clip.ogg");
        let thumb_source = work.join("clip_apercu.webp");
        std::fs::write(&clip_source, b"clip").unwrap();
        std::fs::write(&thumb_source, b"vignette").unwrap();
        let temps = ImportTemps::new();
        assert!(temps.register(&folder, &work));
        let clip = temps.promote(&folder, &clip_source).expect("clip promu");
        let thumb = temps.promote(&folder, &thumb_source).expect("vignette promue");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        temps.rollback_promoted(&folder, &[clip.clone(), thumb.clone()]);
        assert!(
            clip.exists() && thumb.exists(),
            "une suppression refusée ne retire aucun fichier"
        );
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            temps.close(&folder),
            3,
            "les deux cibles et le dossier de travail restent possédés"
        );
        assert!(!clip.exists() && !thumb.exists() && !work.exists());
    }

    /// A successful rollback removes the targets and no longer owns them.
    #[test]
    fn a_successful_rollback_releases_promoted_files() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let work = folder.join("prepare-00000000-0000-0000-0000-000000000004");
        std::fs::create_dir(&work).unwrap();
        let clip_source = work.join("clip.ogg");
        let thumb_source = work.join("clip_apercu.webp");
        std::fs::write(&clip_source, b"clip").unwrap();
        std::fs::write(&thumb_source, b"vignette").unwrap();
        let temps = ImportTemps::new();
        assert!(temps.register(&folder, &work));
        let clip = temps.promote(&folder, &clip_source).expect("clip promu");
        let thumb = temps.promote(&folder, &thumb_source).expect("vignette promue");
        temps.rollback_promoted(&folder, &[clip.clone(), thumb.clone()]);
        assert!(!clip.exists() && !thumb.exists(), "le rollback a tout retiré");
        assert_eq!(
            temps.close(&folder),
            1,
            "seul le dossier de travail reste possédé"
        );
        assert!(!work.exists());
    }

    /// A file certainly missing is released: an absence seen through `NotFound`
    /// leaves no dead entry in the registry.
    #[test]
    fn a_rollback_releases_a_file_already_absent() {
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let work = folder.join("prepare-00000000-0000-0000-0000-000000000005");
        std::fs::create_dir(&work).unwrap();
        let source = work.join("clip.ogg");
        std::fs::write(&source, b"clip").unwrap();
        let temps = ImportTemps::new();
        assert!(temps.register(&folder, &work));
        let clip = temps.promote(&folder, &source).expect("clip promu");
        std::fs::remove_file(&clip).unwrap();
        temps.rollback_promoted(&folder, &[clip]);
        assert_eq!(
            temps.close(&folder),
            1,
            "un fichier déjà absent n'est plus possédé"
        );
        assert!(!work.exists());
    }

    /// Same rule for a late result: a `register` refused after the closing only
    /// releases the responsibility when the deletion succeeded. A refused
    /// deletion leaves the path recorded, and the next closing tries again
    /// instead of leaving an orphan file.
    #[cfg(unix)]
    #[test]
    fn a_refused_late_register_keeps_ownership_when_discard_fails() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let folder = directory.path().join("cache/imports");
        std::fs::create_dir_all(&folder).unwrap();
        let late = folder.join("late-result.ogg");
        std::fs::write(&late, b"tardif").unwrap();
        let temps = ImportTemps::new();
        assert_eq!(temps.close(&folder), 0, "registre vide à la fermeture");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        assert!(
            !temps.register(&folder, &late),
            "un résultat tardif reste refusé"
        );
        assert!(late.exists(), "une suppression refusée ne doit rien effacer");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            temps.close(&folder),
            1,
            "la responsabilité survit à l'échec et la fermeture retente"
        );
        assert!(!late.exists(), "le fichier tardif part à la reprise");
    }

    /// Windows simulated by POSIX permissions: a refused deletion is neither
    /// counted nor forgotten; the closing tries again with the kept ownership.
    #[cfg(unix)]
    #[test]
    fn a_failed_discard_keeps_registry_ownership() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("prise.wav");
        std::fs::write(&original, b"RIFF-faux-audio").unwrap();
        let (backend, _events) = crate::test_support::backend(directory.path());
        let folder = backend.directory.join("cache/imports");
        let staged = stage_source(&folder, &original).unwrap();
        assert!(backend.import_temps.register(&folder, &staged));
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        backend
            .runtime
            .block_on(async { backend.discard_import(&staged).await });
        assert!(staged.exists(), "un échec de suppression ne doit pas compter comme supprimé");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            backend.close_import_temps(),
            1,
            "la propriété survit à l'échec et la fermeture retente"
        );
        assert!(!staged.exists());
        assert!(original.exists(), "l'original reste intact");
    }

    /// `choose` branch of `media_import`: a failed probe must not release the
    /// staged copy before its deletion succeeded. When the deletion is refused
    /// (POSIX permissions), the copy stays owned and goes at the closing; the
    /// original and a sentinel of another instance survive both attempts.
    #[cfg(unix)]
    #[test]
    fn a_failed_probe_keeps_the_staged_copy_owned_until_removal_succeeds() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("original.mp4");
        let original_bytes = b"pas une video".to_vec();
        std::fs::write(&original, &original_bytes).unwrap();
        let (backend, _events) = crate::test_support::backend(directory.path());
        let folder = backend.directory.join("cache/imports");
        let staged = stage_source(&folder, &original).unwrap();
        assert!(backend.import_temps.register(&folder, &staged));
        let sentinel = folder.join("source-autre-instance.wav");
        std::fs::write(&sentinel, b"sentinelle").unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555)).unwrap();
        let job = MediaJob::reserve("test-probe-rollback".into()).unwrap();
        let error = backend
            .runtime
            .block_on(async { backend.probe_registered_staged(job, &folder, &staged).await })
            .expect_err("la sonde doit refuser un faux MP4");
        assert!(
            error
                .to_string()
                .contains(t("gpui.ui.cannot_play_this_file")),
            "l'erreur de la sonde doit être rendue telle quelle : {error}"
        );
        assert!(
            staged.exists(),
            "une suppression refusée laisse la copie sur disque"
        );
        assert!(
            backend
                .import_temps
                .paths
                .lock_or_recover()
                .contains(&staged),
            "une suppression refusée garde la copie dans le registre"
        );
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            backend.close_import_temps(),
            1,
            "la fermeture retente la suppression et compte la copie"
        );
        assert!(!staged.exists(), "la copie part une fois le dossier libéré");
        assert!(
            sentinel.exists(),
            "une sentinelle non enregistrée survit au nettoyage"
        );
        assert_eq!(
            std::fs::read(&original).unwrap(),
            original_bytes,
            "l'original reste intact"
        );
    }

    /// The closing branch empties the registry attached to the backend without
    /// waiting for an action dispatch nor stopping the global services.
    #[test]
    fn backend_shutdown_discards_the_imports_it_still_owns() {
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("prise.wav");
        std::fs::write(&original, b"RIFF-faux-audio").unwrap();
        let (backend, _events) = crate::test_support::backend(directory.path());
        let folder = backend.directory.join("cache/imports");
        let staged = stage_source(&folder, &original).unwrap();
        assert!(backend.import_temps.register(&folder, &staged));
        assert_eq!(backend.close_import_temps(), 1);
        assert!(!staged.exists(), "la sortie supprime la source enregistrée");
        assert!(original.exists(), "l'original reste intact");
    }

    /// The fingerprint of a sending covers the type, the source and the range
    /// rounded to the thousandth: a prepared clip only holds for this exact
    /// selection, and the echo of the backend must give the same string.
    #[test]
    fn an_import_fingerprint_covers_kind_source_and_millisecond_range() {
        let range = TimeRange {
            start: 1.5,
            end: 8.25,
        };
        let sound = import_fingerprint(false, Some("cache/imports/source-a.ogg"), None, range);
        assert_eq!(
            sound,
            import_fingerprint(false, Some("cache/imports/source-a.ogg"), None, range),
            "la même sélection rend la même empreinte"
        );
        assert_ne!(
            sound,
            import_fingerprint(true, Some("cache/imports/source-a.ogg"), None, range),
            "un mème et un son ne partagent pas un clip préparé"
        );
        assert_ne!(
            sound,
            import_fingerprint(false, Some("cache/imports/source-b.ogg"), None, range),
            "changer de source invalide le clip préparé"
        );
        assert_ne!(
            sound,
            import_fingerprint(false, Some("cache/imports/source-a.ogg"), None, TimeRange { start: 1.5, end: 8.251 }),
            "un millième de plus est une autre plage"
        );
        // The `import_fields` echo of the backend must reproduce the
        // fingerprint of the request, otherwise resuming the sending would
        // throw a valid clip away.
        let echoed = json!({
            "meme": false,
            "source_staged": "cache/imports/source-a.ogg",
            "url": "",
            "start": "1.500",
            "end": "8.250",
        });
        assert_eq!(import_fields_fingerprint(false, &echoed), Some(sound));
        // Without a readable range, nothing is resumed: never a blind clip.
        assert_eq!(import_fields_fingerprint(false, &json!({"meme": false})), None);
    }

    /// A send/try intent is only consumed once and only for the preparation it
    /// asked for.
    #[test]
    fn an_import_intent_is_single_use_and_correlated_with_its_job() {
        let mut draft = ImportDraft::new("@moi:sion.test", "!board:sion.test");
        draft.pending = Some(ImportPending {
            intent: ImportIntent::Send,
            job: 7,
            fingerprint: "sound|||0.000|20.000".into(),
        });
        assert_eq!(draft.take_pending(8), None, "un autre job ne consomme pas l'intention");
        assert_eq!(draft.pending.as_ref().map(|p| p.intent), Some(ImportIntent::Send));
        assert_eq!(draft.take_pending(7).map(|p| p.intent), Some(ImportIntent::Send));
        assert_eq!(draft.take_pending(7), None, "l'intention ne sert qu'une fois");
        draft.pending = Some(ImportPending {
            intent: ImportIntent::Test,
            job: 9,
            fingerprint: "meme|source-mp4||0.000|2.500".into(),
        });
        draft.clear_prepared();
        assert!(draft.pending.is_none(), "changer de sélection annule la continuation");
    }

    /// The "Download" click without an analysis only chains on the probe it
    /// started, at the address it asked for, and only once: another probe, a
    /// changed address or a second result extend nothing.
    #[test]
    fn a_one_click_download_continues_only_its_own_probe_once() {
        let mut draft = ImportDraft::new("@moi:sion.test", "!board:sion.test");
        draft.url = Some("http://a/court".into());
        draft.download_intent = Some(UrlDownloadIntent {
            job: 12,
            url: "http://a/court".into(),
        });
        assert_eq!(
            draft.take_download_intent(13, Some("http://a/court")),
            None,
            "une autre sonde ne prolonge pas le clic"
        );
        assert!(
            draft.download_intent.is_some(),
            "l'intention attend encore sa propre sonde"
        );
        assert_eq!(
            draft.take_download_intent(12, Some("http://a/autre")),
            None,
            "une adresse changée ne télécharge rien"
        );
        assert!(
            draft.download_intent.is_none(),
            "un résultat, même refusé, consomme l'intention"
        );
        draft.download_intent = Some(UrlDownloadIntent {
            job: 14,
            url: "http://a/court".into(),
        });
        assert_eq!(
            draft
                .take_download_intent(14, Some("http://a/court"))
                .map(|intent| intent.url),
            Some("http://a/court".into())
        );
        assert_eq!(
            draft.take_download_intent(14, Some("http://a/court")),
            None,
            "une seule continuation par clic"
        );
        draft.download_intent = Some(UrlDownloadIntent {
            job: 15,
            url: "http://a/court".into(),
        });
        draft.clear_prepared();
        assert!(
            draft.download_intent.is_none(),
            "une réinitialisation efface l'intention"
        );
    }
}
