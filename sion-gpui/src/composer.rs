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
    /// Compression locale en cours, avec son avancement (0 à 100).
    Compressing(u8),
    Ready,
    Sending,
    Error(String),
}

/// Façon de faire passer une pièce jointe trop lourde sous la limite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compression {
    /// Conversion AV1 visée sous la limite (perte de qualité).
    Video,
    /// Définition réduite puis JPEG (perte de définition).
    Image,
    /// Archive `.zip`, sans perte.
    Archive,
}

/// Pièce jointe refusée car trop lourde : sa taille, la limite du serveur et
/// la compression qu'on peut proposer.
#[derive(Clone, Debug, PartialEq)]
pub struct Oversize {
    pub size: u64,
    pub limit: u64,
    pub compression: Option<Compression>,
}

/// Formats déjà compressés : une archive ne les réduirait presque pas, et
/// les réencoder n'est pas le rôle d'une pièce jointe.
const ALREADY_COMPRESSED: &[&str] = &[
    "zip", "gz", "tgz", "bz2", "tbz", "xz", "txz", "zst", "7z", "rar", "lz", "lzma", "lz4", "cab",
    "jar", "apk", "aab", "ipa", "deb", "rpm", "dmg", "msi", "docx", "xlsx", "pptx", "odt", "ods",
    "odp", "epub", "pdf", "mp3", "aac", "m4a", "ogg", "oga", "opus", "flac", "wma", "gif", "heic",
    "heif", "avif", "jxl",
];
const VIDEOS: &[&str] = &[
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "ts", "m2ts", "3gp",
];
const IMAGES: &[&str] = &["png", "bmp", "tif", "tiff", "jpg", "jpeg", "webp"];

/// Compression proposée pour un fichier, d'après son extension puis son
/// type MIME. `None` : déjà compressé, rien à gagner.
pub fn compression_for(name: &str, mime: &str) -> Option<Compression> {
    let extension = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if ALREADY_COMPRESSED.contains(&extension.as_str()) {
        return None;
    }
    if VIDEOS.contains(&extension.as_str()) || (extension.is_empty() && mime.starts_with("video/")) {
        return Some(Compression::Video);
    }
    if IMAGES.contains(&extension.as_str()) {
        return Some(Compression::Image);
    }
    if mime.starts_with("audio/") || mime.starts_with("image/") || mime.starts_with("video/") {
        // Média dans un format non géré ici (HEIC, AVIF…) : pas de promesse.
        return None;
    }
    Some(Compression::Archive)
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
    #[test]
    fn compression_follows_the_kind_of_file() {
        use super::{Compression, compression_for};
        assert_eq!(compression_for("Rain on Window.mp4", "video/mp4"), Some(Compression::Video));
        assert_eq!(compression_for("clip.MKV", ""), Some(Compression::Video));
        assert_eq!(compression_for("capture.png", "image/png"), Some(Compression::Image));
        assert_eq!(compression_for("scan.TIFF", "image/tiff"), Some(Compression::Image));
        assert_eq!(compression_for("sion.log", "text/plain"), Some(Compression::Archive));
        assert_eq!(compression_for("export.csv", "text/csv"), Some(Compression::Archive));
        assert_eq!(compression_for("dump", "application/octet-stream"), Some(Compression::Archive));
        // Déjà compressé : aucune proposition.
        for name in ["logs.zip", "backup.tar.gz", "photo.heic", "song.mp3", "rapport.pdf", "doc.docx"] {
            assert_eq!(compression_for(name, ""), None, "{name}");
        }
        // Média d'un format non géré : pas de promesse non plus.
        assert_eq!(compression_for("photo", "image/heic"), None);
    }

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
