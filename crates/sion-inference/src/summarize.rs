//! Meeting summary — phase 2 of the local transcription system.
//!
//! Runs a local LLM over the meeting transcript and returns a markdown
//! compte-rendu. Everything stays on the machine, mirroring the managed
//! ffmpeg / yt-dlp pattern:
//!  - `llama-cli` (prebuilt from the official ggml-org/llama.cpp releases)
//!    is downloaded on demand into `<app-data>/bin/llama/`;
//!  - the model (Qwen3-4B-Instruct, Q4_K_M GGUF, ~2.5 GB — strong French)
//!    is downloaded on demand into `<app-data>/models/`.
//!
//! The prompt uses Qwen's ChatML template applied MANUALLY in raw completion
//! mode (`-no-cnv`), running `llama-completion` (preferred — the modern raw
//! completion tool) or `llama-cli` (older archives). Generation stops at the
//! model's EOS (`<|im_end|>`). The child is run with closed stdin, a hard
//! timeout and a capped stdout — see `run_bounded` for the war story.

#![cfg(not(target_os = "android"))]

use crate::inference_job::{self, Engine, InferenceJob};
use std::io::Write;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::{Context, find_file, hidden_command};

// Qwen3.5-4B (2026) — successor of the Qwen3-4B-Instruct first pick, same
// ~4B/CPU-friendly class, still ChatML. Suggested by Grégory.
const SUMMARY_MODEL_REPO: &str = "unsloth/Qwen3.5-4B-GGUF";
const SUMMARY_MODEL_FILE: &str = "Qwen3.5-4B-Q4_K_M.gguf";

fn llama_dir(app: &Context) -> Option<std::path::PathBuf> {
    Some(app.data_dir().ok()?.join("bin").join("llama"))
}

fn llama_bin_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "llama-cli.exe"
    } else {
        "llama-cli"
    }
}

/// Binaries usable for raw completion, in order of preference. Since ~b10000
/// `llama-cli` is an interactive chat UI that ignores `-no-cnv` and, with a
/// closed stdin, loops printing its `> ` prompt forever (gigabytes of output);
/// the old raw-completion behaviour lives in `llama-completion`. Older
/// archives only ship `llama-cli`.
fn completion_bin_names() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &["llama-completion.exe", "llama-cli.exe"]
    } else {
        &["llama-completion", "llama-cli"]
    }
}

/// The GPU backend library shipped only by the Vulkan archives — its absence
/// identifies a CPU-only install.
fn vulkan_lib_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "ggml-vulkan.dll"
    } else {
        "libggml-vulkan.so"
    }
}

/// Marker written after a deliberate fall-back to the CPU build, so a
/// Vulkan-looking host that can't actually run the Vulkan build doesn't
/// trigger an endless purge/re-download cycle. Wiped with the install dir
/// (delete_summary_assets), which is the manual escape hatch.
const CPU_FALLBACK_MARKER: &str = ".vulkan-upgrade-attempted";

/// Cheap probe: does the host look Vulkan-capable? (loader present — the
/// Vulkan build keeps an internal CPU fallback, so a loader without a
/// usable GPU still runs.)
pub(crate) fn host_has_vulkan() -> bool {
    #[cfg(target_os = "windows")]
    {
        return std::env::var_os("WINDIR")
            .map(|w| {
                std::path::Path::new(&w)
                    .join("System32")
                    .join("vulkan-1.dll")
                    .exists()
            })
            .unwrap_or(false);
    }
    #[cfg(target_os = "linux")]
    {
        return crate::process_output::output(
            hidden_command("ldconfig").arg("-p"),
            Duration::from_secs(10),
            &AtomicBool::new(false),
        )
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("libvulkan.so"))
        .unwrap_or(false);
    }
    #[allow(unreachable_code)]
    false
}

/** `--version` probe with the lib dir wired up — the prebuilt archives ship
 *  libllama/libggml next to the binary (bin_runs alone can't find them). */
fn llama_runs(bin: &std::path::Path) -> bool {
    let mut cmd = hidden_command(bin);
    cmd.arg("--version");
    #[cfg(target_os = "linux")]
    if let Some(parent) = bin.parent() {
        cmd.env("LD_LIBRARY_PATH", parent);
    }
    crate::process_output::output(&mut cmd, Duration::from_secs(10), &AtomicBool::new(false))
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Locate a working completion binary in the install dir, upgrade-gate aside.
fn find_llama_bin(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    completion_bin_names().iter().find_map(|name| {
        let bin = find_file(dir, name)?;
        llama_runs(&bin).then_some(bin)
    })
}

fn find_llama(app: &Context) -> Option<std::path::PathBuf> {
    let dir = llama_dir(app)?;
    if let Some(bin) = find_llama_bin(&dir) {
        if find_file(&dir, vulkan_lib_name()).is_some()
            || dir.join(CPU_FALLBACK_MARKER).exists()
            || !host_has_vulkan()
        {
            return Some(bin);
        }
        log::info!(
            "[Sion][summary] CPU-only local llama build on a Vulkan host — will reinstall the Vulkan build"
        );
    }
    // Existing read-only assets from another Sion client are valid as-is;
    // detecting them must not trigger an upgrade or change that installation.
    app.asset_dirs()
        .skip(1)
        .find_map(|root| find_llama_bin(&root.join("bin/llama")))
}

fn summary_model_path(app: &Context) -> Option<std::path::PathBuf> {
    Some(app.data_dir().ok()?.join("models").join(SUMMARY_MODEL_FILE))
}
fn existing_summary_model(app: &Context) -> Option<std::path::PathBuf> {
    app.asset_dirs()
        .map(|root| root.join("models").join(SUMMARY_MODEL_FILE))
        .find(|path| path.is_file())
}

/// What the summary feature needs and whether each piece is present.
/// The JS side uses this to decide which download to trigger.
#[derive(serde::Serialize)]
pub struct SummaryAssets {
    pub llama: Option<String>,
    pub model: Option<String>,
}

pub async fn detect_summary_assets(app: Context) -> Result<SummaryAssets, String> {
    tokio::task::spawn_blocking(move || SummaryAssets {
        llama: find_llama(&app).map(|p| p.to_string_lossy().into_owned()),
        model: existing_summary_model(&app).map(|p| p.to_string_lossy().into_owned()),
    })
    .await
    .map_err(|e| e.to_string())
}

/// Download the latest prebuilt llama.cpp from the official GitHub releases
/// into `<app-data>/bin/llama/`, emitting `llama-install-progress` events.
/// Tries the VULKAN build first (GPU: minutes → seconds on any AMD/NVIDIA/
/// Intel with a Vulkan driver; those builds keep the CPU backend as an
/// internal fallback), and falls back to the pure-CPU build when the Vulkan
/// binary can't even start (no libvulkan on the host).
pub async fn download_llama(app: Context) -> Result<String, String> {
    let dir = llama_dir(&app).ok_or("app-data introuvable")?;
    let _ = app.emit("llama-install-progress", 0u64);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(600))
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent("Mozilla/5.0 (Sion llama installer)")
        .build()
        .map_err(|e| e.to_string())?;

    let rel: serde_json::Value = client
        .get("https://api.github.com/repos/ggml-org/llama.cpp/releases/latest")
        .send()
        .await
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    // Asset names as of b10059. Order = preference.
    let suffixes: &[&str] = if cfg!(target_os = "windows") {
        &["bin-win-vulkan-x64.zip", "bin-win-cpu-x64.zip"]
    } else {
        &["bin-ubuntu-vulkan-x64.tar.gz", "bin-ubuntu-x64.tar.gz"]
    };

    let mut last_err = String::from("aucun asset llama.cpp trouvé");
    for suffix in suffixes {
        let Some(url) = rel["assets"].as_array().and_then(|assets| {
            assets.iter().find_map(|a| {
                let name = a["name"].as_str()?;
                name.ends_with(suffix)
                    .then(|| a["browser_download_url"].as_str().map(String::from))?
            })
        }) else {
            last_err = format!("asset '*{suffix}' introuvable");
            continue;
        };

        match fetch_and_install_llama(&app, &client, &url, &dir).await {
            Ok(bin) => {
                if llama_runs(&bin) {
                    log::info!("[Sion][summary] llama.cpp installé ({suffix})");
                    if !suffix.contains("vulkan") {
                        // Deliberate CPU fall-back: remember it so find_llama
                        // doesn't keep purging this install on Vulkan-looking
                        // hosts where the Vulkan build can't start.
                        let _ = std::fs::write(dir.join(CPU_FALLBACK_MARKER), b"");
                    }
                    let _ = app.emit("llama-install-progress", 100u64);
                    return Ok(bin.to_string_lossy().into_owned());
                }
                // Vulkan build refused to start (missing libvulkan?) — wipe
                // and let the loop try the CPU build.
                log::warn!("[Sion][summary] {suffix} ne démarre pas — essai du build suivant");
                last_err = format!("{suffix} ne démarre pas sur cette machine");
                let _ = std::fs::remove_dir_all(&dir);
            }
            Err(e) => {
                last_err = e;
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
    Err(last_err)
}

async fn fetch_and_install_llama(
    app: &Context,
    client: &reqwest::Client,
    url: &str,
    dir: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    let mut resp = client.get(url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let total = resp.content_length();
    let archive = std::env::temp_dir().join(if cfg!(target_os = "windows") {
        "sion_llama_dl.zip"
    } else {
        "sion_llama_dl.tar.gz"
    });
    let mut file = std::fs::File::create(&archive).map_err(|e| e.to_string())?;
    let mut downloaded: u64 = 0;
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        downloaded += chunk.len() as u64;
        if let Some(t) = total {
            if t > 0 {
                let _ = app.emit("llama-install-progress", downloaded * 90 / t);
            }
        }
    }
    drop(file);

    // Fresh unpack (wipe any older build) — the whole archive is kept: the
    // binary needs its shared libs (libllama.so / .dll) next to it.
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut cmd = hidden_command("tar");
    cmd.arg("-xf").arg(&archive).arg("-C").arg(dir);
    let out = tokio::task::spawn_blocking(move || {
        crate::process_output::output(&mut cmd, Duration::from_secs(120), &AtomicBool::new(false))
    })
    .await
    .map_err(|e| e.to_string())??;
    let _ = std::fs::remove_file(&archive);
    if !out.status.success() {
        return Err(format!(
            "extraction échouée: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }

    let bin = find_file(dir, llama_bin_name()).ok_or("llama-cli absent de l'archive")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Every extracted binary/lib needs exec perms, not just llama-cli.
        if let Some(parent) = bin.parent() {
            if let Ok(entries) = std::fs::read_dir(parent) {
                for entry in entries.flatten() {
                    if let Ok(meta) = entry.metadata() {
                        let mut perms = meta.permissions();
                        perms.set_mode(0o755);
                        let _ = std::fs::set_permissions(entry.path(), perms);
                    }
                }
            }
        }
    }
    Ok(bin)
}

/// Installed / latest llama.cpp build info for the settings page, mirroring
/// `ytdlp_versions`: JSON `{current, latest, vulkan}` where versions are
/// release tags ("b10059") and `vulkan` says whether the installed build has
/// the GPU backend. `latest` is null when GitHub is unreachable.
pub async fn llama_versions(app: Context) -> Result<String, String> {
    let dir = llama_dir(&app);
    // Bypass find_llama: its CPU-on-Vulkan-host upgrade gate reports the
    // build as absent, but the settings page wants to SHOW that build.
    let bin = dir.as_deref().and_then(find_llama_bin);
    let current = bin.and_then(|bin| {
        let mut cmd = hidden_command(&bin);
        cmd.arg("--version");
        #[cfg(target_os = "linux")]
        if let Some(parent) = bin.parent() {
            cmd.env("LD_LIBRARY_PATH", parent);
        }
        let out = crate::process_output::output(
            &mut cmd,
            Duration::from_secs(10),
            &AtomicBool::new(false),
        )
        .ok()?;
        // "version: 10059 (11fd0a6fb)" — printed on stdout or stderr
        // depending on the build.
        let text = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        text.lines().find_map(|l| {
            let n = l.trim().strip_prefix("version: ")?;
            Some(format!("b{}", n.split_whitespace().next().unwrap_or(n)))
        })
    });
    let vulkan = dir
        .as_deref()
        .map(|d| find_file(d, vulkan_lib_name()).is_some())
        .unwrap_or(false);

    let latest: Option<String> = async {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .user_agent("Mozilla/5.0 (Sion llama installer)")
            .build()
            .ok()?;
        let rel: serde_json::Value = client
            .get("https://api.github.com/repos/ggml-org/llama.cpp/releases/latest")
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;
        rel["tag_name"].as_str().map(String::from)
    }
    .await;

    Ok(serde_json::json!({ "current": current, "latest": latest, "vulkan": vulkan }).to_string())
}

/// Remove the summary assets (llama build + LLM model) from disk — frees
/// ~2.7 GB, next use re-downloads (and picks up newer builds).
pub fn delete_summary_assets(app: Context) -> Result<(), String> {
    if let Some(dir) = llama_dir(&app) {
        let _ = std::fs::remove_dir_all(dir);
    }
    if let Some(model) = summary_model_path(&app) {
        let _ = std::fs::remove_file(model);
    }
    Ok(())
}

/// Download the summary model (Qwen3-4B-Instruct Q4_K_M, ~2.5 GB) into
/// `<app-data>/models/`, emitting `summary-model-progress` percent events.
pub async fn download_summary_model(app: Context) -> Result<String, String> {
    if let Some(path) = existing_summary_model(&app) {
        return Ok(path.to_string_lossy().into_owned());
    }
    let dest = summary_model_path(&app).ok_or("app-data introuvable")?;
    if dest.exists() {
        return Ok(dest.to_string_lossy().into_owned());
    }
    std::fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
    let url =
        format!("https://huggingface.co/{SUMMARY_MODEL_REPO}/resolve/main/{SUMMARY_MODEL_FILE}");
    let _ = app.emit("summary-model-progress", 0u64);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(7200))
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent("Mozilla/5.0 (Sion summary installer)")
        .build()
        .map_err(|e| e.to_string())?;
    let mut resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let total = resp.content_length();
    let part = dest.with_extension("gguf.part");
    let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut downloaded: u64 = 0;
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        out.write_all(&chunk).map_err(|e| e.to_string())?;
        downloaded += chunk.len() as u64;
        if let Some(t) = total {
            if t > 0 {
                let _ = app.emit("summary-model-progress", downloaded * 99 / t);
            }
        }
    }
    drop(out);
    std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    let _ = app.emit("summary-model-progress", 100u64);
    Ok(dest.to_string_lossy().into_owned())
}

/// Longest acceptable llama run — a 24k-chars transcript takes ~2 min on a
/// mid GPU, allow a slow CPU plenty of headroom before declaring it stuck.
const LLAMA_TIMEOUT: Duration = Duration::from_secs(20 * 60);
/// -n 1200 tokens is ~10 KB of text; anything near this cap means the
/// binary is misbehaving (the b10059 llama-cli chat UI printed its REPL
/// prompt in a tight loop on closed stdin — 40 GB of `> ` lines buffered
/// in RAM took the whole app down).
const LLAMA_MAX_OUTPUT: usize = 2 * 1024 * 1024;

/// Bound output and lifetime, then reap the entire process tree.
fn run_bounded(mut cmd: std::process::Command, cancel: &AtomicBool) -> Result<String, String> {
    let out = crate::process_output::output_with_limits(
        &mut cmd,
        LLAMA_TIMEOUT,
        cancel,
        LLAMA_MAX_OUTPUT,
        4096,
    )?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!(
            "llama a échoué ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

/// Maximum transcript fed to the model in one call, mirroring the Tauri
/// client's 24k characters (~8k tokens in a 16k context). Longer meetings go
/// through the map-reduce path below; nothing is silently dropped.
const MAX_TRANSCRIPT_CHARS: usize = 24_000;

/// Chunk size of the map pass — a bit under the single-pass budget so each
/// partial-notes call keeps comfortable context headroom.
const MAP_CHUNK_CHARS: usize = 20_000;

/// Extra map rounds allowed when the joined notes overflow the single-pass
/// budget (depth 0 = the transcript itself). Beyond that the notes tail is
/// truncated as a last resort.
const MAX_REMAP_DEPTH: usize = 3;

/// Token budget of a partial-notes call; the final minutes keep -n 1200.
const MAP_TOKENS: &str = "700";

/// The transcript tail to summarise, or `None` when there is nothing to say.
/// Truncation starts on a UTF-8 character boundary, so a multi-byte glyph is
/// never cut in half (the JS client's `slice(-24000)` can split a surrogate).
pub fn usable_transcript(transcript: &str) -> Option<&str> {
    if transcript.trim().is_empty() {
        return None;
    }
    let start = transcript
        .char_indices()
        .rev()
        .nth(MAX_TRANSCRIPT_CHARS - 1)
        .map(|(index, _)| index);
    Some(match start {
        Some(start) => &transcript[start..],
        None => transcript,
    })
}

/// Split a transcript into chunks of at most `max_chars` characters,
/// preferring line boundaries. A single over-long line is cut on a char
/// boundary (never inside a UTF-8 glyph). Joining the chunks with `\n`
/// reproduces the input when every split fell on a newline; an over-long line
/// keeps all its characters across the pieces.
pub fn split_transcript_chunks(text: &str, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(1);
    if text.chars().count() <= max_chars {
        return vec![text.to_owned()];
    }
    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut current_chars = 0usize;
    let mut lines_in_current = 0usize;
    for line in text.split('\n') {
        let line_chars = line.chars().count();
        let separator = usize::from(lines_in_current > 0);
        if line_chars <= max_chars && current_chars + separator + line_chars <= max_chars {
            if separator == 1 {
                current.push('\n');
            }
            current.push_str(line);
            current_chars += separator + line_chars;
            lines_in_current += 1;
            continue;
        }
        // Both branches below restart the chunk counters.
        if lines_in_current > 0 {
            chunks.push(std::mem::take(&mut current));
        }
        if line_chars <= max_chars {
            current.push_str(line);
            current_chars = line_chars;
            lines_in_current = 1;
            continue;
        }
        // Over-long line: cut at the char budget, never mid-glyph.
        let mut rest = line;
        while rest.chars().count() > max_chars {
            let byte_end = rest
                .char_indices()
                .nth(max_chars)
                .map(|(index, _)| index)
                .unwrap_or(rest.len());
            chunks.push(rest[..byte_end].to_owned());
            rest = &rest[byte_end..];
        }
        current.push_str(rest);
        current_chars = rest.chars().count();
        lines_in_current = 1;
    }
    if lines_in_current > 0 {
        chunks.push(current);
    }
    chunks
}

/// One model call of the staged summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StageKind {
    /// The whole transcript fits one context: the historical single pass.
    Single,
    /// Concise partial notes over one transcript chunk.
    Map,
    /// Final minutes over the joined partial notes.
    Reduce,
}

/// Error returned as soon as a cancellation is observed between stages; the
/// wording matches `inference_job::ensure_active`.
pub(crate) const SUMMARY_CANCELLED: &str = "Génération annulée";

/// Last `count` characters of `text`, on a codepoint boundary.
fn tail_chars(text: &str, count: usize) -> &str {
    match text.char_indices().rev().nth(count - 1) {
        Some((index, _)) => &text[index..],
        None => text,
    }
}

/// Chunked map-reduce driver. Pure: every model call goes through `run`, every
/// stage through `progress`, and `cancelled` is polled between stages, so unit
/// tests drive it with a fake model. A transcript within `max_single` chars is
/// one reduce call (the historical single pass). A longer one is mapped chunk
/// by chunk, then reduced. Notes that still exceed the single-pass budget are
/// mapped again, at most `max_depth` extra rounds, then tail-truncated as a
/// last resort — the final call always fits one context window.
fn run_staged_summary<F>(
    transcript: &str,
    max_single: usize,
    chunk_chars: usize,
    max_depth: usize,
    mut run: F,
    mut progress: impl FnMut(usize, usize),
    cancelled: impl Fn() -> bool,
) -> Result<String, String>
where
    F: FnMut(StageKind, &str) -> Result<String, String>,
{
    if cancelled() {
        return Err(SUMMARY_CANCELLED.into());
    }
    if transcript.chars().count() <= max_single {
        progress(1, 1);
        return run(StageKind::Single, transcript);
    }
    let mut input = transcript.to_owned();
    let mut depth = 0usize;
    let mut completed = 0usize;
    loop {
        let chunks = split_transcript_chunks(&input, chunk_chars);
        // Progress stays monotonic across remap rounds: `completed` counts the
        // chunks already mapped, and the total always reserves the final call.
        let total = completed + chunks.len() + 1;
        let mut notes = Vec::with_capacity(chunks.len());
        for (index, chunk) in chunks.iter().enumerate() {
            if cancelled() {
                return Err(SUMMARY_CANCELLED.into());
            }
            progress(completed + index + 1, total);
            notes.push(run(StageKind::Map, chunk)?);
        }
        completed += chunks.len();
        let joined = notes.join("\n\n");
        if joined.chars().count() <= max_single || depth >= max_depth {
            let notes = if joined.chars().count() > max_single {
                tail_chars(&joined, max_single).to_owned()
            } else {
                joined
            };
            if cancelled() {
                return Err(SUMMARY_CANCELLED.into());
            }
            progress(completed + 1, total);
            return run(StageKind::Reduce, &notes);
        }
        input = joined;
        depth += 1;
    }
}

/// Reserve the engine before dispatching blocking model loading and inference.
pub async fn summarize_transcript(
    app: Context,
    transcript: String,
    lang: String,
    request_id: Option<String>,
) -> Result<String, String> {
    let job = inference_job::reserve(Engine::Summary, request_id)?;
    tokio::task::spawn_blocking(move || generate_summary(app, transcript, lang, job))
        .await
        .map_err(|e| format!("tâche interrompue: {e}"))?
}

/// Reserve once, prepare only the missing assets, then generate with that same
/// job. Mirrors the Tauri client's explicit summarise preflight while keeping
/// the cancellation checks inside the engine: a request withdrawn while an
/// asset downloads stops before the next phase instead of reserving late.
/// The caller validates and truncates the transcript (`usable_transcript`).
pub async fn summarize_transcript_with_assets(
    app: Context,
    transcript: String,
    lang: String,
    request_id: Option<String>,
) -> Result<String, String> {
    let job = inference_job::reserve(Engine::Summary, request_id)?;
    let assets = detect_summary_assets(app.clone()).await?;
    job.ensure_active()?;
    if assets.llama.is_none() {
        download_llama(app.clone()).await?;
        job.ensure_active()?;
    }
    if assets.model.is_none() {
        download_summary_model(app.clone()).await?;
        job.ensure_active()?;
    }
    tokio::task::spawn_blocking(move || generate_summary(app, transcript, lang, job))
        .await
        .map_err(|e| format!("tâche interrompue: {e}"))?
}

pub fn cancel_summary_generation(request_id: String) {
    inference_job::cancel(Engine::Summary, request_id);
}

fn summary_prompts(lang: &str) -> (&'static str, &'static str) {
    if lang.starts_with("en") {
        (
            "You write concise, structured meeting minutes.",
            "Here is the timestamped transcript of a voice meeting. Write meeting minutes in English, in markdown, with three sections: **Topics discussed**, **Decisions**, **Action items** (with owners when identifiable). Be factual and concise; do not invent anything that is not in the transcript.",
        )
    } else {
        (
            "Tu rédiges des comptes-rendus de réunion concis et structurés.",
            "Voici la transcription horodatée d'une réunion vocale. Rédige un compte-rendu en français, en markdown, avec trois sections : **Sujets abordés**, **Décisions**, **Actions à suivre** (avec responsables si identifiables). Sois factuel et concis ; n'invente rien qui ne soit pas dans la transcription.",
        )
    }
}

/// Map-pass prompts: concise partial notes over one chunk of a long meeting.
fn map_prompts(lang: &str) -> (&'static str, &'static str) {
    if lang.starts_with("en") {
        (
            "You take concise partial notes from one slice of a meeting.",
            "This is one slice of a longer voice-meeting transcript. Write concise partial notes in English: decisions, actions with owners, and who said or approved what and when. No introduction or conclusion; only the facts of this slice.",
        )
    } else {
        (
            "Tu prends des notes partielles concises d'une réunion.",
            "Voici un extrait d'une transcription de réunion vocale plus longue. Rédige des notes partielles concises en français : décisions, actions à suivre avec responsables, et qui a dit ou validé quoi et quand. Sans introduction ni conclusion ; uniquement les faits de cet extrait.",
        )
    }
}

fn generate_summary(
    app: Context,
    transcript: String,
    lang: String,
    job: InferenceJob,
) -> Result<String, String> {
    job.ensure_active()?;
    let bin = find_llama(&app).ok_or("llama-cli non installé")?;
    let model = existing_summary_model(&app)
        .filter(|p| p.exists())
        .ok_or("modèle de résumé non téléchargé")?;
    let started = std::time::Instant::now();
    let progress_app = app.clone();
    let text = run_staged_summary(
        &transcript,
        MAX_TRANSCRIPT_CHARS,
        MAP_CHUNK_CHARS,
        MAX_REMAP_DEPTH,
        |kind, body| run_llama_stage(&bin, &model, &lang, kind, body, &job),
        |stage, total| {
            let _ = progress_app.emit(
                "summary-stage",
                serde_json::json!({ "stage": stage, "total": total }),
            );
        },
        || job.ensure_active().is_err(),
    )?;
    log::info!(
        "[Sion][summary] done in {} s, {} chars from {} chars of transcript",
        started.elapsed().as_secs(),
        text.len(),
        transcript.len()
    );
    Ok(text)
}

/// Prompt pair of one stage. The final minutes keep the historical prompt; a
/// reduce over partial notes says so, so the model does not treat the notes
/// as a verbatim transcript.
fn stage_prompt(lang: &str, kind: StageKind, body: &str) -> (String, &'static str) {
    let english = lang.starts_with("en");
    let (system, head, label, tokens) = match kind {
        StageKind::Map => {
            let (system, head) = map_prompts(lang);
            (system, head.to_owned(), if english { "Transcript slice" } else { "Extrait" }, MAP_TOKENS)
        }
        StageKind::Single => {
            let (system, head) = summary_prompts(lang);
            (system, head.to_owned(), "Transcription", "1200")
        }
        StageKind::Reduce => {
            let (system, head) = summary_prompts(lang);
            let note = if english {
                " The text below is not the verbatim transcript: it is the partial notes taken successively over the whole meeting, in order. Merge them into one set of minutes."
            } else {
                " Le texte ci-dessous n'est pas la transcription brute : ce sont les notes partielles prises successivement sur toute la réunion, dans l'ordre. Fusionne-les en un seul compte-rendu."
            };
            (system, format!("{head}{note}"), "Notes", "1200")
        }
    };
    // Qwen ChatML, applied manually (see module docs). Qwen3.5 ignores the
    // Qwen3-era `/no_think` soft switch and will happily burn the whole -n
    // budget thinking; prefilling an empty <think> block in the assistant
    // turn is what actually forces a direct answer.
    (
        format!(
            "<|im_start|>system\n{system}<|im_end|>\n<|im_start|>user\n{head}\n\n{label} :\n{body}<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
        ),
        tokens,
    )
}

/// One llama-cli run. The prompt goes through a private temp file removed on
/// drop; the transcript never reaches the log.
fn run_llama_stage(
    bin: &std::path::Path,
    model: &std::path::Path,
    lang: &str,
    kind: StageKind,
    body: &str,
    job: &InferenceJob,
) -> Result<String, String> {
    job.ensure_active()?;
    let (prompt, tokens) = stage_prompt(lang, kind, body);
    let mut prompt_file = tempfile::Builder::new()
        .prefix("sion-summary-")
        .suffix(".txt")
        .tempfile()
        .map_err(|e| e.to_string())?;
    prompt_file
        .write_all(prompt.as_bytes())
        .map_err(|e| e.to_string())?;
    prompt_file.flush().map_err(|e| e.to_string())?;
    let prompt_path = prompt_file.into_temp_path();

    let threads = std::thread::available_parallelism()
        .map(|n| n.get().min(6))
        .unwrap_or(4);
    let mut cmd = hidden_command(bin);
    cmd.arg("-m")
        .arg(model)
        .arg("-f")
        .arg(&prompt_path)
        .arg("-no-cnv")
        .arg("--no-display-prompt")
        .arg("--simple-io")
        .arg("-c")
        .arg("16384")
        .arg("-n")
        .arg(tokens)
        .arg("--temp")
        .arg("0.4")
        .arg("-t")
        .arg(threads.to_string());
    // The prebuilt ubuntu tarball ships libllama.so next to the binary.
    #[cfg(target_os = "linux")]
    if let Some(parent) = bin.parent() {
        cmd.env("LD_LIBRARY_PATH", parent);
    }

    log::info!(
        "[Sion][summary] {:?} stage over {} chars",
        kind,
        body.len()
    );
    let started = std::time::Instant::now();
    let out = run_bounded(cmd, job.cancelled());
    drop(prompt_path);
    let out = out?;
    let text = clean_llama_output(&out);
    log::info!(
        "[Sion][summary] {:?} stage done in {} s, {} chars",
        kind,
        started.elapsed().as_secs(),
        text.len()
    );
    if text.is_empty() {
        return Err("le modèle n'a rien produit".into());
    }
    Ok(text)
}

/// Strip the chat markers and a leading <think> block: hybrid-reasoning
/// models (Qwen3.5) may open with one even with an empty prefill.
fn clean_llama_output(out: &str) -> String {
    let raw = out.replace("<|im_end|>", "").replace("[end of text]", "");
    match (raw.find("<think>"), raw.find("</think>")) {
        (Some(a), Some(b)) if b > a => format!("{}{}", &raw[..a], &raw[b + 8..]),
        _ => raw,
    }
    .trim()
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    // Non-regression for the 40 GB OOM: a binary that streams output forever
    // on closed stdin (the b10059 llama-cli chat REPL) must be killed once
    // the capture cap is hit, instead of buffering unbounded RAM.
    #[test]
    fn run_bounded_kills_runaway_output() {
        let _test = crate::process_output::TEST_GATE.lock().unwrap();
        let mut cmd = Command::new("yes");
        cmd.arg("> ");
        let err = run_bounded(cmd, &AtomicBool::new(false)).expect_err("runaway output must fail");
        assert!(err.contains("volumineuse"), "unexpected error: {err}");
    }

    #[test]
    fn run_bounded_returns_stdout_on_success() {
        let _test = crate::process_output::TEST_GATE.lock().unwrap();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "printf 'resume ok'"]);
        assert_eq!(
            run_bounded(cmd, &AtomicBool::new(false)).unwrap(),
            "resume ok"
        );
    }

    #[test]
    fn run_bounded_reports_failure_with_stderr_tail() {
        let _test = crate::process_output::TEST_GATE.lock().unwrap();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "echo boom >&2; exit 3"]);
        let err = run_bounded(cmd, &AtomicBool::new(false)).expect_err("non-zero exit must fail");
        assert!(err.contains("boom"), "stderr tail missing: {err}");
    }

    // Closed stdin: a program that blocks reading stdin must see EOF and
    // exit immediately rather than hanging until the watchdog.
    #[test]
    fn run_bounded_closes_stdin() {
        let _test = crate::process_output::TEST_GATE.lock().unwrap();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "cat; printf done"]);
        assert_eq!(run_bounded(cmd, &AtomicBool::new(false)).unwrap(), "done");
    }

    #[test]
    fn usable_transcript_rejects_blank_text() {
        assert!(usable_transcript("").is_none());
        assert!(usable_transcript(" \n\t").is_none());
    }

    #[test]
    fn usable_transcript_keeps_the_last_characters_on_a_codepoint_boundary() {
        let transcript = format!("{}é🙂", "a".repeat(MAX_TRANSCRIPT_CHARS));
        let tail = usable_transcript(&transcript).expect("non-empty");
        assert_eq!(tail.chars().count(), MAX_TRANSCRIPT_CHARS);
        assert!(tail.ends_with("é🙂"));
        assert_eq!(tail, &transcript[transcript.len() - tail.len()..]);
    }

    #[test]
    fn usable_transcript_leaves_short_and_exact_text_untouched() {
        assert_eq!(usable_transcript("court"), Some("court"));
        let exact = "x".repeat(MAX_TRANSCRIPT_CHARS);
        assert_eq!(usable_transcript(&exact), Some(exact.as_str()));
    }

    #[test]
    fn split_transcript_chunks_keeps_short_text_as_one_chunk() {
        assert_eq!(split_transcript_chunks("court", 100), vec!["court"]);
        // Exactly at the limit: untouched, not pre-split.
        let exact = "a".repeat(100);
        assert_eq!(split_transcript_chunks(&exact, 100), vec![exact.clone()]);
        assert_eq!(exact.chars().count(), 100);
    }

    #[test]
    fn split_transcript_chunks_never_exceeds_the_char_budget() {
        let text = (0..500)
            .map(|index| format!("ligne {index} du compte-rendu"))
            .collect::<Vec<_>>()
            .join("\n");
        let chunks = split_transcript_chunks(&text, 200);
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert!(
                chunk.chars().count() <= 200,
                "chunk de {} chars",
                chunk.chars().count()
            );
        }
        // No line lost or duplicated: joining the chunks restores the input.
        assert_eq!(chunks.join("\n"), text);
    }

    #[test]
    fn split_transcript_chunks_respects_accents_and_emoji() {
        // 108 chars per line: under the budget, so every cut is a newline
        // (the over-long line case has its own test).
        let line = "décision : 🙂 emoji é è à ✅ ".repeat(4);
        let text = (0..40)
            .map(|_| line.clone())
            .collect::<Vec<_>>()
            .join("\n");
        let chunks = split_transcript_chunks(&text, 137);
        for chunk in &chunks {
            assert!(chunk.chars().count() <= 137);
            // A split never lands mid-glyph: the chunk is valid UTF-8 by
            // construction, and the char count matches its byte length.
            assert_eq!(chunk.len(), chunk.chars().map(char::len_utf8).sum::<usize>());
        }
        assert_eq!(chunks.join("\n"), text);
    }

    #[test]
    fn split_transcript_chunks_cuts_a_giant_line_on_char_boundaries() {
        let line = "é🙂a".repeat(1000); // 3000 chars, 4000 bytes
        let chunks = split_transcript_chunks(&line, 250);
        assert_eq!(chunks.len(), 12);
        for chunk in &chunks {
            assert!(chunk.chars().count() <= 250);
        }
        // A cut inside a line is not a newline: character order is preserved.
        assert_eq!(chunks.concat(), line);
        assert_eq!(chunks.concat().chars().count(), 3000);
    }

    /// Lines of `width` chars, numbered so a lost or duplicated line shows.
    fn meeting(lines: usize, width: usize) -> String {
        (0..lines)
            .map(|index| format!("{index:05} {}", "x".repeat(width - 6)))
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn staged_summary_keeps_a_short_meeting_in_one_single_pass() {
        let mut calls = Vec::new();
        let mut stages = Vec::new();
        let text = run_staged_summary(
            "court",
            100,
            80,
            3,
            |kind, body| {
                calls.push((kind, body.to_owned()));
                Ok("résumé".into())
            },
            |stage, total| stages.push((stage, total)),
            || false,
        )
        .unwrap();
        assert_eq!(text, "résumé");
        assert_eq!(calls, vec![(StageKind::Single, "court".to_owned())]);
        assert_eq!(stages, vec![(1, 1)]);
    }

    #[test]
    fn staged_summary_maps_every_chunk_then_reduces_once() {
        // 30 lines of 10 chars + newlines = 329 chars; chunks of 110 chars
        // hold 10 lines each, so 3 maps + 1 reduce.
        let transcript = meeting(30, 10);
        let mut calls = Vec::new();
        let mut stages = Vec::new();
        let text = run_staged_summary(
            &transcript,
            120,
            110,
            3,
            |kind, body| {
                calls.push((kind, body.to_owned()));
                Ok(match kind {
                    StageKind::Map => format!("note{}", calls.len()),
                    _ => "final".into(),
                })
            },
            |stage, total| stages.push((stage, total)),
            || false,
        )
        .unwrap();
        assert_eq!(text, "final");
        let kinds: Vec<_> = calls.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(
            kinds,
            vec![StageKind::Map, StageKind::Map, StageKind::Map, StageKind::Reduce]
        );
        assert_eq!(stages, vec![(1, 4), (2, 4), (3, 4), (4, 4)]);
        // Every transcript line reached exactly one map call, in order.
        let mapped = calls[..3]
            .iter()
            .map(|(_, body)| body.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(mapped, transcript);
        assert_eq!(calls[3].1, "note1\n\nnote2\n\nnote3");
    }

    #[test]
    fn staged_summary_stops_at_the_first_cancelled_stage() {
        let transcript = meeting(30, 10);
        let calls = std::cell::Cell::new(0usize);
        let result = run_staged_summary(
            &transcript,
            120,
            110,
            3,
            |_, _| {
                calls.set(calls.get() + 1);
                Ok("note".into())
            },
            |_, _| {},
            || calls.get() >= 2,
        );
        assert_eq!(result.unwrap_err(), SUMMARY_CANCELLED);
        assert_eq!(calls.get(), 2, "no call after the cancellation");
    }

    #[test]
    fn staged_summary_propagates_a_failed_stage_without_running_the_rest() {
        let transcript = meeting(30, 10);
        let mut calls = 0;
        let result = run_staged_summary(
            &transcript,
            120,
            110,
            3,
            |_, _| {
                calls += 1;
                Err("llama a échoué".to_owned())
            },
            |_, _| {},
            || false,
        );
        assert_eq!(result.unwrap_err(), "llama a échoué");
        assert_eq!(calls, 1);
    }

    #[test]
    fn staged_summary_maps_verbose_notes_again_before_reducing() {
        // Each map returns 100 chars: three notes (304 chars) overflow the
        // 120-char single pass, so they are mapped again before the reduce.
        let transcript = meeting(30, 10);
        let mut kinds = Vec::new();
        let mut reduced = String::new();
        run_staged_summary(
            &transcript,
            120,
            110,
            3,
            |kind, body| {
                kinds.push(kind);
                match kind {
                    StageKind::Reduce => {
                        reduced = body.to_owned();
                        Ok("final".into())
                    }
                    _ if body.starts_with('n') => Ok("court".into()),
                    _ => Ok("n".repeat(100)),
                }
            },
            |_, _| {},
            || false,
        )
        .unwrap();
        assert_eq!(kinds.last(), Some(&StageKind::Reduce));
        assert_eq!(kinds.iter().filter(|kind| **kind == StageKind::Reduce).count(), 1);
        assert!(kinds.iter().filter(|kind| **kind == StageKind::Map).count() > 3);
        assert!(reduced.chars().count() <= 120);
        assert!(reduced.contains("court"));
    }

    #[test]
    fn staged_summary_truncates_notes_only_after_the_last_remap() {
        // Notes never shrink: after `max_depth` extra rounds the reduce gets
        // the tail of the notes, still within one context.
        let transcript = meeting(30, 10);
        let mut maps = 0;
        let mut reduced = String::new();
        run_staged_summary(
            &transcript,
            120,
            110,
            1,
            |kind, body| {
                if kind == StageKind::Reduce {
                    reduced = body.to_owned();
                    return Ok("final".into());
                }
                maps += 1;
                Ok("n".repeat(100))
            },
            |_, _| {},
            || false,
        )
        .unwrap();
        assert_eq!(reduced.chars().count(), 120);
        assert!(maps > 3);
    }

    #[test]
    fn reduce_prompt_says_it_merges_notes_and_map_uses_the_short_budget() {
        let (prompt, tokens) = stage_prompt("fr", StageKind::Reduce, "notes");
        assert!(prompt.contains("notes partielles"));
        assert!(prompt.contains("Notes :\nnotes"));
        assert_eq!(tokens, "1200");
        let (prompt, tokens) = stage_prompt("en", StageKind::Map, "slice");
        assert!(prompt.contains("in English"));
        assert_eq!(tokens, MAP_TOKENS);
        let (prompt, _) = stage_prompt("fr", StageKind::Single, "texte");
        assert!(prompt.contains("Transcription :\ntexte"));
        assert!(prompt.ends_with("<think>\n\n</think>\n\n"));
    }

    #[test]
    fn llama_output_loses_chat_markers_and_a_think_block() {
        assert_eq!(
            clean_llama_output("<think>hmm</think>\n## Résumé<|im_end|>[end of text]"),
            "## Résumé"
        );
        assert_eq!(clean_llama_output("  texte  "), "texte");
    }

    #[test]
    fn summary_prompts_follow_the_english_prefix_only() {
        let (system, user) = summary_prompts("en-GB");
        assert!(system.contains("meeting minutes"));
        assert!(user.contains("in English"));
        let (system, user) = summary_prompts("fr");
        assert!(system.contains("comptes-rendus"));
        assert!(user.contains("en français"));
    }
}
