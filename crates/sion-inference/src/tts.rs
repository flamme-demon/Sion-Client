//! Generated voices: local voice cloning through audio.cpp.
//!
//! One engine (`audiocpp_cli`, ggml) runs several families of TTS models. The
//! model is chosen as for transcription, and the engine and models are
//! downloaded on demand into `<app-data>`; nothing is bundled (a model weighs 4
//! to 7 GB).
//!
//! The flow is offline on purpose: a WAV is produced from a reference excerpt
//! and a text, then follows the usual path of the soundboard. Nobody waits
//! live, so the generation time (~10-20 s) does not matter.
//!
//! Two traps are encoded in the catalog rather than left to the caller:
//! - Chatterbox defaults to `--language en` and then reads French with an
//!   English accent; the language must be given.
//! - Higgs and Qwen3 require `--reference-text`, the exact transcript of the
//!   excerpt. Chatterbox does without (it only encodes the timbre).
//!
//! Upstream only publishes the binary for Windows. On Linux and macOS it has to
//! be compiled (CMake + Ninja + `spirv-headers` for Vulkan), hence the manual
//! path picker.

#![cfg(not(target_os = "android"))]

use crate::inference_job::{self, Engine, InferenceJob};
use std::io::Write;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::{Context, hidden_command};

/// A TTS model that can be installed. The two capability flags spare the caller
/// and the interface from knowing each family.
struct TtsModel {
    /// Stable identifier, stored in the settings.
    id: &'static str,
    /// Value given to `--family`.
    family: &'static str,
    /// Value given to `--task`: `clon` for Chatterbox, `tts` for the others.
    task: &'static str,
    /// Hugging Face repository.
    repo: &'static str,
    /// Installation folder under `<app-data>/tts-models/`.
    dir: &'static str,
    /// Files to fetch: (remote path in the repository, local path). They differ
    /// when the repository prefixes its files (Higgs).
    files: &'static [(&'static str, &'static str)],
    /// Path given to `--model`: the folder, or one file.
    model_arg: Option<&'static str>,
    /// The family requires the exact transcript of the reference excerpt.
    needs_reference_text: bool,
    /// The family must be told the language (its default does not fit).
    needs_language: bool,
    /// Approximate size, shown before downloading.
    size_mb: u64,
}

/// Catalog. The file lists follow the `model_specs/<family>.json` of audio.cpp,
/// which sometimes requires variants that look superfluous: Chatterbox loads
/// all THREE T3 (English, multilingual v2 AND v3), and fails to load without
/// one of them.
const MODELS: &[TtsModel] = &[
    TtsModel {
        id: "chatterbox",
        family: "chatterbox",
        task: "clon",
        repo: "ResembleAI/chatterbox",
        dir: "chatterbox",
        files: &[
            ("tokenizer.json", "tokenizer.json"),
            (
                "grapheme_mtl_merged_expanded_v1.json",
                "grapheme_mtl_merged_expanded_v1.json",
            ),
            ("Cangjie5_TC.json", "Cangjie5_TC.json"),
            ("conds.pt", "conds.pt"),
            ("ve.safetensors", "ve.safetensors"),
            ("s3gen.safetensors", "s3gen.safetensors"),
            ("t3_cfg.safetensors", "t3_cfg.safetensors"),
            ("t3_mtl23ls_v2.safetensors", "t3_mtl23ls_v2.safetensors"),
            ("t3_mtl23ls_v3.safetensors", "t3_mtl23ls_v3.safetensors"),
        ],
        model_arg: None,
        needs_reference_text: false,
        needs_language: true,
        size_mb: 7000,
    },
    TtsModel {
        id: "higgs_v3",
        family: "higgs_audio_tts",
        task: "tts",
        repo: "audio-cpp/audio.cpp-gguf",
        dir: "Higgs-Audio-v3-TTS-4B-GGUF",
        // Self-contained package: the GGUF embeds tokenizer and metadata. The
        // repository prefixes its files; they are flattened when installed.
        files: &[(
            "Higgs-Audio-v3-TTS-4B-GGUF/higgs-audio-v3-tts-4b-q8_0.gguf",
            "higgs-audio-v3-tts-4b-q8_0.gguf",
        )],
        model_arg: Some("higgs-audio-v3-tts-4b-q8_0.gguf"),
        needs_reference_text: true,
        needs_language: false,
        size_mb: 4800,
    },
    TtsModel {
        id: "qwen3_tts",
        family: "qwen3_tts",
        task: "tts",
        repo: "Qwen/Qwen3-TTS-12Hz-1.7B-Base",
        dir: "Qwen3-TTS-12Hz-1.7B-Base",
        files: &[
            ("config.json", "config.json"),
            ("generation_config.json", "generation_config.json"),
            ("merges.txt", "merges.txt"),
            ("model.safetensors", "model.safetensors"),
            ("preprocessor_config.json", "preprocessor_config.json"),
            ("tokenizer_config.json", "tokenizer_config.json"),
            ("vocab.json", "vocab.json"),
            (
                "speech_tokenizer/config.json",
                "speech_tokenizer/config.json",
            ),
            (
                "speech_tokenizer/configuration.json",
                "speech_tokenizer/configuration.json",
            ),
            (
                "speech_tokenizer/model.safetensors",
                "speech_tokenizer/model.safetensors",
            ),
            (
                "speech_tokenizer/preprocessor_config.json",
                "speech_tokenizer/preprocessor_config.json",
            ),
        ],
        model_arg: None,
        needs_reference_text: true,
        needs_language: false,
        size_mb: 4100,
    },
];

fn find_model(id: &str) -> Option<&'static TtsModel> {
    MODELS.iter().find(|m| m.id == id)
}

/// Description of a model for the interface (catalog + installation state).
#[derive(serde::Serialize)]
pub struct TtsModelInfo {
    pub id: String,
    pub family: String,
    pub size_mb: u64,
    pub needs_reference_text: bool,
    pub installed: bool,
    pub path: Option<String>,
}

fn models_root(app: &Context) -> Option<std::path::PathBuf> {
    Some(app.data_dir().ok()?.join("tts-models"))
}

fn model_dir(app: &Context, m: &TtsModel) -> Option<std::path::PathBuf> {
    Some(models_root(app)?.join(m.dir))
}

/// A model is installed when ALL its files are there. An interrupted download
/// leaves a partial folder that audio.cpp would refuse with an obscure error;
/// reporting it as missing is better.
fn model_installed(app: &Context, m: &TtsModel) -> bool {
    installed_model_dir(app, m).is_some()
}
fn installed_model_dir(app: &Context, m: &TtsModel) -> Option<std::path::PathBuf> {
    app.asset_dirs()
        .map(|root| root.join("tts-models").join(m.dir))
        .find(|dir| m.files.iter().all(|(_, local)| dir.join(local).is_file()))
}

pub fn list_tts_models(app: Context) -> Vec<TtsModelInfo> {
    MODELS
        .iter()
        .map(|m| TtsModelInfo {
            id: m.id.to_string(),
            family: m.family.to_string(),
            size_mb: m.size_mb,
            needs_reference_text: m.needs_reference_text,
            installed: model_installed(&app, m),
            path: installed_model_dir(&app, m).map(|dir| dir.to_string_lossy().into_owned()),
        })
        .collect()
}

// ─────────────────────────────────────────────────────────────────────────
// Moteur audio.cpp

fn engine_dir(app: &Context) -> Option<std::path::PathBuf> {
    Some(app.data_dir().ok()?.join("bin").join("audiocpp"))
}

fn engine_bin_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "audiocpp_cli.exe"
    } else {
        "audiocpp_cli"
    }
}

/// Does the binary answer? Probed with `--help`: the CLI has no `--version` and
/// would exit with an error.
fn engine_runs(bin: &std::path::Path, cancel: &AtomicBool) -> bool {
    crate::process_output::output(
        hidden_command(bin).arg("--help"),
        Duration::from_secs(10),
        cancel,
    )
    .map(|o| {
        o.status.success()
            || String::from_utf8_lossy(&o.stdout).contains("--task")
            || String::from_utf8_lossy(&o.stderr).contains("--task")
    })
    .unwrap_or(false)
}

/// Path of the engine: the one chosen by hand first (Linux and macOS have no
/// upstream binary), otherwise the managed installation.
pub async fn detect_tts_engine(app: Context, custom_path: Option<String>) -> Option<String> {
    tokio::task::spawn_blocking(move || detect_engine(&app, custom_path, &AtomicBool::new(false)))
        .await
        .ok()
        .flatten()
}

fn detect_engine(
    app: &Context,
    custom_path: Option<String>,
    cancel: &AtomicBool,
) -> Option<String> {
    if let Some(p) = custom_path.filter(|p| !p.is_empty()) {
        let path = std::path::PathBuf::from(&p);
        if path.exists() && engine_runs(&path, cancel) {
            return Some(p);
        }
    }
    app.asset_dirs().find_map(|root| {
        let bin = crate::find_file(&root.join("bin/audiocpp"), engine_bin_name())?;
        engine_runs(&bin, cancel).then(|| bin.to_string_lossy().into_owned())
    })
}

/// `model_specs/` folder of a given binary.
///
/// audio.cpp reads the description of each family there (required files, tensor
/// prefixes). Only GGUF models embed their spec; the safetensors ones
/// (Chatterbox, Qwen3) fail without it on `model spec not found for family
/// '…'`.
///
/// The search goes up from the binary because it sits at different depths:
/// `build/bin/audiocpp_cli` with `model_specs/` at the root of the repository
/// (local build), or side by side in the release archive.
fn model_specs_dir(bin: &std::path::Path) -> Option<std::path::PathBuf> {
    let mut cur = bin.parent()?;
    for _ in 0..4 {
        let candidate = cur.join("model_specs");
        if candidate.is_dir() {
            return Some(candidate);
        }
        cur = cur.parent()?;
    }
    None
}

/// Native picker for a self-compiled `audiocpp_cli`.
pub async fn pick_tts_engine_path() -> Option<String> {
    rfd::AsyncFileDialog::new()
        .set_title("Sélectionner audiocpp_cli")
        .pick_file()
        .await
        .map(|h| h.path().to_string_lossy().to_string())
}

/// Tag of the Sion release that hosts the engine.
///
/// Fixed on purpose and distinct from application releases: pointing at
/// `/releases/latest/` would mean attaching 76 MB again to each version of
/// Sion.
///
/// To update it: run the `audiocpp.yml` workflow on a new audio.cpp tag,
/// publish an `audiocpp-<version>` release, then change this constant.
const ENGINE_RELEASE_TAG: &str = "audiocpp-0.4.2";

/// Archive to fetch for the platform.
///
/// Windows comes straight from upstream. Linux and macOS come from a dedicated
/// Sion release, filled by the `audiocpp.yml` workflow, which also includes the
/// `model_specs/` needed by safetensors models.
fn engine_archive_url() -> Option<(String, bool)> {
    let sion = |asset: &str| {
        format!(
            "https://github.com/flamme-demon/Sion-Client/releases/download/{ENGINE_RELEASE_TAG}/{asset}"
        )
    };
    if cfg!(target_os = "windows") {
        Some((
            "https://github.com/0xShug0/audio.cpp/releases/latest/download/audiocpp-windows-cpu-balance.zip".to_string(),
            true,
        ))
    } else if cfg!(target_os = "linux") {
        Some((sion("audiocpp-linux-x64-vulkan.tar.gz"), false))
    } else if cfg!(target_os = "macos") {
        Some((sion("audiocpp-macos-arm64-metal.tar.gz"), false))
    } else {
        None
    }
}

/// Fetches the engine. Without a published build for the platform, audio.cpp
/// can still be compiled and its binary chosen with `pick_tts_engine_path`.
pub async fn download_tts_engine(app: Context) -> Result<String, String> {
    let (url, is_zip) = engine_archive_url().ok_or(
        "aucun build audio.cpp pour cette plateforme — compilez-le puis \
         sélectionnez audiocpp_cli avec le bouton Parcourir",
    )?;
    let dir = engine_dir(&app).ok_or("app-data indisponible")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let _ = app.emit("tts-engine-progress", 0u64);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3600))
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent("Mozilla/5.0 (Sion TTS installer)")
        .build()
        .map_err(|e| e.to_string())?;
    let mut resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!(
            "HTTP {} — build indisponible pour cette plateforme",
            resp.status()
        ));
    }
    let total = resp.content_length();
    let archive = dir.join(if is_zip {
        "engine.zip"
    } else {
        "engine.tar.gz"
    });
    let mut out = std::fs::File::create(&archive).map_err(|e| e.to_string())?;
    let mut got: u64 = 0;
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        out.write_all(&chunk).map_err(|e| e.to_string())?;
        got += chunk.len() as u64;
        if let Some(t) = total.filter(|t| *t > 0) {
            let _ = app.emit("tts-engine-progress", got * 90 / t);
        }
    }
    drop(out);

    // Extraction uses the same owned process tree as inference and probes.
    let mut cmd = if is_zip {
        let mut cmd = hidden_command("powershell");
        cmd.args([
            "-NoProfile",
            "-Command",
            &format!(
                "Expand-Archive -Force -LiteralPath '{}' -DestinationPath '{}'",
                archive.display().to_string().replace('\'', "''"),
                dir.display().to_string().replace('\'', "''")
            ),
        ]);
        cmd
    } else {
        let mut cmd = hidden_command("tar");
        cmd.arg("-xzf").arg(&archive).arg("-C").arg(&dir);
        cmd
    };
    let status = tokio::task::spawn_blocking(move || {
        crate::process_output::output(&mut cmd, Duration::from_secs(120), &AtomicBool::new(false))
    })
    .await
    .map_err(|e| e.to_string())??
    .status;
    let _ = std::fs::remove_file(&archive);
    if !status.success() {
        return Err("décompression échouée".into());
    }
    // Some extraction tools drop the executable bit.
    #[cfg(unix)]
    if let Some(bin) = crate::find_file(&dir, engine_bin_name()) {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&bin) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o111);
            let _ = std::fs::set_permissions(&bin, perms);
        }
    }
    let _ = app.emit("tts-engine-progress", 100u64);

    let bin =
        crate::find_file(&dir, engine_bin_name()).ok_or("binaire introuvable après extraction")?;
    Ok(bin.to_string_lossy().into_owned())
}

// --- Models ---

/// Downloads all the files of a model. Progress is weighted by the number of
/// files, which is enough: one file dominates each model, and weighting by size
/// would cost a HEAD per file.
pub async fn download_tts_model(app: Context, model: String) -> Result<String, String> {
    let m = find_model(&model).ok_or("modèle inconnu")?;
    if let Some(dir) = installed_model_dir(&app, m) {
        return Ok(dir.to_string_lossy().into_owned());
    }
    let dir = model_dir(&app, m).ok_or("app-data indisponible")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(7200))
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent("Mozilla/5.0 (Sion TTS installer)")
        .build()
        .map_err(|e| e.to_string())?;

    let n = m.files.len() as u64;
    let _ = app.emit("tts-model-progress", 0u64);
    for (i, (remote, local)) in m.files.iter().enumerate() {
        let dest = dir.join(local);
        if dest.exists() {
            continue;
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let url = format!("https://huggingface.co/{}/resolve/main/{remote}", m.repo);
        let mut resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("{remote}: HTTP {}", resp.status()));
        }
        let total = resp.content_length();
        // .part then rename: an interrupted download never leaves a truncated
        // file that `model_installed` would count as present.
        let part = dir.join(format!("{local}.part"));
        if let Some(parent) = part.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut got: u64 = 0;
        while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
            out.write_all(&chunk).map_err(|e| e.to_string())?;
            got += chunk.len() as u64;
            if let Some(t) = total.filter(|t| *t > 0) {
                let done = i as u64 * 100 + got * 100 / t;
                let _ = app.emit("tts-model-progress", (done / n).min(99));
            }
        }
        drop(out);
        std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("tts-model-progress", 100u64);
    Ok(dir.to_string_lossy().into_owned())
}

// --- Generation ---

/// A generation takes ~10-20 s on a GPU and much longer on a CPU with a long
/// text. 15 min leaves a comfortable margin.
const TTS_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// audio.cpp writes little to stdout; beyond this it is looping.
const TTS_MAX_OUTPUT: usize = 1024 * 1024;

/// Bound output and lifetime, then reap the entire process tree before retrying.
fn run_bounded(mut cmd: std::process::Command, cancel: &AtomicBool) -> Result<String, String> {
    let out = crate::process_output::output_with_limits(
        &mut cmd,
        TTS_TIMEOUT,
        cancel,
        TTS_MAX_OUTPUT,
        4096,
    )?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!(
            "audiocpp a échoué ({}): {}",
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Did the generation stop because it never concluded?
///
/// The model must emit an end-of-clip mark, and sometimes never does and hits
/// its token limit. It is random: texts of 143 and 399 characters that failed
/// once then worked. Nothing tells beforehand which text will get stuck; only
/// another attempt answers.
fn is_runaway(err: &str) -> bool {
    err.contains("before EOC") || err.contains("reached max_tokens")
}

/// Did the failure come from a lack of GPU memory? ggml reports the failed
/// Vulkan/CUDA allocation under several labels, depending on the stage that
/// gives up; all are recognised.
fn is_gpu_oom(err: &str) -> bool {
    const MARKERS: [&str; 4] = [
        "ErrorOutOfDeviceMemory",
        "failed to allocate",
        "out of memory",
        "OutOfDeviceMemory",
    ];
    MARKERS.iter().any(|m| err.contains(m))
}

/// Chosen here rather than with `--backend best`: the Vulkan probe is already
/// the one used by summaries, and an explicit backend keeps the logs readable.
fn backend() -> &'static str {
    if crate::summarize::host_has_vulkan() {
        "vulkan"
    } else {
        "cpu"
    }
}

/// Generates a WAV from a reference excerpt and a text, on the blocking pool.
///
/// `reference_text` is only used by the families that require it. Its absence
/// for Higgs/Qwen3 is an explicit error: a wrong `--reference-text` makes those
/// models drift silently.
pub async fn tts_generate(
    app: Context,
    model: String,
    text: String,
    voice_ref: String,
    reference_text: Option<String>,
    language: Option<String>,
    engine_path: Option<String>,
    request_id: Option<String>,
) -> Result<String, String> {
    let job = inference_job::reserve(Engine::Tts, request_id)?;
    tokio::task::spawn_blocking(move || {
        generate(
            app,
            model,
            text,
            voice_ref,
            reference_text,
            language,
            engine_path,
            job,
        )
    })
    .await
    .map_err(|e| format!("tâche interrompue: {e}"))?
}

pub fn cancel_tts_generation(request_id: String) {
    inference_job::cancel(Engine::Tts, request_id);
}

fn generate(
    app: Context,
    model: String,
    text: String,
    voice_ref: String,
    reference_text: Option<String>,
    language: Option<String>,
    engine_path: Option<String>,
    job: InferenceJob,
) -> Result<String, String> {
    job.ensure_active()?;
    let m = find_model(&model).ok_or("modèle inconnu")?;
    if text.trim().is_empty() {
        return Err("texte vide".into());
    }
    if !std::path::Path::new(&voice_ref).exists() {
        return Err("extrait de référence introuvable".into());
    }
    let ref_text = reference_text.unwrap_or_default();
    if m.needs_reference_text && ref_text.trim().is_empty() {
        return Err(format!(
            "{} exige la transcription exacte de l'extrait de référence",
            m.id
        ));
    }

    let engine = detect_engine(&app, engine_path, job.cancelled()).ok_or(
        "moteur audio.cpp introuvable — installez-le ou indiquez son chemin dans les réglages",
    )?;
    if !model_installed(&app, m) {
        return Err(format!("modèle {} non installé", m.id));
    }
    let dir = installed_model_dir(&app, m).ok_or("app-data indisponible")?;
    let model_arg = match m.model_arg {
        Some(f) => dir.join(f),
        None => dir.clone(),
    };

    let out_path = app.data_dir().map_err(|e| e.to_string())?.join("tts-out");
    std::fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
    let out_file = out_path.join(format!(
        "tts-{}.wav",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));

    // Builds the command for a backend: it may run again on the CPU when the
    // GPU lacks memory.
    let build = |backend: &str| {
        let mut cmd = hidden_command(&engine);
        cmd.args(["--task", m.task, "--family", m.family]);
        cmd.arg("--model").arg(&model_arg);
        cmd.args(["--backend", backend]);
        cmd.arg("--text").arg(&text);
        cmd.arg("--voice-ref").arg(&voice_ref);
        cmd.arg("--out").arg(&out_file);
        // Required by the safetensors families (Chatterbox, Qwen3). GGUF files
        // embed their spec, hence no error when the folder is missing.
        if let Some(specs) = model_specs_dir(std::path::Path::new(&engine)) {
            cmd.arg("--model-spec-override").arg(specs);
        }
        if m.needs_language {
            cmd.args(["--language", language.as_deref().unwrap_or("fr")]);
        }
        if m.needs_reference_text {
            cmd.arg("--reference-text").arg(&ref_text);
        }
        // Our builds link ggml and onnxruntime statically, but the upstream
        // archives (Windows) ship DLLs next to the binary, and a chosen binary
        // may be a dynamic build.
        #[cfg(not(target_os = "windows"))]
        if let Some(parent) = std::path::Path::new(&engine).parent() {
            cmd.env("LD_LIBRARY_PATH", parent);
        }
        cmd
    };

    let first = backend();
    log::info!("[Sion][tts] génération {} sur {}", m.id, first);
    let cmd = build(first);
    let mut stdout = run_bounded(cmd, job.cancelled());

    // A GPU failure is NOT about free memory. These models ask for ~1 GB in one
    // piece in the heap that is both DEVICE_LOCAL and HOST_VISIBLE, the BAR
    // window, limited to 256 MB without Resizable BAR, as on the whole Turing
    // generation. Seen on an RTX 2080 Ti with 7.3 GB free. So it runs again on
    // the CPU, slower but offline anyway.
    //
    // A generation that never concludes runs again unchanged: sampling is
    // random, and no known setting avoids it.
    if let Err(err) = &stdout {
        if is_runaway(err) {
            log::warn!("[Sion][tts] génération sans marque de fin — nouvelle tentative");
            let cmd = build(first);
            stdout = run_bounded(cmd, job.cancelled());
        }
    }

    if first != "cpu" {
        if let Err(err) = &stdout {
            if is_gpu_oom(err) {
                log::warn!("[Sion][tts] VRAM insuffisante — nouvelle tentative sur CPU");
                // Tells the interface: the generation will take much longer,
                // and an unexplained wait looks like a freeze.
                let _ = app.emit("tts-cpu-fallback", ());
                let cmd = build("cpu");
                stdout = run_bounded(cmd, job.cancelled());
            }
        }
    }
    let stdout = match stdout {
        Ok(out) => out,
        Err(err) => {
            let _ = std::fs::remove_file(&out_file);
            return Err(err);
        }
    };
    if let Err(err) = job.ensure_active() {
        let _ = std::fs::remove_file(&out_file);
        return Err(err);
    }
    if !out_file.exists() {
        return Err(format!(
            "aucun fichier produit — sortie: {}",
            stdout.lines().last().unwrap_or("(vide)")
        ));
    }
    Ok(out_file.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_assets_require_a_complete_model_and_keep_deletion_in_the_native_profile() {
        let native = tempfile::tempdir().unwrap();
        let previous = tempfile::tempdir().unwrap();
        let context = Context::new(native.path().into(), |_, _| {})
            .with_asset_roots(vec![previous.path().into()]);
        let model = find_model("qwen3_tts").unwrap();
        let directory = previous.path().join("tts-models").join(model.dir);
        std::fs::create_dir_all(&directory).unwrap();
        for (_, name) in &model.files[..model.files.len() - 1] {
            let path = directory.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"fixture").unwrap();
        }
        assert!(!model_installed(&context, model));
        let missing = directory.join(model.files.last().unwrap().1);
        std::fs::create_dir_all(missing.parent().unwrap()).unwrap();
        std::fs::write(&missing, b"fixture").unwrap();
        let info = list_tts_models(context.clone())
            .into_iter()
            .find(|model| model.id == "qwen3_tts")
            .unwrap();
        assert!(info.installed);
        assert_eq!(info.path, Some(directory.to_string_lossy().into_owned()));
        assert!(!native.path().join("tts-models").exists());
        assert_eq!(std::fs::read(missing).unwrap(), b"fixture");
    }

    #[test]
    fn catalogue_ids_uniques() {
        let mut ids: Vec<&str> = MODELS.iter().map(|m| m.id).collect();
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "deux modèles partagent le même id");
    }

    #[test]
    fn find_model_resout_le_catalogue() {
        assert!(find_model("chatterbox").is_some());
        assert!(find_model("higgs_v3").is_some());
        assert!(find_model("qwen3_tts").is_some());
        assert!(find_model("inexistant").is_none());
    }

    /// Chatterbox only encodes the timbre: asking for a transcript would be
    /// useless. Higgs and Qwen3 depend on it.
    #[test]
    fn capacites_par_famille() {
        let cb = find_model("chatterbox").unwrap();
        assert!(!cb.needs_reference_text);
        assert!(cb.needs_language, "défaut --language en → accent anglais");
        assert!(find_model("higgs_v3").unwrap().needs_reference_text);
        assert!(find_model("qwen3_tts").unwrap().needs_reference_text);
    }

    /// A single-file model points `--model` at the file, a multi-file model at
    /// its folder.
    #[test]
    fn model_arg_coherent_avec_les_fichiers() {
        for m in MODELS {
            if m.files.len() == 1 {
                assert!(
                    m.model_arg.is_some(),
                    "{} : fichier unique sans model_arg",
                    m.id
                );
            } else {
                assert!(
                    m.model_arg.is_none(),
                    "{} : dossier mais model_arg défini",
                    m.id
                );
            }
        }
    }

    /// Local build (`build/bin/audiocpp_cli` + `model_specs/` at the root) and
    /// release archive (side by side).
    #[test]
    fn model_specs_trouve_les_deux_dispositions() {
        let tmp = std::env::temp_dir().join(format!("sion-tts-spec-{}", std::process::id()));
        let repo = tmp.join("repo");
        std::fs::create_dir_all(repo.join("build").join("bin")).unwrap();
        std::fs::create_dir_all(repo.join("model_specs")).unwrap();
        let deep = repo.join("build").join("bin").join("audiocpp_cli");
        std::fs::write(&deep, b"").unwrap();
        assert_eq!(model_specs_dir(&deep), Some(repo.join("model_specs")));

        let flat = repo.join("audiocpp_cli");
        std::fs::write(&flat, b"").unwrap();
        assert_eq!(model_specs_dir(&flat), Some(repo.join("model_specs")));

        let orphan = tmp.join("ailleurs");
        std::fs::create_dir_all(&orphan).unwrap();
        let bin = orphan.join("audiocpp_cli");
        std::fs::write(&bin, b"").unwrap();
        assert_eq!(
            model_specs_dir(&bin),
            None,
            "ne doit pas remonter indéfiniment"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Messages collected on an RTX 2080 Ti, COMPLETE as `run_bounded` builds
    /// them: `tts_generate` looks at them to decide.
    #[test]
    fn oom_gpu_reconnu_sur_les_erreurs_reelles() {
        let higgs = "audiocpp a échoué (1): ggml_vulkan: Found 1 Vulkan devices: \
            ggml_vulkan: 0 = NVIDIA GeForce RTX 2080 Ti (NVIDIA) | uma: 0 | fp16: 1 \
            ggml_vulkan: Device memory allocation of size 1071755264 failed. \
            ggml_vulkan: vk::Device::allocateMemory: ErrorOutOfDeviceMemory \
            alloc_tensor_range: failed to allocate Vulkan0 buffer of size 1071755264 \
            audiocpp_cli failed: failed to allocate Higgs TTS AR prefill graph";
        let qwen = "audiocpp a échoué (1): ggml_vulkan: Device memory allocation of \
            size 1476034560 failed. ggml_vulkan: vk::Device::allocateMemory: \
            ErrorOutOfDeviceMemory ggml_gallocr_reserve_n_impl: failed to allocate \
            Vulkan0 buffer of size 3233301504 \
            audiocpp_cli failed: failed to allocate Qwen3 speech decoder graph";
        assert!(is_gpu_oom(higgs));
        assert!(is_gpu_oom(qwen));
    }

    /// An ordinary failure must not trigger a second attempt: it would cost a
    /// whole CPU generation for nothing.
    #[test]
    fn oom_gpu_ne_confond_pas_les_autres_echecs() {
        assert!(!is_gpu_oom(
            "audiocpp a échoué (1): invalid WAV RIFF header"
        ));
        assert!(!is_gpu_oom("model spec not found for family 'qwen3_tts'"));
        assert!(!is_gpu_oom("génération interrompue (délai dépassé)"));
    }

    /// Message collected on a machine with two Radeon cards, where the same
    /// generation had worked a few minutes earlier.
    #[test]
    fn non_terminaison_reconnue() {
        assert!(is_runaway(
            "audiocpp a échoué (1): ggml_vulkan: Found 2 Vulkan devices: \
             audiocpp_cli failed: Higgs TTS generation reached max_tokens before EOC"
        ));
    }

    /// Running again unchanged would fail the same way when VRAM is short: the
    /// CPU is the answer there.
    #[test]
    fn non_terminaison_ne_recouvre_pas_les_autres_echecs() {
        assert!(!is_runaway(
            "vk::Device::allocateMemory: ErrorOutOfDeviceMemory"
        ));
        assert!(!is_runaway(
            "audiocpp a échoué (1): invalid WAV RIFF header"
        ));
    }

    #[test]
    fn aucun_chemin_local_absolu_ni_remontant() {
        for m in MODELS {
            for (_, local) in m.files {
                assert!(!local.starts_with('/'), "{}: {local} absolu", m.id);
                assert!(!local.contains(".."), "{}: {local} remonte", m.id);
            }
        }
    }
}
