//! Centre de téléchargements : la pastille de la barre des espaces et son
//! panneau.
//!
//! Le panneau réunit la mise à jour de Sion (épinglée en haut) et tout ce que
//! Sion écrit sur le disque à la demande : images, vidéos et fichiers des
//! messages (« Enregistrer », rangés sans question dans le dossier des
//! téléchargements ; « Enregistrer sous… » garde le dialogue) et exports de
//! transcription. L'historique survit au redémarrage (`downloads.json`).
//!
//! Les imports par lien (vidéo du chat, sons et mèmes) et les modèles gardent
//! leur progression dans leur propre fenêtre : la fermer les annule, ils ne
//! tournent donc jamais en arrière-plan.
//!
//! La pastille résume l'état, par priorité : échec pas encore vu (point
//! rouge), téléchargements en cours (nombre), mise à jour proposée (point
//! d'accent), fin récente (coche verte quelques secondes), repos.
use super::*;
use serde::{Deserialize, Serialize};
use std::path::Path;

const HISTORY_FILE: &str = "downloads.json";
const HISTORY_LIMIT: usize = 200;
const PANEL_WIDTH: f32 = 380.;
const PANEL_MAX_HEIGHT: f32 = 640.;
/// Durée de la coche verte après un enregistrement réussi.
const DONE_FLASH: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum DownloadKind {
    Image,
    Video,
    Audio,
    File,
    Transcript,
}

impl DownloadKind {
    /// Genre d'un fichier d'après son extension : `Save` ne connaît que le
    /// nom de la pièce jointe.
    pub(super) fn from_name(name: &str) -> Self {
        let extension = Path::new(name)
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match extension.as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "bmp" | "svg" | "heic" | "tif"
            | "tiff" => Self::Image,
            "mp4" | "webm" | "mkv" | "mov" | "avi" | "m4v" | "ogv" => Self::Video,
            // `.ogx` : Ogg générique, en pratique une voix de synthèse.
            "mp3" | "ogg" | "oga" | "opus" | "ogx" | "wav" | "flac" | "m4a" | "aac" => {
                Self::Audio
            }
            _ => Self::File,
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Image => IconName::Image,
            Self::Video => IconName::Video,
            Self::Audio => IconName::Music,
            Self::File => IconName::Paperclip,
            Self::Transcript => IconName::Captions,
        }
    }

    fn label(self) -> &'static str {
        t(match self {
            Self::Image => "gpui.downloads.kind.image",
            Self::Video => "gpui.downloads.kind.video",
            Self::Audio => "gpui.downloads.kind.audio",
            Self::File => "gpui.downloads.kind.file",
            Self::Transcript => "gpui.downloads.kind.transcript",
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum DownloadFilter {
    #[default]
    All,
    Images,
    Videos,
    Files,
}

impl DownloadFilter {
    const ALL: [Self; 4] = [Self::All, Self::Images, Self::Videos, Self::Files];

    fn accepts(self, kind: DownloadKind) -> bool {
        match self {
            Self::All => true,
            Self::Images => kind == DownloadKind::Image,
            Self::Videos => kind == DownloadKind::Video,
            Self::Files => matches!(
                kind,
                DownloadKind::File | DownloadKind::Audio | DownloadKind::Transcript
            ),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Images => "images",
            Self::Videos => "videos",
            Self::Files => "files",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub(super) enum DownloadState {
    Running,
    Done { path: PathBuf, size: u64 },
    Failed { error: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct DownloadEntry {
    pub(super) id: u64,
    pub(super) kind: DownloadKind,
    pub(super) name: String,
    /// Média à télécharger de nouveau (« Réessayer ») ; vide pour un export.
    #[serde(default)]
    pub(super) url: String,
    pub(super) state: DownloadState,
    /// Fin, en secondes Unix ; 0 tant que le téléchargement court.
    #[serde(default)]
    pub(super) finished: i64,
    /// « Enregistrer sous… » attend son dialogue : rien à montrer encore.
    #[serde(skip)]
    pub(super) hidden: bool,
}

/// Où écrire le fichier.
#[derive(Clone, Debug)]
pub(super) enum DownloadTarget {
    /// Dossier des téléchargements, sans question.
    Folder(PathBuf),
    /// Dialogue natif « Enregistrer sous… ».
    Ask,
}

/// Résumé affiché par la pastille.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Badge {
    Idle,
    Done,
    Update,
    Running(usize),
    Failed,
}

impl Badge {
    fn key(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Done => "done",
            Self::Update => "update",
            Self::Running(_) => "running",
            Self::Failed => "failed",
        }
    }
}

/// Priorité de la pastille : un échec prime sur tout, puis le travail en
/// cours, la mise à jour proposée et enfin la coche d'une fin récente.
pub(super) fn badge(failed_unseen: bool, running: usize, update: bool, flash: bool) -> Badge {
    if failed_unseen {
        Badge::Failed
    } else if running > 0 {
        Badge::Running(running)
    } else if update {
        Badge::Update
    } else if flash {
        Badge::Done
    } else {
        Badge::Idle
    }
}

/// Nom de fichier sûr : ni séparateur, ni caractère interdit sous Windows,
/// ni nom vide ou réduit à des points ; 150 caractères au plus, extension
/// comprise.
pub(super) fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim();
    let cleaned = if cleaned.is_empty() { t("gpui.downloads.defaultName") } else { cleaned };
    if cleaned.chars().count() <= 150 {
        return cleaned.to_owned();
    }
    let path = Path::new(cleaned);
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|extension| extension.chars().count() <= 10);
    let keep = 150 - extension.map_or(0, |extension| extension.chars().count() + 1);
    let stem: String = cleaned.chars().take(keep).collect();
    match extension {
        Some(extension) => format!("{}.{extension}", stem.trim_end_matches('.')),
        None => stem,
    }
}

/// `nom (n).ext` : le n-ième essai pour ne jamais écraser un fichier.
pub(super) fn numbered_name(name: &str, attempt: u32) -> String {
    if attempt == 0 {
        return name.to_owned();
    }
    let path = Path::new(name);
    match (
        path.file_stem().and_then(|stem| stem.to_str()),
        path.extension().and_then(|extension| extension.to_str()),
    ) {
        (Some(stem), Some(extension)) if !stem.is_empty() => {
            format!("{stem} ({attempt}).{extension}")
        }
        _ => format!("{name} ({attempt})"),
    }
}

/// Écrit `bytes` dans `dir` sous un nom libre (`photo (1).jpg` si
/// `photo.jpg` existe déjà), sans jamais écraser.
pub(super) fn write_unique(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write;
    std::fs::create_dir_all(dir)?;
    let name = sanitize_file_name(name);
    for attempt in 0..10_000 {
        let path = dir.join(numbered_name(&name, attempt));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(bytes) {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "trop de fichiers du même nom",
    ))
}

/// Dossier par défaut : `Téléchargements/Sion` du système.
pub(super) fn system_download_dir() -> Option<PathBuf> {
    let dirs = directories::UserDirs::new()?;
    let base = dirs
        .download_dir()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| dirs.home_dir().join("Downloads"));
    Some(base.join("Sion"))
}

/// « Téléchargements/Sion » : les deux derniers éléments du chemin.
fn short_dir_label(dir: &Path) -> String {
    let mut parts: Vec<String> = dir
        .components()
        .rev()
        .take(2)
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.reverse();
    parts.join("/")
}

fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}

/// Heure d'une fin : `14:32` aujourd'hui, `hier 14:32`, sinon la date.
fn finished_label(seconds: i64) -> String {
    use chrono::{Local, TimeZone};
    let Some(moment) = Local.timestamp_opt(seconds, 0).single() else {
        return String::new();
    };
    let today = Local::now().date_naive();
    let day = moment.date_naive();
    if day == today {
        moment.format("%H:%M").to_string()
    } else if today.pred_opt() == Some(day) {
        t_args("gpui.downloads.yesterday", &[("time", moment.format("%H:%M").to_string())])
    } else {
        moment.format("%d/%m/%Y").to_string()
    }
}

#[derive(Default)]
pub(super) struct Downloads {
    /// Du plus récent au plus ancien.
    pub(super) entries: Vec<DownloadEntry>,
    pub(super) open: bool,
    pub(super) filter: DownloadFilter,
    next_id: u64,
    aborts: HashMap<u64, tokio::task::AbortHandle>,
    /// Échec pas encore vu : point rouge jusqu'à l'ouverture du panneau.
    failed_unseen: bool,
    /// Coche verte jusqu'à cet instant.
    flash_until: Option<Instant>,
    /// Historique sur disque ; `None` pour les aperçus.
    file: Option<PathBuf>,
}

impl Downloads {
    /// Historique du profil. Un téléchargement interrompu par la fermeture
    /// revient comme un échec.
    pub(super) fn load(directory: &Path, persistent: bool) -> Self {
        if !persistent {
            return Self::default();
        }
        let file = directory.join(HISTORY_FILE);
        let mut entries: Vec<DownloadEntry> = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        for entry in &mut entries {
            if entry.state == DownloadState::Running {
                entry.state = DownloadState::Failed {
                    error: t("gpui.downloads.interrupted").into(),
                };
            }
        }
        entries.truncate(HISTORY_LIMIT);
        let next_id = entries.iter().map(|entry| entry.id).max().unwrap_or(0) + 1;
        Self {
            entries,
            next_id,
            file: Some(file),
            ..Self::default()
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let kept: Vec<&DownloadEntry> = self
            .entries
            .iter()
            .filter(|entry| !entry.hidden && entry.state != DownloadState::Running)
            .take(HISTORY_LIMIT)
            .collect();
        match serde_json::to_vec_pretty(&kept) {
            Ok(bytes) => {
                if let Err(error) = crate::config::private_write(file, &bytes) {
                    log::warn!("[Sion][téléchargements] historique non écrit : {error:#}");
                }
            }
            Err(error) => log::warn!("[Sion][téléchargements] historique illisible : {error}"),
        }
    }

    fn next_id(&mut self) -> u64 {
        self.next_id = self.next_id.max(1);
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub(super) fn running(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| !entry.hidden && entry.state == DownloadState::Running)
            .count()
    }

    fn flashing(&self) -> bool {
        self.flash_until.is_some_and(|until| until > Instant::now())
    }

    /// Nouvelle ligne « en cours », en tête de liste.
    pub(super) fn begin(&mut self, kind: DownloadKind, name: &str, url: &str, hidden: bool) -> u64 {
        let id = self.next_id();
        self.entries.insert(
            0,
            DownloadEntry {
                id,
                kind,
                name: name.to_owned(),
                url: url.to_owned(),
                state: DownloadState::Running,
                finished: 0,
                hidden,
            },
        );
        id
    }

    /// Issue d'un téléchargement. `Ok(None)` : dialogue annulé, la ligne
    /// disparaît. Rend `true` pour une réussite (coche verte).
    pub(super) fn finish(&mut self, id: u64, result: Result<Option<(PathBuf, u64)>, String>) -> bool {
        self.aborts.remove(&id);
        let Some(index) = self.entries.iter().position(|entry| entry.id == id) else {
            return false;
        };
        let done = match result {
            Ok(None) => {
                self.entries.remove(index);
                return false;
            }
            Ok(Some((path, size))) => {
                let entry = &mut self.entries[index];
                entry.name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| entry.name.clone());
                entry.state = DownloadState::Done { path, size };
                self.flash_until = Some(Instant::now() + DONE_FLASH);
                true
            }
            Err(error) => {
                self.entries[index].state = DownloadState::Failed { error };
                if !self.open {
                    self.failed_unseen = true;
                }
                false
            }
        };
        let entry = &mut self.entries[index];
        entry.hidden = false;
        entry.finished = now_seconds();
        self.save();
        done
    }

    fn cancel(&mut self, id: u64) {
        if let Some(abort) = self.aborts.remove(&id) {
            abort.abort();
        }
        self.entries.retain(|entry| entry.id != id);
    }

    /// Retire les lignes terminées ; celles en cours restent.
    fn clear(&mut self) {
        self.entries.retain(|entry| entry.state == DownloadState::Running);
        self.failed_unseen = false;
        self.save();
    }

    fn remove(&mut self, id: u64) {
        self.entries
            .retain(|entry| entry.id != id || entry.state == DownloadState::Running);
        if !self
            .entries
            .iter()
            .any(|entry| matches!(entry.state, DownloadState::Failed { .. }))
        {
            self.failed_unseen = false;
        }
        self.save();
    }
}

impl SionApp {
    /// Dossier où « Enregistrer » range les fichiers : imposé par
    /// l'environnement (harnais), choisi dans Paramètres → Stockage, sinon
    /// `Téléchargements/Sion`. Les aperçus et les contrôles sans écran
    /// écrivent dans leur profil temporaire, jamais chez l'utilisateur.
    pub(super) fn download_dir(&self) -> PathBuf {
        if let Some(dir) = std::env::var_os("SION_GPUI_DOWNLOAD_DIR") {
            return PathBuf::from(dir);
        }
        if let Some(dir) = self.preferences.download_dir.as_deref().filter(|dir| !dir.is_empty()) {
            return PathBuf::from(dir);
        }
        if self.preview_mode || std::env::var_os("SION_GPUI_HEADLESS").is_some() {
            return self.backend.directory.join("downloads");
        }
        system_download_dir().unwrap_or_else(|| self.backend.directory.join("downloads"))
    }

    /// Télécharge un média des messages, dans le dossier ou via le dialogue.
    pub(super) fn start_download(
        &mut self,
        url: String,
        name: String,
        target: DownloadTarget,
        cx: &mut Context<Self>,
    ) {
        let kind = DownloadKind::from_name(&name);
        let ask = matches!(target, DownloadTarget::Ask);
        let id = self.downloads.begin(kind, &name, &url, ask);
        let backend = self.backend.clone();
        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        // Le dialogue natif et le réseau tournent sur le runtime Tokio du
        // backend (comme l'export de transcription) ; l'issue revient par un
        // canal. Annuler coupe la tâche, le canal se ferme sans réponse.
        let task = self.backend.runtime.spawn(async move {
            let result: Result<Option<(PathBuf, u64)>, String> = async {
                let destination = match target {
                    DownloadTarget::Folder(dir) => Ok(dir),
                    DownloadTarget::Ask => match rfd::AsyncFileDialog::new()
                        .set_file_name(sanitize_file_name(&name))
                        .save_file()
                        .await
                    {
                        Some(file) => Err(file.path().to_path_buf()),
                        None => return Ok(None),
                    },
                };
                let bytes = backend.media_bytes(&url).await.map_err(|e| format!("{e:#}"))?;
                let size = bytes.len() as u64;
                let path = match destination {
                    Ok(dir) => tokio::task::spawn_blocking(move || write_unique(&dir, &name, &bytes))
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?,
                    Err(path) => {
                        tokio::fs::write(&path, &bytes).await.map_err(|e| e.to_string())?;
                        path
                    }
                };
                Ok(Some((path, size)))
            }
            .await;
            let _ = done_tx.send(result);
        });
        self.downloads.aborts.insert(id, task.abort_handle());
        cx.notify();
        self.await_download(id, done_rx, cx);
    }

    /// Attend l'issue d'un téléchargement lancé hors du rendu.
    pub(super) fn await_download(
        &mut self,
        id: u64,
        done: tokio::sync::oneshot::Receiver<Result<Option<(PathBuf, u64)>, String>>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |view, cx| {
            let Ok(result) = done.await else {
                return;
            };
            let _ = view.update(cx, |this, cx| this.finish_download(id, result, cx));
        })
        .detach();
    }

    /// Issue d'un téléchargement ; une réussite allume la coche verte, qui
    /// s'efface d'elle-même (un rendu après son délai).
    pub(super) fn finish_download(
        &mut self,
        id: u64,
        result: Result<Option<(PathBuf, u64)>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.downloads.finish(id, result) {
            cx.spawn(async move |view, cx| {
                cx.background_executor().timer(DONE_FLASH).await;
                let _ = view.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        cx.notify();
    }

    pub(super) fn toggle_downloads(&mut self) {
        self.downloads.open = !self.downloads.open;
        if self.downloads.open {
            self.downloads.failed_unseen = false;
            // La carte de la mise à jour est sous les yeux : la bulle
            // d'annonce a fait son travail.
            self.update.mark_announced();
        }
    }

    pub(super) fn close_downloads(&mut self) {
        self.downloads.open = false;
    }

    pub(super) fn set_download_filter(&mut self, filter: DownloadFilter) {
        self.downloads.filter = filter;
    }

    /// Harnais : une ligne retirée ne laisse aucun repère.
    fn forget_download_bounds(&self, id: u64) {
        self.forget_preview_bounds(&format!("download-entry-{id}-"));
        self.forget_preview_bounds(&format!("download-{id}-"));
    }

    pub(super) fn cancel_download(&mut self, id: u64) {
        self.downloads.cancel(id);
        self.forget_download_bounds(id);
    }

    pub(super) fn remove_download(&mut self, id: u64) {
        self.downloads.remove(id);
        self.forget_download_bounds(id);
    }

    pub(super) fn clear_downloads(&mut self) {
        let finished: Vec<u64> = self
            .downloads
            .entries
            .iter()
            .filter(|entry| entry.state != DownloadState::Running)
            .map(|entry| entry.id)
            .collect();
        self.downloads.clear();
        for id in finished {
            self.forget_download_bounds(id);
        }
    }

    pub(super) fn retry_download(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(entry) = self.downloads.entries.iter().find(|entry| entry.id == id).cloned() else {
            return;
        };
        if entry.url.is_empty() {
            return;
        }
        self.remove_download(id);
        let dir = self.download_dir();
        self.start_download(entry.url, entry.name, DownloadTarget::Folder(dir), cx);
    }

    fn download_path(&self, id: u64) -> Option<PathBuf> {
        self.downloads.entries.iter().find_map(|entry| match &entry.state {
            DownloadState::Done { path, .. } if entry.id == id => Some(path.clone()),
            _ => None,
        })
    }

    pub(super) fn open_download(&self, id: u64) {
        if let Some(path) = self.download_path(id).filter(|path| path.exists()) {
            let _ = open::that_detached(path);
        }
    }

    /// Ouvre le dossier qui contient le fichier.
    pub(super) fn reveal_download(&self, id: u64) {
        if let Some(parent) = self
            .download_path(id)
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .filter(|parent| parent.exists())
        {
            let _ = open::that_detached(parent);
        }
    }

    pub(super) fn open_download_dir(&self) {
        let dir = self.download_dir();
        if std::fs::create_dir_all(&dir).is_ok() {
            let _ = open::that_detached(dir);
        }
    }

    /// « Changer… » de Paramètres → Stockage : choix d'un dossier hors du
    /// rendu, appliqué et enregistré au retour.
    pub(super) fn pick_download_dir(&mut self, cx: &mut Context<Self>) {
        let start = self.download_dir();
        let (picked_tx, picked_rx) = tokio::sync::oneshot::channel();
        self.backend.runtime.spawn(async move {
            let picked = rfd::AsyncFileDialog::new()
                .set_directory(&start)
                .pick_folder()
                .await
                .map(|folder| folder.path().to_path_buf());
            let _ = picked_tx.send(picked);
        });
        cx.spawn(async move |view, cx| {
            let Ok(Some(dir)) = picked_rx.await else {
                return;
            };
            let _ = view.update(cx, |this, cx| {
                this.preferences.download_dir = Some(dir.to_string_lossy().into_owned());
                this.persist();
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn reset_download_dir(&mut self) {
        self.preferences.download_dir = None;
        self.persist();
    }

    fn downloads_badge(&self) -> Badge {
        let running = self.downloads.running() + usize::from(self.update.installing());
        badge(
            self.downloads.failed_unseen,
            running,
            self.update_pending(),
            self.downloads.flashing(),
        )
    }

    /// Pastille de la barre des espaces : ouvre le panneau, résume l'état.
    pub(super) fn render_downloads_button(&self, size: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let badge = self.downloads_badge();
        // Harnais : seul l'état courant de la pastille garde son repère.
        for other in ["idle", "done", "update", "running", "failed"] {
            if other != badge.key() {
                self.forget_preview_bounds(&format!("downloads-badge-{other}"));
            }
        }
        let tip = t("gpui.downloads.title");
        let busy = matches!(badge, Badge::Running(_));
        let icon_color = match badge {
            Badge::Running(_) | Badge::Update => p.accent,
            _ => p.muted,
        };
        let icon = div()
            .text_color(icon_color)
            .child(Icon::new(IconName::Download).size(px(22.)));
        let icon = if busy {
            // Respiration lente pendant le travail, comme l'écran d'ouverture.
            icon.with_animation(
                "downloads-busy",
                Animation::new(Duration::from_millis(1400)).repeat(),
                |icon, delta| {
                    let wave = if delta < 0.5 { delta * 2. } else { 2. - delta * 2. };
                    icon.opacity(0.45 + 0.55 * ease_in_out(wave))
                },
            )
            .into_any_element()
        } else {
            icon.into_any_element()
        };
        let indicator = match badge {
            Badge::Idle => None,
            Badge::Update | Badge::Failed => Some(
                div()
                    .absolute()
                    .top(px(5.))
                    .right(px(5.))
                    .size(px(10.))
                    .rounded_full()
                    .border_2()
                    .border_color(p.surface)
                    .bg(if badge == Badge::Failed { p.error } else { p.accent }),
            ),
            Badge::Running(count) => Some(
                div()
                    .absolute()
                    .top(px(-2.))
                    .right(px(-4.))
                    .min_w(px(18.))
                    .h(px(18.))
                    .px(px(4.))
                    .rounded_full()
                    .border_2()
                    .border_color(p.surface)
                    .bg(p.accent)
                    .text_color(p.on_accent)
                    .text_size(px(10.))
                    .font_weight(FontWeight::BOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if count > 99 { "99+".to_owned() } else { count.to_string() }),
            ),
            Badge::Done => Some(
                div()
                    .absolute()
                    .top(px(0.))
                    .right(px(-2.))
                    .size(px(16.))
                    .rounded_full()
                    .border_2()
                    .border_color(p.surface)
                    .bg(p.green)
                    .text_color(p.background)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::Check).size(px(10.))),
            ),
        };
        self.control("downloads-button", UiAction::DownloadsToggle, cx)
            .relative()
            .size(px(size))
            .rounded_full()
            .when(self.downloads.open, |d| d.bg(p.high))
            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip).build(window, cx))
            .child(icon)
            .children(indicator)
            .child(self.record_bounds("downloads-button"))
            .child(self.record_bounds(&format!("downloads-badge-{}", badge.key())))
            .into_any_element()
    }

    /// Place du panneau : à côté de la barre des espaces, du côté de la
    /// fenêtre où elle laisse de la place.
    fn downloads_panel_geometry(&self, window: &Window) -> (f32, f32, f32, f32) {
        let viewport = window.viewport_size();
        let (view_width, view_height) = (f32::from(viewport.width), f32::from(viewport.height));
        let width = PANEL_WIDTH.min((view_width - 16.).max(240.));
        let bounds = self.module_bounds.borrow();
        let rail = bounds.get("espaces").copied();
        let button = bounds.get("downloads-button").copied();
        drop(bounds);
        let clamp_x = |x: f32| x.clamp(8., (view_width - width - 8.).max(8.));
        let Some(rail) = rail else {
            return (clamp_x(80.), 8., width, (view_height - 16.).max(240.));
        };
        let (left, top) = (f32::from(rail.left()), f32::from(rail.top()));
        let (right, bottom) = (f32::from(rail.right()), f32::from(rail.bottom()));
        let anchor = button.map_or(right, |button| f32::from(button.right()));
        match self.preferences.layout.navigation_position.as_str() {
            "right" => (clamp_x(left - 8. - width), top, width, (bottom - top).max(240.)),
            "top" => {
                let height = PANEL_MAX_HEIGHT.min(view_height - bottom - 16.).max(240.);
                (clamp_x(anchor - width), bottom + 8., width, height)
            }
            "bottom" => {
                let height = PANEL_MAX_HEIGHT.min(top - 16.).max(240.);
                (clamp_x(anchor - width), (top - 8. - height).max(8.), width, height)
            }
            _ => (clamp_x(right + 8.), top, width, (bottom - top).max(240.)),
        }
    }

    fn download_chip(&self, filter: DownloadFilter, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let active = self.downloads.filter == filter;
        let id = format!("downloads-filter-{}", filter.key());
        self.bare_control(SharedString::from(id.clone()), UiAction::DownloadsFilter(filter), cx)
            .px(px(10.))
            .py(px(3.))
            .rounded_full()
            .text_size(px(12.))
            .when(active, |d| d.bg(p.accent).text_color(p.on_accent).font_weight(FontWeight::SEMIBOLD))
            .when(!active, |d| {
                d.border_1()
                    .border_color(p.outline_variant)
                    .text_color(p.muted)
                    .hover(move |style| style.bg(p.high))
            })
            .child(t(&format!("gpui.downloads.filter.{}", filter.key())).to_owned())
            .child(self.record_bounds(&id))
    }

    fn download_icon_action(
        &self,
        id: String,
        icon: IconName,
        tip: &'static str,
        action: UiAction,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        self.bare_control(SharedString::from(id.clone()), action, cx)
            .size(px(28.))
            .rounded(px(7.))
            .text_color(p.muted)
            .hover(move |style| style.bg(p.highest))
            .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip).build(window, cx))
            // Le clic ne doit pas aussi ouvrir le fichier de la ligne.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(Icon::new(icon).size(px(15.)))
            .child(self.record_bounds(&id))
    }

    fn render_download_entry(&self, entry: &DownloadEntry, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let id = entry.id;
        let failed = matches!(entry.state, DownloadState::Failed { .. });
        let missing = matches!(&entry.state, DownloadState::Done { path, .. } if !path.exists());
        let state = match &entry.state {
            DownloadState::Running => "running",
            DownloadState::Done { .. } if missing => "missing",
            DownloadState::Done { .. } => "done",
            DownloadState::Failed { .. } => "failed",
        };
        let tile = div()
            .flex_shrink_0()
            .size(px(36.))
            .rounded(px(10.))
            .bg(if failed { p.error.opacity(0.15) } else { p.high })
            .text_color(if failed { p.error } else { p.muted })
            .flex()
            .items_center()
            .justify_center()
            .child(Icon::new(entry.kind.icon()).size(px(17.)));
        let subtitle = match &entry.state {
            DownloadState::Running => t("gpui.downloads.running").to_owned(),
            DownloadState::Done { .. } if missing => t("gpui.downloads.missing").to_owned(),
            DownloadState::Done { size, .. } => format!(
                "{} · {} · {}",
                entry.kind.label(),
                super::chat::format_bytes(*size),
                finished_label(entry.finished)
            ),
            DownloadState::Failed { error } => {
                format!("{} · {error}", t("gpui.downloads.failed"))
            }
        };
        let mut text = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if missing { p.muted } else { p.text })
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(entry.name.clone()),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(if failed { p.error } else { p.outline })
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(subtitle),
            );
        if entry.state == DownloadState::Running {
            // Barre indéterminée : le média arrive d'un bloc, sans taille.
            text = text.child(
                div()
                    .mt(px(3.))
                    .relative()
                    .h(px(3.))
                    .w_full()
                    .rounded_full()
                    .overflow_hidden()
                    .bg(p.highest)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .h_full()
                            .w(relative(0.3))
                            .rounded_full()
                            .bg(p.accent)
                            .with_animation(
                                SharedString::from(format!("download-bar-{id}")),
                                Animation::new(Duration::from_millis(1300)).repeat(),
                                |bar, delta| bar.left(relative(delta * 1.3 - 0.3)),
                            ),
                    ),
            );
        }
        let mut actions = div().flex_shrink_0().flex().items_center().gap(px(2.));
        match &entry.state {
            DownloadState::Running => {
                actions = actions.child(self.download_icon_action(
                    format!("download-{id}-cancel"),
                    IconName::X,
                    t("gpui.downloads.cancel"),
                    UiAction::DownloadCancel(id),
                    cx,
                ));
            }
            DownloadState::Done { .. } if !missing => {
                actions = actions.child(self.download_icon_action(
                    format!("download-{id}-reveal"),
                    IconName::Folder,
                    t("gpui.downloads.reveal"),
                    UiAction::DownloadReveal(id),
                    cx,
                ));
            }
            DownloadState::Failed { .. } if !entry.url.is_empty() => {
                let retry = format!("download-{id}-retry");
                actions = actions.child(
                    self.bare_control(SharedString::from(retry.clone()), UiAction::DownloadRetry(id), cx)
                        .px(px(10.))
                        .py(px(3.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.outline_variant)
                        .text_size(px(12.))
                        .text_color(p.accent)
                        .hover(move |style| style.bg(p.highest))
                        .child(t("gpui.downloads.retry").to_owned())
                        .child(self.record_bounds(&retry)),
                );
            }
            _ => {}
        }
        if entry.state != DownloadState::Running {
            actions = actions.child(self.download_icon_action(
                format!("download-{id}-remove"),
                IconName::Trash,
                t("gpui.downloads.remove"),
                UiAction::DownloadRemove(id),
                cx,
            ));
        }
        let key = format!("download-{id}");
        let openable = matches!(entry.state, DownloadState::Done { .. }) && !missing;
        let row = if openable {
            self.bare_control(SharedString::from(key.clone()), UiAction::DownloadOpen(id), cx)
                .hover(move |style| style.bg(p.high))
        } else {
            div().id(SharedString::from(key.clone())).flex().items_center()
        };
        row.w_full()
            .min_w_0()
            .justify_start()
            .gap(px(12.))
            .px(px(8.))
            .py(px(6.))
            .rounded(px(10.))
            .text_color(p.text)
            .child(tile)
            .child(text)
            .child(actions)
            .child(self.record_bounds(&format!("download-entry-{id}-{state}")))
            .into_any_element()
    }

    fn downloads_section_title(&self, label: String) -> Div {
        div()
            .px(px(8.))
            .pt(px(6.))
            .text_size(px(10.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.palette.outline)
            .child(label.to_uppercase())
    }

    /// Panneau des téléchargements, au-dessus du contenu. Échap, la croix,
    /// la pastille ou un clic ailleurs le referment.
    pub(super) fn render_downloads_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.downloads.open {
            // Harnais : un panneau fermé ne laisse aucun repère derrière lui.
            for prefix in [
                "downloads-panel",
                "downloads-update",
                "downloads-filter-",
                "downloads-close",
                "downloads-open-folder",
                "downloads-clear",
                "downloads-empty",
                "download-",
            ] {
                self.forget_preview_bounds(prefix);
            }
            return div().into_any_element();
        }
        let p = self.palette;
        let (left, top, width, height) = self.downloads_panel_geometry(window);
        let running = self.downloads.running();
        let filter = self.downloads.filter;
        let visible: Vec<&DownloadEntry> = self
            .downloads
            .entries
            .iter()
            .filter(|entry| !entry.hidden && filter.accepts(entry.kind))
            .collect();
        let (active, finished): (Vec<&DownloadEntry>, Vec<&DownloadEntry>) = visible
            .into_iter()
            .partition(|entry| entry.state == DownloadState::Running);
        // Harnais : une ligne masquée par le filtre ne laisse aucun repère.
        for entry in &self.downloads.entries {
            if entry.hidden || !filter.accepts(entry.kind) {
                self.forget_preview_bounds(&format!("download-entry-{}-", entry.id));
                self.forget_preview_bounds(&format!("download-{}-", entry.id));
            }
        }

        let close_tip = t("gpui.downloads.close");
        let folder_tip = t("gpui.downloads.openFolder");
        let header = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .pt(px(14.))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.text)
                    .child(t("gpui.downloads.title").to_owned()),
            )
            .when(running > 0, |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(t_args("gpui.downloads.runningCount", &[("count", running.to_string())])),
                )
            })
            .child(div().flex_1())
            .child(
                self.bare_control("downloads-open-folder", UiAction::DownloadsOpenFolder, cx)
                    .size(px(28.))
                    .rounded(px(7.))
                    .text_color(p.muted)
                    .hover(move |style| style.bg(p.highest))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(folder_tip).build(window, cx)
                    })
                    .child(Icon::new(IconName::Folder).size(px(16.)))
                    .child(self.record_bounds("downloads-open-folder")),
            )
            .child(
                self.bare_control("downloads-close", UiAction::DownloadsClose, cx)
                    .size(px(28.))
                    .rounded(px(7.))
                    .text_color(p.muted)
                    .hover(move |style| style.bg(p.highest))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(close_tip).build(window, cx)
                    })
                    .child(Icon::new(IconName::X).size(px(15.)))
                    .child(self.record_bounds("downloads-close")),
            );
        let mut chips = div().flex().flex_wrap().gap(px(6.)).px(px(16.));
        for filter in DownloadFilter::ALL {
            chips = chips.child(self.download_chip(filter, cx));
        }

        let mut list = div().flex().flex_col().gap(px(2.)).px(px(8.)).pb(px(8.));
        if let Some(update) = self.render_update_card(cx) {
            list = list.child(div().px(px(8.)).pb(px(6.)).child(update));
        }
        if !active.is_empty() {
            list = list.child(self.downloads_section_title(t_args(
                "gpui.downloads.sectionRunning",
                &[("count", active.len().to_string())],
            )));
            for entry in &active {
                list = list.child(self.render_download_entry(entry, cx));
            }
        }
        if !finished.is_empty() {
            list = list.child(self.downloads_section_title(t("gpui.downloads.sectionDone").to_owned()));
            for entry in &finished {
                list = list.child(self.render_download_entry(entry, cx));
            }
        }
        if active.is_empty() && finished.is_empty() {
            list = list.child(
                div()
                    .px(px(16.))
                    .py(px(24.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(8.))
                    .text_color(p.muted)
                    .child(Icon::new(IconName::Download).size(px(28.)))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_center()
                            .line_height(relative(1.4))
                            .child(t(if filter == DownloadFilter::All {
                                "gpui.downloads.empty"
                            } else {
                                "gpui.downloads.emptyFilter"
                            }).to_owned()),
                    )
                    .child(self.record_bounds("downloads-empty")),
            );
        }
        let body = self.with_scrollbar(
            "downloads-scroll",
            ScrollbarAxis::Vertical,
            div()
                .id("downloads-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .child(list),
        );

        let dir = self.download_dir();
        let has_finished = self
            .downloads
            .entries
            .iter()
            .any(|entry| !entry.hidden && entry.state != DownloadState::Running);
        let footer = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .mx(px(16.))
            .py(px(10.))
            .border_t_1()
            .border_color(p.outline_variant)
            .text_size(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(p.outline)
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(t_args("gpui.downloads.savedIn", &[("folder", short_dir_label(&dir))])),
            )
            .when(has_finished, |d| {
                d.child(
                    self.bare_control("downloads-clear", UiAction::DownloadsClear, cx)
                        .text_color(p.muted)
                        .hover(move |style| style.text_color(p.text))
                        .child(t("gpui.downloads.clear").to_owned())
                        .child(self.record_bounds("downloads-clear")),
                )
            });

        self.modal_backdrop(
            "downloads-backdrop",
            gpui::transparent_black(),
            Some(|this, _, _| this.close_downloads()),
            cx,
        )
        .child(
            div()
                .id("downloads-panel")
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height))
                .flex()
                .flex_col()
                .gap(px(10.))
                .rounded(px(20.))
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .shadow_lg()
                .overflow_hidden()
                .text_color(p.text)
                // Un clic dans le panneau ne doit pas atteindre le voile.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(self.record_bounds("downloads-panel"))
                .child(header)
                .child(chips)
                .child(body)
                .child(footer),
        )
        .into_any_element()
    }

    /// Ligne « Dossier des téléchargements » de Paramètres → Stockage.
    pub(super) fn render_download_folder_setting(&self, cx: &mut Context<Self>) -> Div {
        let custom = self
            .preferences
            .download_dir
            .as_deref()
            .is_some_and(|dir| !dir.is_empty());
        let dir = self.download_dir();
        let mut buttons = div().flex().items_center().gap(px(6.)).child(
            self.kit_button(
                "downloads-folder-open",
                t("gpui.downloads.open"),
                UiAction::DownloadsOpenFolder,
                super::settings_kit::KitButton::Ghost,
                true,
                cx,
            ),
        );
        buttons = buttons.child(self.kit_button(
            "downloads-folder-change",
            t("gpui.downloads.change"),
            UiAction::DownloadsPickFolder,
            super::settings_kit::KitButton::Ghost,
            true,
            cx,
        ));
        if custom {
            buttons = buttons.child(self.kit_button(
                "downloads-folder-reset",
                t("gpui.downloads.reset"),
                UiAction::DownloadsResetFolder,
                super::settings_kit::KitButton::Ghost,
                true,
                cx,
            ));
        }
        self.kit_section(Some(t("gpui.downloads.title"))).child(self.kit_group(
            "settings-downloads-card",
            vec![self
                .kit_row(
                    IconName::Folder,
                    t("gpui.downloads.folder"),
                    Some(dir.to_string_lossy().into_owned().into()),
                    Some(buttons.into_any_element()),
                )
                .into_any_element()],
        ))
    }
}

#[cfg(debug_assertions)]
impl Downloads {
    /// Aperçu `downloads` : un exemple de chaque état, données fictives. Les
    /// fichiers terminés existent dans le profil temporaire de l'aperçu,
    /// sauf `archive-2025.zip`, qui montre un fichier disparu.
    pub(super) fn preview(dir: &Path) -> Self {
        let now = now_seconds();
        let mut downloads = Self::default();
        let mut add = |kind, name: &str, state: DownloadState, age: i64| {
            let id = downloads.next_id();
            downloads.entries.push(DownloadEntry {
                id,
                kind,
                name: name.to_owned(),
                url: format!("mxc://sion.test/{id}"),
                state,
                finished: if age < 0 { 0 } else { now - age },
                hidden: false,
            });
        };
        let saved = |name: &str, bytes: usize| {
            let path = write_unique(dir, name, &vec![0u8; bytes]).expect("fichier d'aperçu");
            DownloadState::Done { path, size: bytes as u64 }
        };
        let pdf = saved("compte-rendu-atelier.pdf", 312_000);
        let photo = saved("photo-randonnee.jpg", 2_400_000);
        let transcript = saved("transcription-salon-vocal.md", 18_000);
        add(DownloadKind::Video, "recette-crepes.mp4", DownloadState::Running, -1);
        add(DownloadKind::Image, "affiche-concert.png", DownloadState::Running, -1);
        add(DownloadKind::Image, "photo-randonnee.jpg", photo, 180);
        add(DownloadKind::File, "compte-rendu-atelier.pdf", pdf, 720);
        add(
            DownloadKind::Video,
            "clip-anniversaire.mp4",
            DownloadState::Failed { error: "connexion interrompue".into() },
            900,
        );
        add(DownloadKind::Transcript, "transcription-salon-vocal.md", transcript, 90_000);
        add(
            DownloadKind::File,
            "archive-2025.zip",
            DownloadState::Done { path: dir.join("archive-2025.zip"), size: 4_000_000 },
            200_000,
        );
        downloads
    }
}

#[cfg(test)]
mod tests {
    // Pas de `use super::*` : le prélude de GPUI exporte un attribut `test`.
    use super::{
        Badge, DownloadEntry, DownloadKind, DownloadState, Downloads, badge, numbered_name,
        sanitize_file_name, write_unique,
    };
    use std::path::PathBuf;

    #[test]
    fn the_kind_comes_from_the_extension() {
        assert_eq!(DownloadKind::from_name("Photo.JPG"), DownloadKind::Image);
        assert_eq!(DownloadKind::from_name("clip.webm"), DownloadKind::Video);
        assert_eq!(DownloadKind::from_name("voix.opus"), DownloadKind::Audio);
        assert_eq!(DownloadKind::from_name("potJoXiS.ogx"), DownloadKind::Audio);
        assert_eq!(DownloadKind::from_name("notes.pdf"), DownloadKind::File);
        assert_eq!(DownloadKind::from_name("sans-extension"), DownloadKind::File);
    }

    #[test]
    fn file_names_cannot_escape_the_folder() {
        assert_eq!(sanitize_file_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(sanitize_file_name("a\\b:c*d?.txt"), "a_b_c_d_.txt");
        assert_eq!(sanitize_file_name("  ..  "), crate::i18n::t("gpui.downloads.defaultName"));
        let long = format!("{}.png", "x".repeat(400));
        let cleaned = sanitize_file_name(&long);
        assert_eq!(cleaned.chars().count(), 150);
        assert!(cleaned.ends_with(".png"));
    }

    #[test]
    fn numbered_names_keep_the_extension() {
        assert_eq!(numbered_name("photo.jpg", 0), "photo.jpg");
        assert_eq!(numbered_name("photo.jpg", 2), "photo (2).jpg");
        assert_eq!(numbered_name("README", 1), "README (1)");
        assert_eq!(numbered_name(".bashrc", 1), ".bashrc (1)");
    }

    #[test]
    fn writing_never_overwrites_an_existing_file() {
        let dir = std::env::temp_dir().join(format!("sion-downloads-{}", uuid::Uuid::new_v4()));
        let first = write_unique(&dir, "photo.jpg", b"un").unwrap();
        let second = write_unique(&dir, "photo.jpg", b"deux").unwrap();
        assert_eq!(first, dir.join("photo.jpg"));
        assert_eq!(second, dir.join("photo (1).jpg"));
        assert_eq!(std::fs::read(&first).unwrap(), b"un");
        assert_eq!(std::fs::read(&second).unwrap(), b"deux");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_badge_puts_failures_first() {
        assert_eq!(badge(true, 2, true, true), Badge::Failed);
        assert_eq!(badge(false, 2, true, true), Badge::Running(2));
        assert_eq!(badge(false, 0, true, true), Badge::Update);
        assert_eq!(badge(false, 0, false, true), Badge::Done);
        assert_eq!(badge(false, 0, false, false), Badge::Idle);
    }

    #[test]
    fn a_cancelled_dialog_leaves_no_line_and_a_failure_waits_to_be_seen() {
        let mut downloads = Downloads::default();
        let asked = downloads.begin(DownloadKind::Image, "a.png", "mxc://a", true);
        assert_eq!(downloads.running(), 0, "un dialogue ouvert ne compte pas");
        assert!(!downloads.finish(asked, Ok(None)));
        assert!(downloads.entries.is_empty());

        let saved = downloads.begin(DownloadKind::Image, "b.png", "mxc://b", false);
        assert_eq!(downloads.running(), 1);
        assert!(downloads.finish(saved, Ok(Some((PathBuf::from("/tmp/b (1).png"), 3)))));
        assert_eq!(downloads.entries[0].name, "b (1).png");
        assert!(downloads.flashing());

        let failed = downloads.begin(DownloadKind::File, "c.pdf", "mxc://c", false);
        assert!(!downloads.finish(failed, Err("réseau".into())));
        assert!(downloads.failed_unseen);
        downloads.remove(failed);
        assert!(!downloads.failed_unseen);
        assert_eq!(downloads.entries.len(), 1);
    }

    #[test]
    fn an_interrupted_download_comes_back_as_a_failure() {
        let dir = std::env::temp_dir().join(format!("sion-downloads-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let entries = vec![DownloadEntry {
            id: 7,
            kind: DownloadKind::Video,
            name: "clip.mp4".into(),
            url: "mxc://clip".into(),
            state: DownloadState::Running,
            finished: 0,
            hidden: false,
        }];
        std::fs::write(dir.join("downloads.json"), serde_json::to_vec(&entries).unwrap()).unwrap();
        let mut downloads = Downloads::load(&dir, true);
        assert!(matches!(downloads.entries[0].state, DownloadState::Failed { .. }));
        assert_eq!(downloads.begin(DownloadKind::File, "x", "", false), 8);
        assert!(Downloads::load(&dir, false).entries.is_empty(), "un aperçu ne lit rien");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
