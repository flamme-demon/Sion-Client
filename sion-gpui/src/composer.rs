//! Persist paths and small metadata, never the bytes of all queued files.
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, time::UNIX_EPOCH};

pub const MAX_FILES: usize = 20;
pub const FALLBACK_LIMIT: u64 = 100 * 1024 * 1024;
pub const MEMORY_LIMIT: u64 = 512 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DraftFile {
    pub id: String,
    pub owner: String,
    pub path: PathBuf,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub modified_ns: Option<u128>,
    pub owned: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u64>,
    pub thumbnail: Option<PathBuf>,
}

impl DraftFile {
    pub fn placeholder(owner: String, path: PathBuf) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            mime: mime_guess::from_path(&path)
                .first_or_octet_stream()
                .to_string(),
            path,
            owner,
            size: 0,
            modified_ns: None,
            owned: false,
            width: None,
            height: None,
            duration_ms: None,
            thumbnail: None,
        }
    }
    pub fn transaction(&self) -> String {
        format!(
            "sion-gpui-file-{}-{}-{}",
            self.id,
            self.size,
            self.modified_ns.unwrap_or_default()
        )
    }
    pub fn transaction_with_caption(&self, caption: Option<&str>) -> String {
        // Fixed FNV-1a, independent of randomized process hashers or toolchain
        // changes. New verified content/caption gets a new Matrix transaction.
        let hash = caption
            .unwrap_or("")
            .bytes()
            .fold(0xcbf29ce484222325_u64, |hash, b| {
                (hash ^ u64::from(b)).wrapping_mul(0x100000001b3)
            });
        format!("{}-{hash:016x}", self.transaction())
    }
    pub fn unchanged(&self, metadata: &std::fs::Metadata) -> bool {
        metadata.is_file() && metadata.len() == self.size && modified(metadata) == self.modified_ns
    }
}

pub fn modified(metadata: &std::fs::Metadata) -> Option<u128> {
    metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_nanos())
}

#[derive(Clone, Debug, PartialEq)]
pub enum FileStage {
    Preparing,
    Ready,
    Sending,
    Error(String),
}

/// Only local, explicit file URIs count as attachments. Plain paths and web
/// URLs remain text, including multiline source code pasted into the editor.
pub fn file_uris(text: &str) -> Option<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for line in text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
    {
        if matches!(line, "copy" | "cut") && paths.is_empty() {
            continue;
        }
        let url = reqwest::Url::parse(line).ok()?;
        if url.scheme() != "file"
            || url
                .host_str()
                .is_some_and(|h| h != "localhost" && !h.is_empty())
        {
            return None;
        }
        let path = url.to_file_path().ok()?;
        if !path.is_absolute() {
            return None;
        }
        if paths.len() <= MAX_FILES && !paths.contains(&path) {
            paths.push(path);
        }
    }
    (!paths.is_empty()).then_some(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_clipboards_preserve_local_paths_but_do_not_consume_code_or_remote_uris() {
        let paths = file_uris("copy\nfile:///tmp/une%20image.png\r\nfile:///tmp/%C3%A9t%C3%A9.pdf\nfile:///tmp/une%20image.png").unwrap();
        assert_eq!(
            paths,
            vec![
                PathBuf::from("/tmp/une image.png"),
                PathBuf::from("/tmp/été.pdf")
            ]
        );
        for text in [
            "/tmp/image.png",
            "https://sion.test/photo.png",
            "file://remote/secret",
            "file:///tmp/a\nlet x = 1;",
            "# notes\nBonjour",
            "copy",
        ] {
            assert!(file_uris(text).is_none(), "{text}");
        }
        let many = (0..40)
            .map(|i| format!("file:///tmp/{i}.txt\n"))
            .collect::<String>();
        assert_eq!(file_uris(&many).unwrap().len(), MAX_FILES + 1);
        assert!(file_uris(&(many + "let source_code = true;")).is_none());
    }
    #[test]
    fn queued_files_reject_changes_and_keep_the_same_matrix_transaction_on_retry() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("notes.txt");
        std::fs::write(&path, b"premier").unwrap();
        let mut file = DraftFile::placeholder("@one:test".into(), path.clone());
        let metadata = std::fs::metadata(&path).unwrap();
        file.size = metadata.len();
        file.modified_ns = modified(&metadata);
        assert!(file.unchanged(&metadata));
        let restored: DraftFile =
            serde_json::from_str(&serde_json::to_string(&file).unwrap()).unwrap();
        assert_eq!(file.transaction(), restored.transaction());
        assert_eq!(
            file.transaction_with_caption(Some("Légende")),
            restored.transaction_with_caption(Some("Légende"))
        );
        assert_ne!(
            file.transaction_with_caption(Some("Légende")),
            file.transaction_with_caption(Some("Nouvelle légende"))
        );
        std::fs::write(&path, b"autre contenu").unwrap();
        let metadata = std::fs::metadata(path).unwrap();
        assert!(!restored.unchanged(&metadata));
        file.size = metadata.len();
        file.modified_ns = modified(&metadata);
        assert_ne!(file.transaction(), restored.transaction());
    }
}
