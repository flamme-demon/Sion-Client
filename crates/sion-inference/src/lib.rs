//! Local TTS and meeting summaries shared by native desktop interfaces.
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
pub mod asr_assets;
mod inference_job;
pub mod meme_prepare;
mod process_output;
pub mod summarize;
pub mod tts;

#[derive(Clone)]
pub struct Context {
    directory: PathBuf,
    asset_roots: Vec<PathBuf>,
    progress: Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>,
}
impl Context {
    pub fn new(
        directory: PathBuf,
        progress: impl Fn(&str, serde_json::Value) + Send + Sync + 'static,
    ) -> Self {
        Self {
            directory,
            asset_roots: Vec::new(),
            progress: Arc::new(progress),
        }
    }
    pub fn data_dir(&self) -> Result<PathBuf, String> {
        Ok(self.directory.clone())
    }
    /// Additional existing asset locations. Downloads and deletion always
    /// target data_dir; the fallback locations are read-only.
    pub fn with_asset_roots(mut self, roots: Vec<PathBuf>) -> Self {
        self.asset_roots = roots.into_iter().filter(|p| p != &self.directory).collect();
        self
    }
    pub fn asset_dirs(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(self.directory.as_path())
            .chain(self.asset_roots.iter().map(PathBuf::as_path))
    }
    pub fn emit(&self, event: &str, payload: impl serde::Serialize) -> Result<(), String> {
        (self.progress)(
            event,
            serde_json::to_value(payload).map_err(|error| error.to_string())?,
        );
        Ok(())
    }
}
pub fn shutdown() {
    process_output::shutdown();
}

/// Own a bounded media subprocess, including cancellation before dispatch.
pub struct MediaJob(inference_job::InferenceJob);
impl MediaJob {
    /// Stream machine-readable progress without retaining unbounded output.
    pub fn run_observed(
        &self,
        command: &mut std::process::Command,
        timeout: std::time::Duration,
        stdout_limit: usize,
        observer: impl FnMut(&[u8]) + Send + 'static,
    ) -> Result<std::process::Output, String> {
        self.0.ensure_active()?;
        process_output::output_observed(
            command,
            timeout,
            self.0.cancelled(),
            stdout_limit,
            Box::new(observer),
        )
    }
    pub fn ensure_active(&self) -> Result<(), String> {
        self.0.ensure_active()
    }
    /// Flag the module polls while it works inside the process, so a
    /// cancellation reaches a native conversion as fast as it reached the
    /// former subprocess.
    pub fn cancellation(&self) -> &std::sync::atomic::AtomicBool {
        self.0.cancelled()
    }
    pub fn reserve(request: String) -> Result<Self, String> {
        inference_job::reserve(inference_job::Engine::Media, Some(request)).map(Self)
    }
    pub fn run(
        &self,
        command: &mut std::process::Command,
        timeout: std::time::Duration,
        stdout_limit: usize,
    ) -> Result<std::process::Output, String> {
        self.0.ensure_active()?;
        process_output::output_with_limits(
            command,
            timeout,
            self.0.cancelled(),
            stdout_limit,
            64 * 1024,
        )
    }
}
pub fn cancel_media(request: String) {
    inference_job::cancel(inference_job::Engine::Media, request);
}

/// Bounded decoding that is stopped with the application's process registry.
/// Playback has its own concurrency limit and must not reserve the import slot.
pub fn decode_media(
    command: &mut std::process::Command,
    timeout: std::time::Duration,
    stdout_limit: usize,
) -> Result<std::process::Output, String> {
    process_output::output_with_limits(
        command,
        timeout,
        &std::sync::atomic::AtomicBool::new(false),
        stdout_limit,
        64 * 1024,
    )
}

fn hidden_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

fn find_file(directory: &Path, name: &str) -> Option<PathBuf> {
    // Do not follow symlink directories or recurse forever through a malformed
    // unpacked engine directory.
    fn search(directory: &Path, name: &str, depth: usize) -> Option<PathBuf> {
        if depth > 8 {
            return None;
        }
        let entries = std::fs::read_dir(directory).ok()?;
        let mut children = vec![];
        for entry in entries.flatten() {
            let kind = entry.file_type().ok()?;
            if kind.is_dir() {
                children.push(entry.path());
            } else if kind.is_file() && entry.file_name() == name {
                return Some(entry.path());
            }
        }
        children
            .into_iter()
            .find_map(|child| search(&child, name, depth + 1))
    }
    search(directory, name, 0)
}
